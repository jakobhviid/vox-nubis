//! The media engine: one WebRTC peer connection per [`PeerKey`], on webrtc-rs (ARCHITECTURE.md, "Calls").
//!
//! A link sends this client's Opus audio and VP8 video when it publishes, and receives whatever the other side
//! sends, handed on as RTP packets for decoding. What a link notices arrives as [`LinkEvent`]s on two channels: ICE
//! candidates and state changes on one, which the call's signaling task reads, and media on another, which a media
//! task of its own decodes, so negotiation never holds back a frame.
//!
//! A camera and microphone connection also carries the `status` data channel, on which participants tell their
//! microphone, camera, speaking and name (Talk's web client). Each side opens one (the offerer before its offer, so
//! the offer has a data section), and a link speaks on the first it has, its own or the other side's; what arrives
//! on any data channel comes as [`LinkEvent::Status`].

use crate::controller::PeerKey;
use bytes::Bytes;
use rtc::media::Sample;
use rtc::media_stream::MediaStreamTrack;
use rtc::peer_connection::configuration::media_engine::{MediaEngine, MIME_TYPE_OPUS, MIME_TYPE_VP8};
use rtc::peer_connection::configuration::RTCOfferOptions;
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters, RTCRtpCodingParameters, RTCRtpEncodingParameters, RtpCodecKind};
use rtc::rtp_transceiver::{RTCRtpTransceiverDirection, RTCRtpTransceiverInit};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Instant;
use talk_api::signaling::{Candidate, IceServer, StatusMessage, STATUS_CHANNEL};
use tokio::sync::{mpsc, Mutex};
use webrtc::data_channel::{DataChannel, DataChannelEvent};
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
const VP8_PAYLOAD_TYPE: u8 = 96;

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
    /// A video RTP packet from the other side, for [`crate::video::VideoReceiver`].
    Video { key: PeerKey, packet: Box<rtc::rtp::Packet> },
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
        tokio::spawn(async move {
            while let Some(event) = track.poll().await {
                match event {
                    TrackRemoteEvent::OnRtpPacket(packet) => {
                        let sent = if kind == RtpCodecKind::Audio {
                            events.send(LinkEvent::Audio { key: key.clone(), sequence: packet.header.sequence_number, payload: packet.payload })
                        } else {
                            events.send(LinkEvent::Video { key: key.clone(), packet: Box::new(packet) })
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

fn vp8_codec() -> RTCRtpCodecParameters {
    RTCRtpCodecParameters {
        rtp_codec: RTCRtpCodec { mime_type: MIME_TYPE_VP8.to_owned(), clock_rate: 90_000, channels: 0, sdp_fmtp_line: String::new(), rtcp_feedback: vec![] },
        payload_type: VP8_PAYLOAD_TYPE,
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
    video: Option<MediaSender>,
    video_tracks: Arc<Mutex<Vec<Arc<dyn TrackRemote>>>>,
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

async fn add_sender(connection: &Arc<dyn PeerConnection>, key: &PeerKey, kind: RtpCodecKind, codec: RTCRtpCodecParameters) -> Result<MediaSender, EngineError> {
    let ssrc = random_u32();
    let label = format!("vox-nubis-{kind}");
    let track = Arc::new(
        TrackLocalStaticSample::new(
            Instant::now(),
            MediaStreamTrack::new(
                format!("vox-nubis-{}", key.session),
                label.clone(),
                label,
                kind,
                vec![RTCRtpEncodingParameters {
                    rtp_coding_parameters: RTCRtpCodingParameters { ssrc: Some(ssrc), ..Default::default() },
                    codec: codec.rtp_codec,
                    ..Default::default()
                }],
            ),
        )
        .map_err(webrtc_error)?,
    );
    let sender = connection.add_track(Arc::clone(&track) as Arc<dyn TrackLocal>).await.map_err(webrtc_error)?;
    Ok(MediaSender { track, sender, ssrc, payload_type: Mutex::new(None) })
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
    /// media server's publisher connection). Without them, it only receives. Camera and microphone links (`key`'s
    /// room type `video`) carry the status channel.
    pub async fn new(
        key: PeerKey,
        config: &LinkConfig,
        send_audio: bool,
        send_video: bool,
        events: mpsc::UnboundedSender<LinkEvent>,
        media: mpsc::UnboundedSender<LinkEvent>,
    ) -> Result<Self, EngineError> {
        let carries_status = key.room_type == talk_api::signaling::ROOM_VIDEO;
        let mut media_engine = MediaEngine::default();
        media_engine.register_codec(opus_codec(), RtpCodecKind::Audio).map_err(webrtc_error)?;
        media_engine.register_codec(vp8_codec(), RtpCodecKind::Video).map_err(webrtc_error)?;
        let registry = register_default_interceptors(Registry::new(), &mut media_engine).map_err(webrtc_error)?;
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
        let status = Arc::new(StatusChannel::default());
        let id = NEXT_LINK.fetch_add(1, Ordering::Relaxed);
        let handler = Arc::new(Handler { key: key.clone(), link: id, events: events.clone(), media, video_tracks: video_tracks.clone(), status: status.clone() });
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
            Some(add_sender(&connection, &key, RtpCodecKind::Video, vp8_codec()).await?)
        } else {
            receive_only(&connection, RtpCodecKind::Video).await?;
            None
        };
        Ok(Self { key, id, connection, audio, video, video_tracks, status, carries_status, events })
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
        Ok(sdp)
    }

    pub async fn apply_answer(&self, sdp: &str) -> Result<(), EngineError> {
        let answer = RTCSessionDescription::answer(sdp.to_string()).map_err(webrtc_error)?;
        self.connection.set_remote_description(answer).await.map_err(webrtc_error)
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

    /// Sends one encoded video frame; the packetizer splits it into RTP packets.
    pub async fn send_video(&self, frame: &[u8], duration: std::time::Duration) -> Result<(), EngineError> {
        match &self.video {
            Some(video) => video.write(frame, duration).await,
            None => Ok(()),
        }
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
        let offerer = PeerLink::new(PeerKey::video("answerer"), &config, true, false, offer_events.clone(), offer_events).await.unwrap();
        let answerer = PeerLink::new(PeerKey::video("offerer"), &config, false, false, answer_events.clone(), answer_events).await.unwrap();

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
        let offerer = PeerLink::new(PeerKey::video("answerer"), &config, true, false, offer_events.clone(), offer_events).await.unwrap();
        let answerer = PeerLink::new(PeerKey::video("offerer"), &config, false, false, answer_events.clone(), answer_events).await.unwrap();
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
        let offerer = PeerLink::new(PeerKey::video("answerer"), &config, true, false, offer_events.clone(), offer_events).await.unwrap();
        let answerer = PeerLink::new(PeerKey::video("offerer"), &config, false, false, answer_events.clone(), answer_events).await.unwrap();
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

    /// The same with the camera: VP8 frames go from one link to the other and decode.
    #[cfg(feature = "video")]
    #[tokio::test]
    async fn two_links_carry_vp8_video() {
        use crate::video::{I420Frame, VideoReceiver, Vp8Encoder};
        let (offer_events, mut offer_rx) = mpsc::unbounded_channel();
        let (answer_events, mut answer_rx) = mpsc::unbounded_channel();
        let config = LinkConfig::default();
        let offerer = PeerLink::new(PeerKey::video("answerer"), &config, false, true, offer_events.clone(), offer_events).await.unwrap();
        let answerer = PeerLink::new(PeerKey::video("offerer"), &config, false, false, answer_events.clone(), answer_events).await.unwrap();
        let offer = offerer.create_offer().await.unwrap();
        assert!(offer.contains("VP8/90000"));
        let answer = answerer.accept_offer(&offer).await.unwrap();
        offerer.apply_answer(&answer).await.unwrap();

        let mut encoder = Vp8Encoder::new(320, 240, 600, 30).unwrap();
        let mut receiver = VideoReceiver::new().unwrap();
        let (mut connected, mut index, mut pictures) = (false, 0u32, Vec::new());
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        let mut ticker = tokio::time::interval(Duration::from_millis(33));
        while tokio::time::Instant::now() < deadline && pictures.len() < 20 {
            tokio::select! {
                Some(event) = offer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => answerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::State { state: LinkState::Connected, .. } => connected = true,
                    _ => {}
                },
                Some(event) = answer_rx.recv() => match event {
                    LinkEvent::Candidate { candidate, .. } => offerer.add_candidate(&candidate).await.unwrap(),
                    LinkEvent::Video { packet, .. } => pictures.extend(receiver.push(*packet)),
                    _ => {}
                },
                _ = ticker.tick() => if connected {
                    let frame = I420Frame::test_pattern(320, 240, index);
                    for encoded in encoder.encode(&frame, index % 30 == 0).unwrap() {
                        offerer.send_video(&encoded.data, Duration::from_millis(33)).await.unwrap();
                    }
                    index += 1;
                },
            }
        }
        assert!(connected);
        assert!(pictures.len() >= 20, "pictures decoded: {}", pictures.len());
        assert_eq!((pictures[0].width(), pictures[0].height()), (320, 240));
        offerer.close().await;
        answerer.close().await;
    }
}
