//! The media engine: one WebRTC peer connection per [`PeerKey`], on webrtc-rs (ARCHITECTURE.md, "Calls").
//!
//! A link sends this client's Opus audio and video when it publishes, and receives whatever the other side sends,
//! handed on as RTP packets for decoding. What a link notices arrives as [`LinkEvent`]s on two channels: ICE
//! candidates and state changes on one, which the call's signaling task reads, and media on another, which a media
//! task of its own decodes, so negotiation never holds back a frame.
//!
//! **Video codecs** (ARCHITECTURE.md, "Video efficiency"): each link is made with its list of codecs, best first
//! ([`crate::codecs::CodecPlan`]), and offers them in that order; an answer keeps the order of the offer it answers.
//! Once negotiated, a link sends the first codec of its list that both sides took ([`PeerLink::video_sending`]),
//! packetized here, and can move to another of them without renegotiating when its encoder fails
//! ([`PeerLink::give_up_video_codec`]). What the other side's receiver reports about it (keyframe requests, losses,
//! the media server's bandwidth estimate) is read with each frame ([`PeerLink::take_video_feedback`]).
//!
//! A camera and microphone connection also carries the `status` data channel, on which participants tell their
//! microphone, camera, speaking and name (Talk's web client). Each side opens one (the offerer before its offer, so
//! the offer has a data section), and a link speaks on the first it has, its own or the other side's; what arrives
//! on any data channel comes as [`LinkEvent::Status`].

use crate::codecs::{video_formats, VideoCodec};
use crate::controller::PeerKey;
use bytes::Bytes;
use rtc::interceptor::{Interceptor, Packet, Slot, StreamInfo, TaggedPacket};
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::media_engine::{MediaEngine, MIME_TYPE_OPUS};
use rtc::peer_connection::configuration::RTCOfferOptions;
use rtc::rtcp::payload_feedbacks::full_intra_request::FullIntraRequest;
use rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication;
use rtc::rtcp::payload_feedbacks::receiver_estimated_maximum_bitrate::ReceiverEstimatedMaximumBitrate;
use rtc::rtcp::receiver_report::ReceiverReport;
use rtc::rtcp::sender_report::SenderReport;
use rtc::rtp::packetizer::Payloader;
use rtc::rtp_transceiver::rtp_sender::{RTCPFeedback, RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};
use rtc::rtp_transceiver::{RTCRtpTransceiverDirection, RTCRtpTransceiverInit};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use talk_api::signaling::{Candidate, IceServer, StatusMessage, STATUS_CHANNEL};
use tokio::sync::{mpsc, Mutex};
use webrtc::data_channel::{DataChannel, DataChannelEvent};
use webrtc::media_stream::track_local::static_rtp::TrackLocalStaticRTP;
use webrtc::media_stream::track_local::static_sample::TrackLocalStaticSample;
use webrtc::media_stream::track_local::TrackLocal;
use webrtc::media_stream::track_remote::{TrackRemote, TrackRemoteEvent};
use webrtc::peer_connection::{
    register_default_interceptors, PeerConnection, PeerConnectionBuilder, PeerConnectionEventHandler, RTCConfigurationBuilder,
    RTCIceGatheringState, RTCIceServer, RTCIceTransportPolicy, RTCPeerConnectionIceEvent, RTCPeerConnectionState,
    RTCSessionDescription, Registry, SettingEngineBuilder,
};
use webrtc::rtp_transceiver::RtpSender;

/// Opus as browsers offer it: 48 kHz, two channels in SDP (Opus's convention, even for mono), with in-band error
/// correction.
const OPUS_PAYLOAD_TYPE: u8 = 111;
/// The largest RTP packet sent: room for SRTP, TURN and VPN headers within a 1500-byte MTU.
const RTP_MTU: usize = 1200;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("WebRTC: {0}")]
    WebRtc(String),
}

fn webrtc_error(error: impl std::fmt::Display) -> EngineError {
    EngineError::WebRtc(error.to_string())
}

/// A link's state, simplified from WebRTC's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkState {
    Connecting,
    Connected,
    /// Lost for now; ICE may bring it back.
    Disconnected,
    Failed,
    Closed,
}

/// What a link noticed. Negotiation events carry the link's [`PeerLink::id`], so those of a link already replaced
/// under the same key can be told apart.
#[derive(Clone, Debug)]
pub enum LinkEvent {
    Candidate { key: PeerKey, link: u64, candidate: Candidate },
    GatheringComplete { key: PeerKey },
    State { key: PeerKey, link: u64, state: LinkState },
    /// An Opus packet from the other side.
    Audio { key: PeerKey, sequence: u16, payload: Bytes },
    /// A video RTP packet from the other side, for [`crate::video::VideoReceiver`]: of `codec`, by its payload
    /// type, or of none this client takes.
    Video { key: PeerKey, codec: Option<VideoCodec>, packet: Box<rtc::rtp::Packet> },
    /// A text message on a data channel (the `status` channel's [`StatusMessage`]s).
    Status { key: PeerKey, text: String },
}

/// The `status` data channel of a link: this client's own (it offered) or the other side's (it answered). Messages
/// sent before it opens wait, as Talk's web client keeps them, and go when it opens.
#[derive(Default)]
struct StatusChannel {
    channel: Mutex<Option<Arc<dyn DataChannel>>>,
    open: AtomicBool,
    pending: Mutex<VecDeque<String>>,
}

/// At most this many messages wait for the channel; the oldest go first (a newer state supersedes them).
const PENDING_STATUS: usize = 32;

impl StatusChannel {
    /// Takes a channel as the link's, unless it has one.
    async fn adopt(&self, channel: &Arc<dyn DataChannel>) -> bool {
        let mut own = self.channel.lock().await;
        if own.is_some() {
            return false;
        }
        *own = Some(Arc::clone(channel));
        true
    }

    async fn send(&self, text: String) {
        // The queue's lock is held while the state is read, so a message cannot slip in behind the flush on opening.
        let mut pending = self.pending.lock().await;
        if self.open.load(Ordering::Relaxed) {
            if let Some(channel) = self.channel.lock().await.clone() {
                if channel.send_text(&text).await.is_ok() {
                    return;
                }
            }
        }
        if pending.len() >= PENDING_STATUS {
            pending.pop_front();
        }
        pending.push_back(text);
    }

    async fn opened(&self, channel: &Arc<dyn DataChannel>) {
        let mut pending = self.pending.lock().await;
        self.open.store(true, Ordering::Relaxed);
        while let Some(text) = pending.pop_front() {
            let _ = channel.send_text(&text).await;
        }
    }
}

/// Reads a data channel until it closes: its text messages become [`LinkEvent::Status`]; the link's own status
/// channel (`status`) also learns when it opens.
fn observe(channel: Arc<dyn DataChannel>, key: PeerKey, events: mpsc::UnboundedSender<LinkEvent>, status: Option<Arc<StatusChannel>>) {
    tokio::spawn(async move {
        while let Some(event) = channel.poll().await {
            match event {
                DataChannelEvent::OnOpen => {
                    if let Some(status) = &status {
                        status.opened(&channel).await;
                    }
                }
                DataChannelEvent::OnMessage(message) if message.is_string => {
                    let text = String::from_utf8_lossy(&message.data).into_owned();
                    if events.send(LinkEvent::Status { key: key.clone(), text }).is_err() {
                        break;
                    }
                }
                DataChannelEvent::OnClose => {
                    if let Some(status) = &status {
                        status.open.store(false, Ordering::Relaxed);
                    }
                    break;
                }
                _ => {}
            }
        }
    });
}

/// How links are made.
#[derive(Clone, Debug, Default)]
pub struct LinkConfig {
    pub ice_servers: Vec<IceServer>,
    /// Only relayed candidates (through TURN): for networks where nothing else reaches the other side.
    pub relay_only: bool,
}

struct Handler {
    key: PeerKey,
    link: u64,
    events: mpsc::UnboundedSender<LinkEvent>,
    /// Audio and video packets go on a channel of their own, so decoding never waits behind negotiation.
    media: mpsc::UnboundedSender<LinkEvent>,
    /// The incoming video tracks, to ask their senders for keyframes.
    video_tracks: Arc<Mutex<Vec<Arc<dyn TrackRemote>>>>,
    /// Each negotiated video payload type's codec.
    video_formats: Arc<std::sync::Mutex<HashMap<u8, VideoCodec>>>,
    status: Arc<StatusChannel>,
}

#[async_trait::async_trait]
impl PeerConnectionEventHandler for Handler {
    async fn on_ice_candidate(&self, event: RTCPeerConnectionIceEvent) {
        if let Ok(init) = event.candidate.to_json() {
            let candidate = Candidate { candidate: init.candidate, sdp_mid: init.sdp_mid, sdp_mline_index: init.sdp_mline_index };
            let _ = self.events.send(LinkEvent::Candidate { key: self.key.clone(), link: self.link, candidate });
        }
    }

    async fn on_ice_gathering_state_change(&self, state: RTCIceGatheringState) {
        if state == RTCIceGatheringState::Complete {
            let _ = self.events.send(LinkEvent::GatheringComplete { key: self.key.clone() });
        }
    }

    async fn on_connection_state_change(&self, state: RTCPeerConnectionState) {
        let state = match state {
            RTCPeerConnectionState::Connected => LinkState::Connected,
            RTCPeerConnectionState::Disconnected => LinkState::Disconnected,
            RTCPeerConnectionState::Failed => LinkState::Failed,
            RTCPeerConnectionState::Closed => LinkState::Closed,
            _ => LinkState::Connecting,
        };
        let _ = self.events.send(LinkEvent::State { key: self.key.clone(), link: self.link, state });
    }

    /// A data channel the other side opened: read, and taken as the status channel when it is one.
    async fn on_data_channel(&self, channel: Arc<dyn DataChannel>) {
        let (key, events, status) = (self.key.clone(), self.events.clone(), self.status.clone());
        tokio::spawn(async move {
            let label = channel.label().await.unwrap_or_default();
            let adopted = label == STATUS_CHANNEL && status.adopt(&channel).await;
            observe(channel, key, events, adopted.then_some(status));
        });
    }

    async fn on_track(&self, track: Arc<dyn TrackRemote>) {
        let kind = track.kind().await;
        if kind == RtpCodecKind::Video {
            self.video_tracks.lock().await.push(Arc::clone(&track));
        }
        let key = self.key.clone();
        let events = self.media.clone();
        let formats = self.video_formats.clone();
        tokio::spawn(async move {
            while let Some(event) = track.poll().await {
                match event {
                    TrackRemoteEvent::OnRtpPacket(packet) => {
                        let sent = if kind == RtpCodecKind::Audio {
                            events.send(LinkEvent::Audio { key: key.clone(), sequence: packet.header.sequence_number, payload: packet.payload })
                        } else {
                            let codec = formats.lock().ok().and_then(|formats| formats.get(&packet.header.payload_type).copied());
                            events.send(LinkEvent::Video { key: key.clone(), codec, packet: Box::new(packet) })
                        };
                        if sent.is_err() {
                            break;
                        }
                    }
                    TrackRemoteEvent::OnEnded => break,
                    _ => {}
                }
            }
        });
    }
}

fn opus_codec() -> RTCRtpCodecParameters {
    RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec {
            mime_type: MIME_TYPE_OPUS.to_owned(),
            clock_rate: 48_000,
            channels: 2,
            sdp_fmtp_line: "minptime=10;useinbandfec=1".to_owned(),
            rtcp_feedback: vec![],
        },
        payload_type: OPUS_PAYLOAD_TYPE,
    }
}

/// What the other side's receiver said about the video a link sends, since it was last read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoFeedback {
    /// It asked for a keyframe (a picture loss indication, or a full intra request).
    pub keyframe: bool,
    /// Its estimate of what it can take (REMB, which the media server sends), in kbit/s.
    pub remb_kbps: Option<u32>,
    /// The fraction of packets it lost, in its latest report.
    pub loss: Option<f32>,
}

/// Reads the RTCP that arrives for the video a link sends (`ssrc`) into its [`VideoFeedback`], and passes every
/// packet on unchanged to the interceptors that act on them (NACK, reports).
struct FeedbackInterceptor {
    ssrc: u32,
    feedback: Arc<std::sync::Mutex<VideoFeedback>>,
    reads: VecDeque<TaggedPacket>,
    writes: VecDeque<TaggedPacket>,
}

impl FeedbackInterceptor {
    fn read(&self, packets: &[Box<dyn rtc::rtcp::Packet>]) {
        let Ok(mut feedback) = self.feedback.lock() else { return };
        for packet in packets {
            let packet = packet.as_any();
            if let Some(pli) = packet.downcast_ref::<PictureLossIndication>() {
                feedback.keyframe |= pli.media_ssrc == self.ssrc;
            } else if let Some(fir) = packet.downcast_ref::<FullIntraRequest>() {
                feedback.keyframe |= fir.fir.iter().any(|entry| entry.ssrc == self.ssrc);
            } else if let Some(remb) = packet.downcast_ref::<ReceiverEstimatedMaximumBitrate>() {
                // One estimate for the whole connection, whichever streams it names.
                feedback.remb_kbps = Some((remb.bitrate / 1000.0) as u32);
            } else {
                let reports = match (packet.downcast_ref::<ReceiverReport>(), packet.downcast_ref::<SenderReport>()) {
                    (Some(report), _) => &report.reports,
                    (_, Some(report)) => &report.reports,
                    _ => continue,
                };
                if let Some(report) = reports.iter().find(|report| report.ssrc == self.ssrc) {
                    feedback.loss = Some(report.fraction_lost as f32 / 256.0);
                }
            }
        }
    }
}

impl rtc::sansio::Protocol<TaggedPacket, TaggedPacket, ()> for FeedbackInterceptor {
    type Rout = TaggedPacket;
    type Wout = TaggedPacket;
    type Eout = ();
    type Error = rtc::shared::error::Error;
    type Time = Instant;

    fn handle_read(&mut self, message: TaggedPacket) -> Result<(), Self::Error> {
        if let Packet::Rtcp(packets) = &message.message.packet {
            self.read(packets);
        }
        self.reads.push_back(message);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<Self::Rout> {
        self.reads.pop_front()
    }

    fn handle_write(&mut self, message: TaggedPacket) -> Result<(), Self::Error> {
        self.writes.push_back(message);
        Ok(())
    }

    fn poll_write(&mut self) -> Option<Self::Wout> {
        self.writes.pop_front()
    }
}

impl Interceptor for FeedbackInterceptor {
    fn bind_local_stream(&mut self, _: &StreamInfo) {}
    fn unbind_local_stream(&mut self, _: &StreamInfo) {}
    fn bind_remote_stream(&mut self, _: &StreamInfo) {}
    fn unbind_remote_stream(&mut self, _: &StreamInfo) {}
}

/// The codec a link sends now, and whether it could move to another without renegotiating.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoSending {
    pub codec: VideoCodec,
    pub can_switch: bool,
}

/// A link's outgoing video: its frames packetized here, in the codec negotiated.
struct VideoOut {
    track: Arc<TrackLocalStaticRTP>,
    sender: Arc<dyn RtpSender>,
    ssrc: u32,
    codecs: Vec<VideoCodec>,
    feedback: Arc<std::sync::Mutex<VideoFeedback>>,
    state: Mutex<VideoOutState>,
}

struct VideoOutState {
    /// The codecs negotiated for sending, in this link's order, with the payload type each goes under.
    negotiated: Vec<(VideoCodec, u8)>,
    /// Codecs given up in this call (their encoder failed).
    given_up: Vec<VideoCodec>,
    payloader: Option<(VideoCodec, Box<dyn Payloader>)>,
    sequence: u16,
    timestamp: u32,
    last_frame: Option<Instant>,
}

impl VideoOutState {
    fn current(&self) -> Option<(VideoCodec, u8)> {
        self.negotiated.iter().copied().find(|(codec, _)| !self.given_up.contains(codec))
    }

    fn sending(&self) -> Option<VideoSending> {
        let (codec, _) = self.current()?;
        let others = self.negotiated.iter().filter(|(other, _)| *other != codec && !self.given_up.contains(other)).count();
        Some(VideoSending { codec, can_switch: others > 0 })
    }
}

/// Each link's number, for [`PeerLink::id`].
static NEXT_LINK: AtomicU64 = AtomicU64::new(1);

/// One peer connection.
pub struct PeerLink {
    pub key: PeerKey,
    id: u64,
    connection: Arc<dyn PeerConnection>,
    audio: Option<MediaSender>,
    video: Option<VideoOut>,
    video_tracks: Arc<Mutex<Vec<Arc<dyn TrackRemote>>>>,
    video_formats: Arc<std::sync::Mutex<HashMap<u8, VideoCodec>>>,
    /// The video codecs this link offers or takes, best first.
    codecs: Vec<VideoCodec>,
    status: Arc<StatusChannel>,
    /// Whether this link carries the status channel (camera and microphone links; screens have none).
    carries_status: bool,
    events: mpsc::UnboundedSender<LinkEvent>,
}

struct MediaSender {
    track: Arc<TrackLocalStaticSample>,
    sender: Arc<dyn RtpSender>,
    ssrc: u32,
    payload_type: Mutex<Option<u8>>,
}

fn random_u32() -> u32 {
    let mut bytes = [0u8; 4];
    getrandom::fill(&mut bytes).expect("the system's random source");
    u32::from_le_bytes(bytes)
}

fn media_track(key: &PeerKey, kind: RtpCodecKind, ssrc: u32, codec: RTCRtpCodec) -> MediaStreamTrack {
    let label = format!("vox-nubis-{kind}");
    MediaStreamTrack::new(
        format!("vox-nubis-{}", key.session),
        label.clone(),
        label,
        kind,
        vec![RTCRtpEncodingParameters { rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() }, codec, ..Default::default() }],
    )
}

async fn add_sender(connection: &Arc<dyn PeerConnection>, key: &PeerKey, kind: RtpCodecKind, codec: RTCRtpCodecParameters) -> Result<MediaSender, EngineError> {
    let ssrc = random_u32();
    let track = Arc::new(TrackLocalStaticSample::new(Instant::now(), media_track(key, kind, ssrc, codec.rtp_codec)).map_err(webrtc_error)?);
    let sender = connection.add_track(Arc::clone(&track) as Arc<dyn TrackLocal>).await.map_err(webrtc_error)?;
    Ok(MediaSender { track, sender, ssrc, payload_type: Mutex::new(None) })
}

async fn add_video_sender(connection: &Arc<dyn PeerConnection>, key: &PeerKey, ssrc: u32, codecs: &[VideoCodec], feedback: Arc<std::sync::Mutex<VideoFeedback>>) -> Result<VideoOut, EngineError> {
    let first = codecs.first().copied().unwrap_or(VideoCodec::Vp8);
    let track = Arc::new(TrackLocalStaticRTP::new(media_track(key, RtpCodecKind::Video, ssrc, first.rtp_codec().rtp_codec)));
    let sender = connection.add_track(Arc::clone(&track) as Arc<dyn TrackLocal>).await.map_err(webrtc_error)?;
    let state = VideoOutState { negotiated: Vec::new(), given_up: Vec::new(), payloader: None, sequence: random_u32() as u16, timestamp: random_u32(), last_frame: None };
    Ok(VideoOut { track, sender, ssrc, codecs: codecs.to_vec(), feedback, state: Mutex::new(state) })
}

/// The codec a negotiated format is, where it is one of `codecs`.
fn negotiated_codec(parameters: &RTCRtpCodecParameters, codecs: &[VideoCodec]) -> Option<VideoCodec> {
    let subtype = parameters.rtp_codec.mime_type.split('/').nth(1)?;
    VideoCodec::from_format(subtype, &parameters.rtp_codec.sdp_fmtp_line).filter(|codec| codecs.contains(codec))
}

async fn receive_only(connection: &Arc<dyn PeerConnection>, kind: RtpCodecKind) -> Result<(), EngineError> {
    connection
        .add_transceiver_from_kind(kind, Some(RTCRtpTransceiverInit { direction: RTCRtpTransceiverDirection::Recvonly, ..Default::default() }))
        .await
        .map(|_| ())
        .map_err(webrtc_error)
}

impl MediaSender {
    async fn write(&self, data: &[u8], duration: std::time::Duration) -> Result<(), EngineError> {
        let mut payload_type = self.payload_type.lock().await;
        if payload_type.is_none() {
            let Ok(parameters) = self.sender.get_parameters().await else { return Ok(()) };
            *payload_type = parameters.rtp_parameters.codecs.first().map(|codec| codec.payload_type);
        }
        let Some(payload_type) = *payload_type else { return Ok(()) };
        let sample = Sample { data: Bytes::copy_from_slice(data), duration, ..Sample::new(Instant::now()) };
        self.track.sample_writer(self.ssrc, payload_type).write_sample(&sample).await.map_err(webrtc_error)
    }
}

impl PeerLink {
    /// Makes a link. `send_audio`, `send_video`: this client's microphone and camera go on it (the mesh, and the
    /// media server's publisher connection). Without them, it only receives. `codecs`: the video codecs it offers
    /// or takes, best first (VP8 alone when empty). Camera and microphone links (`key`'s room type `video`) carry
    /// the status channel.
    pub async fn new(
        key: PeerKey,
        config: &LinkConfig,
        send_audio: bool,
        send_video: bool,
        codecs: &[VideoCodec],
        events: mpsc::UnboundedSender<LinkEvent>,
        media: mpsc::UnboundedSender<LinkEvent>,
    ) -> Result<Self, EngineError> {
        let codecs = if codecs.is_empty() { vec![VideoCodec::Vp8] } else { codecs.to_vec() };
        let carries_status = key.room_type == talk_api::signaling::ROOM_VIDEO;
        let mut media_engine = MediaEngine::default();
        media_engine.register_codec(opus_codec(), RtpCodecKind::Audio).map_err(webrtc_error)?;
        for codec in &codecs {
            media_engine.register_codec(codec.rtp_codec(), RtpCodecKind::Video).map_err(webrtc_error)?;
        }
        // Keyframe requests as Janus asks for them, and its bandwidth estimate; NACK, PLI and transport-wide
        // feedback come with the default interceptors.
        media_engine.register_feedback(RTCPFeedback { typ: "ccm".into(), parameter: "fir".into() }, RtpCodecKind::Video);
        media_engine.register_feedback(RTCPFeedback { typ: "goog-remb".into(), parameter: String::new() }, RtpCodecKind::Video);
        let video_ssrc = random_u32();
        let feedback = Arc::new(std::sync::Mutex::new(VideoFeedback::default()));
        let interceptor = FeedbackInterceptor { ssrc: video_ssrc, feedback: feedback.clone(), reads: VecDeque::new(), writes: VecDeque::new() };
        let registry = register_default_interceptors(Registry::new(), &mut media_engine).map_err(webrtc_error)?.with(Slot::from(14_000), interceptor);
        let ice_servers = config
            .ice_servers
            .iter()
            .map(|server| RTCIceServer {
                urls: server.urls.clone(),
                username: server.username.clone().unwrap_or_default(),
                credential: server.credential.clone().unwrap_or_default(),
            })
            .collect();
        let mut builder = RTCConfigurationBuilder::new().with_ice_servers(ice_servers);
        if config.relay_only {
            builder = builder.with_ice_transport_policy(RTCIceTransportPolicy::Relay);
        }
        let video_tracks = Arc::new(Mutex::new(Vec::new()));
        let video_formats = Arc::new(std::sync::Mutex::new(HashMap::new()));
        let status = Arc::new(StatusChannel::default());
        let id = NEXT_LINK.fetch_add(1, Ordering::Relaxed);
        let handler = Arc::new(Handler {
            key: key.clone(),
            link: id,
            events: events.clone(),
            media,
            video_tracks: video_tracks.clone(),
            video_formats: video_formats.clone(),
            status: status.clone(),
        });
        // An ICE restart follows a network change, so it binds new sockets and gathers its candidates anew: the
        // old ones may name an address that is gone, or a mapping the NAT dropped.
        let settings = SettingEngineBuilder::new().with_discard_local_candidates_during_ice_restart(true).build();
        let connection = PeerConnectionBuilder::new()
            .with_configuration(builder.build())
            .with_setting_engine(settings)
            .with_media_engine(media_engine)
            .with_interceptor_registry(registry)
            .with_handler(handler)
            .with_udp_addrs(vec!["0.0.0.0:0"])
            .build()
            .await
            .map_err(webrtc_error)?;
        let connection: Arc<dyn PeerConnection> = Arc::new(connection);

        let audio = if send_audio {
            Some(add_sender(&connection, &key, RtpCodecKind::Audio, opus_codec()).await?)
        } else {
            receive_only(&connection, RtpCodecKind::Audio).await?;
            None
        };
        let video = if send_video {
            Some(add_video_sender(&connection, &key, video_ssrc, &codecs, feedback).await?)
        } else {
            receive_only(&connection, RtpCodecKind::Video).await?;
            None
        };
        Ok(Self { key, id, connection, audio, video, video_tracks, video_formats, codecs, status, carries_status, events })
    }

    /// The video codecs this link offers or takes, best first.
    pub fn codecs(&self) -> &[VideoCodec] {
        &self.codecs
    }

    /// Offers every codec of the link's list, in its order: adding the camera's track left only its first.
    async fn offer_every_codec(&self) -> Result<(), EngineError> {
        let Some(video) = &self.video else { return Ok(()) };
        let preferences: Vec<RTCRtpCodecParameters> = self.codecs.iter().map(|codec| codec.rtp_codec()).collect();
        for transceiver in self.connection.get_transceivers().await {
            let Ok(Some(sender)) = transceiver.sender().await else { continue };
            let Ok(parameters) = sender.get_parameters().await else { continue };
            if parameters.encodings.iter().any(|encoding| encoding.rtp_coding_parameters.ssrc == Some(video.ssrc)) {
                transceiver.set_codec_preferences(preferences.clone()).await.map_err(webrtc_error)?;
            }
        }
        Ok(())
    }

    /// After a negotiation: which codecs each video payload type is, and which this link can send.
    async fn negotiated(&self) {
        let local = self.connection.local_description().await.map(|description| description.sdp).unwrap_or_default();
        let remote = self.connection.remote_description().await.map(|description| description.sdp).unwrap_or_default();
        let formats: HashMap<u8, VideoCodec> = video_formats(&local).into_iter().chain(video_formats(&remote)).filter_map(|format| Some((format.payload_type, format.codec?))).collect();
        if let Ok(mut known) = self.video_formats.lock() {
            *known = formats;
        }
        let Some(video) = &self.video else { return };
        let Ok(parameters) = video.sender.get_parameters().await else { return };
        let negotiated: Vec<(VideoCodec, u8)> = video
            .codecs
            .iter()
            .filter_map(|codec| parameters.rtp_parameters.codecs.iter().find(|format| negotiated_codec(format, &[*codec]).is_some()).map(|format| (*codec, format.payload_type)))
            .collect();
        video.state.lock().await.negotiated = negotiated;
    }

    /// The codec this link sends its video in, once negotiated.
    pub async fn video_sending(&self) -> Option<VideoSending> {
        self.video.as_ref()?.state.lock().await.sending()
    }

    /// Gives `codec` up for this link's video (its encoder failed): it moves to the next codec both sides took,
    /// without renegotiating. Returns the codec it sends now, if any.
    pub async fn give_up_video_codec(&self, codec: VideoCodec) -> Option<VideoCodec> {
        let video = self.video.as_ref()?;
        let mut state = video.state.lock().await;
        if !state.given_up.contains(&codec) {
            state.given_up.push(codec);
        }
        state.current().map(|(codec, _)| codec)
    }

    /// What the other side said about this link's video since the last call.
    pub fn take_video_feedback(&self) -> VideoFeedback {
        self.video.as_ref().and_then(|video| video.feedback.lock().ok().map(|mut feedback| std::mem::take(&mut *feedback))).unwrap_or_default()
    }

    /// This link's number, unique in the process; its negotiation events carry it.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Makes the offer and sets it as the local description. A link that carries the status channel opens it
    /// first, so the offer has its data section.
    pub async fn create_offer(&self) -> Result<String, EngineError> {
        if self.carries_status && self.status.channel.lock().await.is_none() {
            let channel = self.connection.create_data_channel(STATUS_CHANNEL, None).await.map_err(webrtc_error)?;
            self.status.adopt(&channel).await;
            observe(channel, self.key.clone(), self.events.clone(), Some(self.status.clone()));
        }
        self.offer_every_codec().await?;
        let offer = self.connection.create_offer(None).await.map_err(webrtc_error)?;
        let sdp = offer.sdp.clone();
        self.connection.set_local_description(offer).await.map_err(webrtc_error)?;
        Ok(sdp)
    }

    /// Makes an offer that restarts ICE on this connection (new credentials, new sockets, candidates gathered
    /// anew) and sets it as the local description. Media, data channels and DTLS stay as they are.
    pub async fn restart_ice(&self) -> Result<String, EngineError> {
        let offer = self.connection.create_offer(Some(RTCOfferOptions { ice_restart: true })).await.map_err(webrtc_error)?;
        let sdp = offer.sdp.clone();
        self.connection.set_local_description(offer).await.map_err(webrtc_error)?;
        Ok(sdp)
    }

    /// Whether `sdp` is the other side's description already applied (an offer that came twice).
    pub async fn has_remote(&self, sdp: &str) -> bool {
        self.connection.remote_description().await.is_some_and(|description| description.sdp == sdp)
    }

    /// Takes the other side's offer and makes the answer: on a new link, or on this one again when the other side
    /// renegotiates it (an ICE restart of theirs, which restarts this side's too).
    pub async fn accept_offer(&self, sdp: &str) -> Result<String, EngineError> {
        let offer_has_data = sdp.contains("m=application");
        let offer = RTCSessionDescription::offer(sdp.to_string()).map_err(webrtc_error)?;
        self.connection.set_remote_description(offer).await.map_err(webrtc_error)?;
        let answer = self.connection.create_answer(None).await.map_err(webrtc_error)?;
        let sdp = answer.sdp.clone();
        self.connection.set_local_description(answer).await.map_err(webrtc_error)?;
        // A status channel of its own too, as Talk's web client opens one on every connection: the media server
        // sends nothing on a subscriber connection until the subscriber opens a channel (*verified*, Janus 1.4).
        if self.carries_status && offer_has_data && self.status.channel.lock().await.is_none() {
            let channel = self.connection.create_data_channel(STATUS_CHANNEL, None).await.map_err(webrtc_error)?;
            let adopted = self.status.adopt(&channel).await;
            observe(channel, self.key.clone(), self.events.clone(), adopted.then(|| self.status.clone()));
        }
        self.negotiated().await;
        Ok(sdp)
    }

    pub async fn apply_answer(&self, sdp: &str) -> Result<(), EngineError> {
        let answer = RTCSessionDescription::answer(sdp.to_string()).map_err(webrtc_error)?;
        self.connection.set_remote_description(answer).await.map_err(webrtc_error)?;
        self.negotiated().await;
        Ok(())
    }

    pub async fn add_candidate(&self, candidate: &Candidate) -> Result<(), EngineError> {
        let init = webrtc::peer_connection::RTCIceCandidateInit {
            candidate: candidate.candidate.clone(),
            sdp_mid: candidate.sdp_mid.clone(),
            sdp_mline_index: candidate.sdp_mline_index,
            ..Default::default()
        };
        self.connection.add_ice_candidate(init).await.map_err(webrtc_error)
    }

    /// Whether this link carries the microphone.
    pub fn sends_audio(&self) -> bool {
        self.audio.is_some()
    }

    /// Sends one Opus packet (20 ms). Before negotiation finished it is dropped.
    pub async fn send_audio(&self, packet: &[u8]) -> Result<(), EngineError> {
        match &self.audio {
            Some(audio) => audio.write(packet, crate::audio::PACKET_DURATION).await,
            None => Ok(()),
        }
    }

    /// Whether this link carries the camera.
    pub fn sends_video(&self) -> bool {
        self.video.is_some()
    }

    /// Sends one encoded video frame of `codec`, split into RTP packets, if that is the codec this link sends now
    /// (returns how many packets went: 0 where it did not). Before negotiation finished it is dropped.
    pub async fn send_video(&self, codec: VideoCodec, frame: &[u8]) -> Result<usize, EngineError> {
        let Some(video) = &self.video else { return Ok(0) };
        let mut state = video.state.lock().await;
        let Some((current, payload_type)) = state.current() else { return Ok(0) };
        if current != codec {
            return Ok(0);
        }
        if state.payloader.as_ref().is_none_or(|(known, _)| *known != codec) {
            state.payloader = Some((codec, codec.payloader()));
        }
        // The timestamp follows the frames' real times, in the 90 kHz video clock.
        let now = Instant::now();
        if let Some(last) = state.last_frame {
            let ticks = (now.duration_since(last).as_micros() * 9 / 100).max(1) as u32;
            state.timestamp = state.timestamp.wrapping_add(ticks);
        }
        state.last_frame = Some(now);
        let payloads = match state.payloader.as_mut() {
            Some((_, payloader)) => payloader.payload(RTP_MTU - 12, &Bytes::copy_from_slice(frame)).map_err(webrtc_error)?,
            None => return Ok(0),
        };
        let count = payloads.len();
        for (index, payload) in payloads.into_iter().enumerate() {
            let header = rtc::rtp::header::Header {
                version: 2,
                marker: index + 1 == count,
                payload_type,
                sequence_number: state.sequence,
                timestamp: state.timestamp,
                ssrc: video.ssrc,
                ..Default::default()
            };
            state.sequence = state.sequence.wrapping_add(1);
            // Unbound (negotiation not done, or the connection closed): dropped.
            if video.track.write_rtp(rtc::rtp::Packet { header, payload }).await.is_err() {
                return Ok(index);
            }
        }
        Ok(count)
    }

    /// Tells the other side something on the status channel; before the channel opens, it waits.
    pub async fn send_status(&self, message: &StatusMessage) {
        if self.carries_status {
            self.status.send(message.to_json()).await;
        }
    }

    /// Asks the other side for a keyframe (a picture loss indication), when a picture could not be decoded.
    pub async fn request_keyframe(&self) {
        for track in self.video_tracks.lock().await.iter() {
            for media_ssrc in track.ssrcs().await {
                let pli = rtc::rtcp::payload_feedbacks::picture_loss_indication::PictureLossIndication { sender_ssrc: 0, media_ssrc };
                let _ = track.write_rtcp(vec![Box::new(pli)]).await;
            }
        }
    }

    pub async fn close(&self) {
        let _ = self.connection.close().await;
    }

    /// The local description, once set: for tests and diagnostics.
    pub async fn local_sdp(&self) -> Option<String> {
        self.connection.local_description().await.map(|description| description.sdp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{CapturePipeline, Passthrough, PlaybackStream, Tone};
    use std::time::Duration;

    /// Two links in one process, connected through their own candidates: audio goes from one to the other.
    #[tokio::test]
    async fn two_links_carry_opus_audio() {
        let (offer_events, mut offer_rx) = mpsc::unbounded_channel();
        let (answer_events, mut answer_rx) = mpsc::unbounded_channel();
        let config = LinkConfig::default();
        let offerer = PeerLink::new(PeerKey::video("answerer"), &config, true, false, &[], offer_events.clone(), offer_events).await.unwrap();
        let answerer = PeerLink::new(PeerKey::video("offerer"), &config, false, false, &[], answer_events.clone(), answer_events).await.unwrap();

        let offer = offerer.create_offer().await.unwrap();
        assert!(offer.contains("opus/48000/2"));
        let answer = answerer.accept_offer(&offer).await.unwrap();
        offerer.apply_answer(&answer).await.unwrap();

        let mut capture = CapturePipeline::new(Box::new(Passthrough)).unwrap();
        let mut playback = PlaybackStream::new().unwrap();
        let mut tone = Tone::new(440.0, 0.5);
        let mut received = 0;
        let mut connected = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let mut ticker = tokio::time::interval(Duration::from_millis(10));
        while tokio::time::Instant::now() < deadline && received < 50 {
            tokio::select! {
                Some(event) = offer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => answerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::State { state: LinkState::Connected, .. } => connected = true,
                    _ => {}
                },
                Some(event) = answer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => offerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::Audio { sequence, payload, .. } => {
                        playback.push(sequence, &payload).unwrap();
                        received += 1;
                    }
                    _ => {}
                },
                _ = ticker.tick() => {
                    if connected {
                        if let Some(encoded) = capture.push(&tone.next_frame()).unwrap() {
                            offerer.send_audio(&encoded.packet).await.unwrap();
                        }
                    }
                }
            }
        }
        assert!(connected, "the links connected");
        assert!(received >= 50, "audio arrived: {received} packets");
        let mut loudest = -96.0f32;
        while let Some(frame) = playback.pop() {
            loudest = loudest.max(crate::audio::level_dbfs(&frame));
        }
        assert!(loudest > -12.0, "the tone came through: {loudest} dBFS");
        offerer.close().await;
        answerer.close().await;
    }

    /// An ICE restart on two connected links: new credentials, new sockets, and the audio goes on over the
    /// restarted connection (the old sockets are gone, so nothing else could carry it).
    #[tokio::test]
    async fn an_ice_restart_keeps_the_connection() {
        let (offer_events, mut offer_rx) = mpsc::unbounded_channel();
        let (answer_events, mut answer_rx) = mpsc::unbounded_channel();
        let config = LinkConfig::default();
        let offerer = PeerLink::new(PeerKey::video("answerer"), &config, true, false, &[], offer_events.clone(), offer_events).await.unwrap();
        let answerer = PeerLink::new(PeerKey::video("offerer"), &config, false, false, &[], answer_events.clone(), answer_events).await.unwrap();
        let first = offerer.create_offer().await.unwrap();
        let answer = answerer.accept_offer(&first).await.unwrap();
        offerer.apply_answer(&answer).await.unwrap();
        let ufrag = |sdp: &str| sdp.lines().find_map(|line| line.strip_prefix("a=ice-ufrag:")).map(str::to_string);

        let mut capture = CapturePipeline::new(Box::new(Passthrough)).unwrap();
        let mut tone = Tone::new(440.0, 0.5);
        let (mut connected, mut restarted, mut received_after, mut received) = (false, None::<String>, 0, 0);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let mut ticker = tokio::time::interval(Duration::from_millis(10));
        while tokio::time::Instant::now() < deadline && received_after < 50 {
            tokio::select! {
                Some(event) = offer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => answerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::State { state: LinkState::Connected, .. } => connected = true,
                    _ => {}
                },
                Some(event) = answer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => offerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::Audio { .. } => {
                        received += 1;
                        if restarted.is_some() {
                            received_after += 1;
                        }
                    }
                    _ => {}
                },
                _ = ticker.tick() => {
                    if connected {
                        if let Some(encoded) = capture.push(&tone.next_frame()).unwrap() {
                            offerer.send_audio(&encoded.packet).await.unwrap();
                        }
                    }
                    // Restart once audio flows; the answerer takes the new offer on its connection.
                    if received >= 20 && restarted.is_none() {
                        let offer = offerer.restart_ice().await.unwrap();
                        let answer = answerer.accept_offer(&offer).await.unwrap();
                        offerer.apply_answer(&answer).await.unwrap();
                        restarted = Some(offer);
                    }
                }
            }
        }
        let restart = restarted.expect("restarted");
        assert_ne!(ufrag(&restart), ufrag(&first), "new ICE credentials");
        assert!(received_after >= 50, "audio after the restart: {received_after} packets");
        offerer.close().await;
        answerer.close().await;
    }

    /// The status channel: each side opens one, and messages go both ways, those sent before it opened included.
    #[tokio::test]
    async fn two_links_carry_status_messages() {
        let (offer_events, mut offer_rx) = mpsc::unbounded_channel();
        let (answer_events, mut answer_rx) = mpsc::unbounded_channel();
        let config = LinkConfig::default();
        let offerer = PeerLink::new(PeerKey::video("answerer"), &config, true, false, &[], offer_events.clone(), offer_events).await.unwrap();
        let answerer = PeerLink::new(PeerKey::video("offerer"), &config, false, false, &[], answer_events.clone(), answer_events).await.unwrap();
        let offer = offerer.create_offer().await.unwrap();
        assert!(offer.contains("m=application"), "the offer has a data section");
        offerer.send_status(&StatusMessage::AudioOff).await;
        let answer = answerer.accept_offer(&offer).await.unwrap();
        offerer.apply_answer(&answer).await.unwrap();
        let (mut at_answerer, mut at_offerer, mut replied) = (Vec::new(), Vec::new(), false);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while tokio::time::Instant::now() < deadline && (at_answerer.len() < 2 || at_offerer.is_empty()) {
            tokio::select! {
                Some(event) = offer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => answerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::State { state: LinkState::Connected, .. } => offerer.send_status(&StatusMessage::Speaking).await,
                    LinkEvent::Status { text, .. } => at_offerer.push(StatusMessage::parse(&text)),
                    _ => {}
                },
                Some(event) = answer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => offerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::Status { text, .. } => {
                        at_answerer.push(StatusMessage::parse(&text));
                        if !replied {
                            replied = true;
                            answerer.send_status(&StatusMessage::VideoOn).await;
                        }
                    }
                    _ => {}
                },
                _ = tokio::time::sleep(Duration::from_millis(50)) => {}
            }
        }
        assert_eq!(at_answerer, vec![Some(StatusMessage::AudioOff), Some(StatusMessage::Speaking)], "in order, the early one first");
        assert_eq!(at_offerer, vec![Some(StatusMessage::VideoOn)], "the answerer's message arrives");
        offerer.close().await;
        answerer.close().await;
    }

    /// The same with the camera, in each codec libvpx has: the offerer sends the first of its codecs the answerer
    /// took, asks get answered with a keyframe, and when it gives VP9 up, it moves to VP8 without renegotiating and
    /// the pictures go on.
    #[cfg(feature = "video")]
    #[tokio::test]
    async fn two_links_carry_video_and_move_to_vp8() {
        use crate::video::{EncoderSettings, I420Frame, VideoReceiver, VpxEncoder};
        let (offer_events, mut offer_rx) = mpsc::unbounded_channel();
        let (answer_events, mut answer_rx) = mpsc::unbounded_channel();
        let config = LinkConfig::default();
        let codecs = [VideoCodec::Vp9, VideoCodec::Vp8];
        let offerer = PeerLink::new(PeerKey::video("answerer"), &config, false, true, &codecs, offer_events.clone(), offer_events).await.unwrap();
        let answerer = PeerLink::new(PeerKey::video("offerer"), &config, false, false, &[VideoCodec::Vp8, VideoCodec::Av1, VideoCodec::Vp9], answer_events.clone(), answer_events).await.unwrap();
        let offer = offerer.create_offer().await.unwrap();
        let offered: Vec<Option<VideoCodec>> = video_formats(&offer).into_iter().map(|format| format.codec).filter(Option::is_some).collect();
        assert_eq!(offered, vec![Some(VideoCodec::Vp9), Some(VideoCodec::Vp8)], "both, in the link's order");
        assert!(offer.contains("goog-remb") && offer.contains("ccm fir"));
        let answer = answerer.accept_offer(&offer).await.unwrap();
        offerer.apply_answer(&answer).await.unwrap();
        assert_eq!(offerer.video_sending().await, Some(VideoSending { codec: VideoCodec::Vp9, can_switch: true }));

        let settings = |codec| (codec, VpxEncoder::new(codec, &EncoderSettings { width: 320, height: 240, bitrate_kbps: 600, fps: 30 }).unwrap());
        let mut encoder = settings(VideoCodec::Vp9);
        let mut receivers: HashMap<VideoCodec, VideoReceiver> = HashMap::new();
        let mut pictures: HashMap<VideoCodec, usize> = HashMap::new();
        let (mut connected, mut index, mut asked, mut keyframe_asked) = (false, 0u32, false, false);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        let mut ticker = tokio::time::interval(Duration::from_millis(33));
        while tokio::time::Instant::now() < deadline && pictures.get(&VideoCodec::Vp8).copied().unwrap_or(0) < 20 {
            tokio::select! {
                Some(event) = offer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => answerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::State { state: LinkState::Connected, .. } => connected = true,
                    _ => {}
                },
                Some(event) = answer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => offerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::Video { codec: Some(codec), packet, .. } => {
                        let receiver = receivers.entry(codec).or_insert_with(|| VideoReceiver::with_decoder(codec, None).unwrap());
                        *pictures.entry(codec).or_default() += receiver.push(*packet).len();
                    }
                    _ => {}
                },
                _ = ticker.tick() => if connected {
                    let decoded = pictures.get(&VideoCodec::Vp9).copied().unwrap_or(0);
                    if decoded >= 10 && !asked {
                        asked = true;
                        answerer.request_keyframe().await;
                    }
                    let feedback = offerer.take_video_feedback();
                    keyframe_asked |= feedback.keyframe;
                    if keyframe_asked && encoder.0 == VideoCodec::Vp9 && decoded >= 20 {
                        assert_eq!(offerer.give_up_video_codec(VideoCodec::Vp9).await, Some(VideoCodec::Vp8));
                        encoder = settings(VideoCodec::Vp8);
                    }
                    let frame = I420Frame::test_pattern(320, 240, index);
                    let codec = offerer.video_sending().await.unwrap().codec;
                    assert_eq!(codec, encoder.0);
                    for encoded in encoder.1.encode(&frame, index == 0 || feedback.keyframe).unwrap() {
                        offerer.send_video(codec, &encoded.data).await.unwrap();
                    }
                    index += 1;
                },
            }
        }
        assert!(connected);
        assert!(keyframe_asked, "the picture loss indication arrived");
        assert!(pictures.get(&VideoCodec::Vp9).copied().unwrap_or(0) >= 20, "VP9 pictures: {pictures:?}");
        assert!(pictures.get(&VideoCodec::Vp8).copied().unwrap_or(0) >= 20, "VP8 pictures after moving: {pictures:?}");
        offerer.close().await;
        answerer.close().await;
    }
}
