//! One call, running (ARCHITECTURE.md, "Calls"): joins the conversation and the call, connects the signaling
//! (internal or the HPB), and drives the [`Controller`]'s actions with the media engine, in one task.
//!
//! The platform's side is three calls and a channel: [`Call::push_microphone`] with each 10 ms microphone frame,
//! [`Call::pull_speaker`] for each 10 ms speaker frame, the controls ([`Call::set_muted`], [`Call::raise_hand`],
//! [`Call::send_reaction`], [`Call::set_typing`], [`Call::leave`]), and the [`CallEvent`]s.
//!
//! **Telling the others** (Talk's web client's rules): the microphone, the camera and the name go both as signaling
//! (`mute`, `unmute`, `nickChanged`) and on the `status` data channel, speaking only on the channel, a raised hand
//! only as signaling. In a mesh, a participant is told the current state once the connection to them is up; with
//! the media server, whose subscribers cannot be seen, it is told again and again after they join (at 0, 1, 2, 4,
//! 8 and 16 seconds), as signaling to them and on the publisher's channel to everyone.
//!
//! **A dropped HPB connection** is taken up again while media keeps flowing: the session resumed if the HPB still
//! has it, or else a new session joins the room and the call again and the connections are made anew. Messages
//! sent meanwhile wait, and go once the session is resumed.
//!
//! **A lost connection** (the network changed) is restarted where the controller says, an ICE restart on the same
//! connection, and made anew only when that does not bring it back (`controller`'s module docs).
//!
//! Media does not go through the call's task: the microphone and camera are encoded and written to the links
//! directly, what arrives is decoded by a media task of its own (`run_media`), and the speakers read the decoded
//! streams, so signaling work never delays a frame (PRINCIPLES.md, 4).
//!
//! **Video codecs** (ARCHITECTURE.md, "Video efficiency"): the call chooses its codecs once, from what the platform
//! encodes and decodes ([`CodecPlan`]), and makes each link with the list for its kind: those it sends best first
//! on a mesh link, VP8 alone (or the debug override's) on the media server's publisher, and everything it decodes
//! on a link that only receives. Each source (camera, screen) has one encoder per codec in use
//! ([`crate::video::sender`]).

use crate::audio::{processor_for, CapturePipeline, PlaybackStream, Processing, FRAME};
use crate::codecs::{CodecPlan, VideoCodec};
use crate::controller::{Action, Controller, Mode, ParticipantState, PeerKey};
use crate::engine::{LinkConfig, LinkEvent, LinkState, PeerLink};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use talk_api::hpb::{self, HpbEvent, HpbReceiver, HpbSender, HpbSession};
use talk_api::{IntentTicket, ProtocolWrite};
use talk_api::signaling::{flags, IceServer, InternalSignal, PeerMessage, Signal, SignalingSession, SignalingSettings, StatusMessage, ROOM_VIDEO};
use talk_api::Client;
use tokio::sync::{mpsc, oneshot, Mutex, RwLock};

#[derive(Debug, thiserror::Error)]
pub enum CallError {
    #[error(transparent)]
    Api(#[from] talk_api::Error),
    #[error(transparent)]
    Audio(#[from] crate::audio::AudioError),
    #[error("the call has ended")]
    Ended,
    #[error("video: {0}")]
    Video(String),
}

/// How to join.
#[derive(Clone, Debug)]
pub struct CallOptions {
    /// Send the microphone.
    pub audio: bool,
    /// Send the camera (feature `video`; frames through [`Call::push_camera`]).
    pub video: bool,
    /// The name others see in the call.
    pub nick: String,
    /// Start the call without ringing the others.
    pub silent: bool,
    pub processing: Processing,
    /// Only relayed connections, through TURN.
    pub relay_only: bool,
    /// STUN and TURN servers to use instead of the server's (a lab reached through a tunnel).
    pub ice_servers: Option<Vec<IceServer>>,
    /// The HPB's WebSocket address to use instead of the one Talk gives (a lab reached through a tunnel).
    pub signaling_url: Option<String>,
    /// The person agreed to being recorded: sent with joining the call, where the conversation asks for it
    /// (`Conversation::needs_recording_consent`).
    pub recording_consent: bool,
    /// The platform's video decoders, where it has some that work (else libvpx's VP8 and VP9 alone).
    #[cfg(feature = "video")]
    pub video_decoder: Option<crate::video::DecoderFactory>,
    /// The platform's video encoders, where it has some that work (else libvpx's VP8 alone).
    #[cfg(feature = "video")]
    pub video_encoders: Option<crate::video::EncoderFactory>,
    /// The video codecs to offer instead of the ones chosen, in this order (the debug override
    /// `VOX_NUBIS_CODECS`, [`crate::codecs::codecs_from_env`]); VP8 is kept last.
    pub codecs: Option<Vec<VideoCodec>>,
}

impl Default for CallOptions {
    fn default() -> Self {
        Self {
            audio: true,
            video: false,
            nick: String::new(),
            silent: false,
            processing: Processing::default(),
            relay_only: false,
            ice_servers: None,
            signaling_url: None,
            recording_consent: false,
            #[cfg(feature = "video")]
            video_decoder: None,
            #[cfg(feature = "video")]
            video_encoders: None,
            codecs: None,
        }
    }
}

/// What the media server should send on a receiving connection (`Call::receive`), where it can choose: through
/// the HPB's media server, a simulcast layer of a publisher that sends several, or no video at all.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Receive {
    /// A simulcast layer and its temporal layer, 0 the lowest of each.
    Layer { substream: u8, temporal: u8 },
    /// No video; the audio goes on.
    Paused,
}

/// What the app hears about the call.
#[derive(Clone, Debug)]
pub enum CallEvent {
    /// In the call, with this session id, over this kind of signaling.
    Joined { session_id: String, mode: Mode },
    /// Who else is in the call, and what is known of them.
    Participants(Vec<Participant>),
    Connected(PeerKey),
    Disconnected(PeerKey),
    /// A connection was closed on purpose: a participant stopped sharing their screen, or left.
    Closed(PeerKey),
    /// The local speaking state changed (the talking indicator).
    Speaking(bool),
    /// The microphone, muted, hears speech, or stopped hearing it: read as speaking is, and sent to nobody (for "You
    /// are muted", `vox_core::call_basics::MutedNotice`).
    SpeakingWhileMuted(bool),
    /// A participant started or stopped speaking: as they tell on the status channel, or, for one who does not,
    /// from the level of what arrives from them.
    RemoteSpeaking { session_id: String, speaking: bool },
    Reaction { from: String, emoji: String },
    Typing { from: String, typing: bool },
    /// A moderator muted this client: the microphone is off now.
    ForceMuted,
    /// A picture from a participant's camera or screen (feature `video`).
    #[cfg(feature = "video")]
    VideoFrame { key: PeerKey, frame: crate::video::Picture },
    /// The codecs this call offers, chosen when it starts.
    VideoCodecs(CodecPlan),
    /// A video stream's codec, and what encodes it (`sending`) or decodes it (`libvpx`, or the platform's element,
    /// in `hardware` or not): when it starts, and when either changes (a fallback).
    #[cfg(feature = "video")]
    VideoStream { key: PeerKey, sending: bool, codec: VideoCodec, coder: String, hardware: bool },
    /// Talk asks to move to another conversation's call (the HPB's `switchto`): breakout rooms started or
    /// stopped. The call goes on until the app leaves it; the app follows by leaving and joining `token`'s call.
    SwitchTo { token: String },
    /// The HPB connection dropped: media goes on while it is taken up again.
    Reconnecting,
    /// The HPB connection is back: the session resumed, or a new one that makes the connections anew.
    Reconnected { resumed: bool },
    /// The call's recording, one of `talk_api::signaling::recording` (0: none): on joining, and as it changes.
    Recording { status: u8 },
    /// A line of live transcription for this client (turned on with [`Call::set_live_transcription`]): what the
    /// participant with `speaker`'s session said; `is_final` is false while the text may change.
    Transcript { speaker: String, text: String, is_final: bool },
    /// Live transcription was turned on or off for this client.
    LiveTranscription(bool),
    /// The call is over: left, ended for everyone, or the session lost.
    Ended { reason: String },
    /// Something went wrong that the call survives.
    Warning(String),
}

/// Someone in the call.
#[derive(Clone, Debug, PartialEq)]
pub struct Participant {
    pub session_id: String,
    pub user_id: String,
    pub in_call: u8,
    pub state: ParticipantState,
}

impl Participant {
    /// Their microphone: as they last told, or else whether they joined the call with one.
    pub fn microphone_on(&self) -> bool {
        self.state.audio_on.unwrap_or(self.in_call & flags::WITH_AUDIO != 0)
    }

    /// Their camera, alike.
    pub fn camera_on(&self) -> bool {
        self.state.video_on.unwrap_or(self.in_call & flags::WITH_VIDEO != 0)
    }
}

enum Command {
    /// `answer` hears Talk's answer to the leave (`DELETE call`), before the call lets its sessions go.
    Leave { ticket: IntentTicket, end_for_everyone: bool, answer: Option<oneshot::Sender<talk_api::Result<()>>> },
    Receive(PeerKey, Receive),
    ScreenShare(bool),
    Broadcast(Box<dyn Fn(&str) -> PeerMessage + Send>),
    ToConversation(Box<dyn Fn(&str) -> PeerMessage + Send>),
    /// On the status channels: every connection's in a mesh, the publisher's with the media server.
    Status(StatusMessage),
    LiveTranscription(bool),
    /// On hold or off it ([`Call::set_held`]): what each receiving connection brings is asked again.
    Hold(bool),
}

enum Incoming {
    Internal(Vec<InternalSignal>),
    Hpb(HpbEvent),
    /// The signaling is gone; `generation` says which HPB connection it was, so a late word from an old one is
    /// ignored.
    Lost { generation: u64, reason: String },
    /// The HPB connection is back: the same session (`fresh` none), or a new one.
    Reconnected { generation: u64, sender: HpbSender, fresh: Option<Fresh> },
    /// Taking the connection up again cannot work (the conversation is gone).
    ReconnectFailed(String),
}

/// A new HPB session after a refused resume, in the room and the call again.
struct Fresh {
    session: HpbSession,
    nextcloud_session: String,
    recording: Option<u8>,
}

#[derive(Clone)]
enum Transport {
    Internal { client: Client, token: String, session_id: String },
    Hpb(HpbSender),
}

impl Transport {
    async fn send(&self, message: &PeerMessage) -> talk_api::Result<()> {
        match self {
            Transport::Internal { client, token, session_id } => client.send_signaling(&CALL_SESSION, token, session_id, std::slice::from_ref(message)).await,
            Transport::Hpb(sender) => sender.send(message).await,
        }
    }
}

type Links = Arc<RwLock<HashMap<PeerKey, Arc<PeerLink>>>>;
type Playback = Arc<Mutex<HashMap<PeerKey, PlaybackStream>>>;

/// A running call. Call [`Call::leave`] to leave; dropping it ends the call's task, which leaves too.
pub struct Call {
    commands: mpsc::UnboundedSender<Command>,
    links: Links,
    playback: Playback,
    capture: Arc<Mutex<CapturePipeline>>,
    events: mpsc::UnboundedSender<CallEvent>,
    muted: Arc<std::sync::atomic::AtomicBool>,
    stats: Arc<Mutex<CallStats>>,
    camera_off: Arc<std::sync::atomic::AtomicBool>,
    /// On hold ([`Call::set_held`]): nothing goes out of the microphone or the camera, and nothing that arrives is
    /// decoded.
    held: Arc<AtomicBool>,
    #[cfg(feature = "video")]
    camera: Mutex<crate::video::sender::VideoSource>,
    #[cfg(feature = "video")]
    screen: Mutex<crate::video::sender::VideoSource>,
    /// The codec and encoder last told for each link's video, so a stream is told once and again on a change.
    #[cfg(feature = "video")]
    told_sending: Mutex<HashMap<PeerKey, (u64, VideoCodec, String)>>,
    /// Each participant's speaking state from their level and how many quiet frames since they last spoke, for
    /// those who do not tell it.
    remote_speaking: Mutex<HashMap<String, (bool, u32)>>,
    /// The participants who tell their speaking on the status channel: their level is not read.
    tells_speaking: Arc<std::sync::Mutex<HashSet<String>>>,
    /// This client's speaking, from the microphone's level.
    speaking: Arc<AtomicBool>,
    /// This client's raised hand: when it was raised (ms since the epoch), none while lowered. Told to everyone when
    /// it changes, and with the current state to each participant who joins while it is up.
    hand: Arc<std::sync::Mutex<Option<i64>>>,
    /// Whether the call's signaling is the HPB, which takes this client's session out of the call itself once its
    /// connection ends (`bye`, or the session's expiry), whether or not Talk hears the leave.
    over_hpb: bool,
    /// True once the call's task has ended: after a leave, once the call, the HPB's session and the conversation's
    /// session were left ([`Call::ended`]).
    ended: tokio::sync::watch::Receiver<bool>,
    /// The conversation's session the call is in ([`Call::nextcloud_session`]), new when the HPB gave a new session.
    nextcloud_session: Arc<std::sync::Mutex<String>>,
}

/// The most the camera and the screen are sent at, kbit/s: the screen more, for its text.
#[cfg(feature = "video")]
const CAMERA_KBPS: u32 = 800;
#[cfg(feature = "video")]
const SCREEN_KBPS: u32 = 1500;

/// A frame louder than this counts as speech for the remote speaking rings of those who do not tell it.
const SPEAKING_DBFS: f32 = -45.0;
/// Quiet frames (10 ms) before a participant counts as silent again.
const SPEAKING_HANGOVER: u32 = 40;

/// Counters, for tests and diagnostics.
#[derive(Clone, Debug, Default)]
pub struct CallStats {
    pub audio_packets_sent: u64,
    /// Video frames that went on at least one connection (camera and screen), and the RTP packets they took, on every
    /// connection together.
    pub video_frames_sent: u64,
    pub video_packets_sent: u64,
    pub audio_packets_received: HashMap<String, u64>,
    pub video_packets_received: HashMap<String, u64>,
    /// Status channel messages received, by `type`.
    pub status_received: HashMap<String, u64>,
    /// ICE restarts this client made on lost connections.
    pub ice_restarts: u64,
    /// Offers the other side made again on a connection (their ICE restarts), answered on it.
    pub ice_restarts_answered: u64,
    /// Lost connections made anew (the restarts did not bring them back, or cannot be made).
    pub connections_remade: u64,
}

/// With the media server, the state goes to a participant who joined at these times after they did (seconds), as
/// Talk's web client sends it: their subscriber connection, and their reading of it, cannot be seen.
const STATE_REPEATS: [u64; 6] = [0, 1, 2, 4, 8, 16];

/// Taking a dropped HPB connection up again: the first try after about a second, then doubling up to 16 seconds
/// between tries, each a little random so clients do not all come back at once (as Talk's web client does).
const RECONNECT_FIRST: Duration = Duration::from_secs(1);
const RECONNECT_MOST: Duration = Duration::from_secs(16);

/// Messages kept while the HPB connection is down, to send once the session is resumed.
const OUTBOX: usize = 200;

/// The ticket of the call's own session's writes (`talk_api::ticket`): joining the conversation for it, its
/// signaling, joining again after its connection came back, and letting it go. Joining and leaving the call
/// itself carry the ticket the app gives ([`Call::start`], [`Call::leave`]).
const CALL_SESSION: IntentTicket = IntentTicket::protocol(ProtocolWrite::CallSession);

/// What a receiving connection should bring now ([`Call::receive`], [`Call::set_held`]): nothing while held (paused);
/// off hold what the app asked (`asked`), or, where it asked nothing and the hold paused it (`last`), every layer
/// again. None: nothing to ask.
fn receive_wanted(held: bool, asked: Option<Receive>, last: Option<Receive>) -> Option<Receive> {
    if held {
        return Some(Receive::Paused);
    }
    asked.or((last == Some(Receive::Paused)).then_some(Receive::Layer { substream: 2, temporal: 2 }))
}

fn now_ms(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

impl Call {
    /// Joins the conversation and its call. Events arrive on the returned channel until [`CallEvent::Ended`].
    /// `joined_by`: why the call is joined (the person's Join, Answer or Join Here).
    pub async fn start(client: Client, token: &str, options: CallOptions, joined_by: &IntentTicket) -> Result<(Call, mpsc::UnboundedReceiver<CallEvent>), CallError> {
        let joined = match client.join_conversation(&CALL_SESSION, token, false).await {
            Err(error) if error.status() == Some(409) => client.join_conversation(&CALL_SESSION, token, true).await?,
            other => other?,
        };
        // From here on a failure leaves the conversation again, so a call that could not start leaves no session.
        let leave_client = client.clone();
        let started = Self::start_joined(client, token, options, joined, joined_by).await;
        if started.is_err() {
            let _ = leave_client.leave_conversation(&CALL_SESSION, token).await;
        }
        started
    }

    async fn start_joined(
        client: Client,
        token: &str,
        options: CallOptions,
        joined: talk_api::signaling::JoinedConversation,
        joined_by: &IntentTicket,
    ) -> Result<(Call, mpsc::UnboundedReceiver<CallEvent>), CallError> {
        let mut settings = client.signaling_settings(token).await?;
        if let Some(url) = &options.signaling_url {
            settings.server = url.clone();
        }
        let (incoming_tx, incoming_rx) = mpsc::unbounded_channel();
        let mut hpb_session = None;
        let (transport, own_session, mode) = if settings.is_external() {
            let (session, sender, receiver) = hpb::connect(&client, &settings, token, &joined.session_id).await?;
            forward_hpb(receiver, incoming_tx.clone(), 0);
            let mode = if session.has("mcu") { Mode::MediaServer } else { Mode::Mesh };
            let own = session.session_id.clone();
            hpb_session = Some(session);
            (Transport::Hpb(sender), own, mode)
        } else {
            let poller = client.clone();
            let poll_token = token.to_string();
            let incoming = incoming_tx.clone();
            tokio::spawn(async move {
                loop {
                    match poller.poll_signaling(&poll_token).await {
                        Ok(signals) => {
                            if incoming.send(Incoming::Internal(signals)).is_err() {
                                break;
                            }
                        }
                        Err(error) if matches!(error.status(), Some(404) | Some(409)) => {
                            let _ = incoming.send(Incoming::Lost { generation: 0, reason: error.to_string() });
                            break;
                        }
                        Err(_) => tokio::time::sleep(Duration::from_secs(1)).await,
                    }
                }
            });
            let transport = Transport::Internal { client: client.clone(), token: token.to_string(), session_id: joined.session_id.clone() };
            (transport, joined.session_id.clone(), Mode::Mesh)
        };

        let video = options.video && cfg!(feature = "video");
        let call_flags = flags::IN_CALL | if options.audio { flags::WITH_AUDIO } else { 0 } | if video { flags::WITH_VIDEO } else { 0 };
        if let Err(error) = client.join_call(joined_by, token, call_flags, options.silent, options.recording_consent).await {
            if let Transport::Hpb(sender) = &transport {
                let _ = sender.bye().await;
            }
            return Err(error.into());
        }

        let (events_tx, events_rx) = mpsc::unbounded_channel();
        let (commands_tx, commands_rx) = mpsc::unbounded_channel();
        let links: Links = Arc::new(RwLock::new(HashMap::new()));
        let playback: Playback = Arc::new(Mutex::new(HashMap::new()));
        let capture = Arc::new(Mutex::new(CapturePipeline::new(processor_for(options.processing))?));
        let stats = Arc::new(Mutex::new(CallStats::default()));
        let muted = Arc::new(std::sync::atomic::AtomicBool::new(!options.audio));
        let camera_off = Arc::new(AtomicBool::new(!video));
        let held = Arc::new(AtomicBool::new(false));
        let speaking = Arc::new(AtomicBool::new(false));
        let tells_speaking = Arc::new(std::sync::Mutex::new(HashSet::new()));
        let hand = Arc::new(std::sync::Mutex::new(None));
        let shared_session = Arc::new(std::sync::Mutex::new(joined.session_id.clone()));
        let over_hpb = hpb_session.is_some();
        let _ = events_tx.send(CallEvent::Joined { session_id: own_session.clone(), mode });
        let _ = events_tx.send(CallEvent::Recording { status: joined.conversation.call_recording });

        let link_config = LinkConfig { ice_servers: options.ice_servers.clone().unwrap_or_else(|| settings.ice_servers()), relay_only: options.relay_only };
        #[cfg(feature = "video")]
        let plan = CodecPlan::choose(&crate::video::encodable(options.video_encoders.as_ref()), &crate::video::decodable(options.video_decoder.as_ref()), options.codecs.as_deref());
        #[cfg(not(feature = "video"))]
        let plan = CodecPlan::default();
        let _ = events_tx.send(CallEvent::VideoCodecs(plan.clone()));
        let driver = Driver {
            plan,
            client,
            token: token.to_string(),
            transport,
            controller: Controller::new(mode, &own_session, options.audio || video),
            link_config,
            publishing: options.audio,
            publishing_video: video,
            nick: options.nick.clone(),
            link_tx: None,
            media_tx: None,
            links: links.clone(),
            playback: playback.clone(),
            events: events_tx.clone(),
            stats: stats.clone(),
            muted: muted.clone(),
            camera_off: camera_off.clone(),
            held: held.clone(),
            holding: false,
            speaking: speaking.clone(),
            tells_speaking: tells_speaking.clone(),
            hand: hand.clone(),
            started: Instant::now(),
            told: HashMap::new(),
            state_told: HashSet::new(),
            repeats: HashMap::new(),
            broadcast_repeats: None,
            user_id: settings.user_id.clone(),
            settings,
            hpb_session,
            nextcloud_session: joined.session_id.clone(),
            shared_session: shared_session.clone(),
            call_flags,
            silent: options.silent,
            recording_consent: options.recording_consent,
            incoming_tx,
            generation: 0,
            reconnecting: false,
            outbox: Vec::new(),
            receiving: HashMap::new(),
            asked: HashMap::new(),
            #[cfg(feature = "video")]
            video_decoder: options.video_decoder.clone(),
        };
        let (ended_tx, ended) = tokio::sync::watch::channel(false);
        tokio::spawn(async move {
            driver.run(commands_rx, incoming_rx).await;
            let _ = ended_tx.send(true);
        });
        Ok((
            Call {
                commands: commands_tx,
                links,
                playback,
                capture,
                events: events_tx,
                muted,
                stats,
                camera_off,
                held,
                remote_speaking: Mutex::new(HashMap::new()),
                tells_speaking,
                speaking,
                hand,
                over_hpb,
                ended,
                nextcloud_session: shared_session,
                #[cfg(feature = "video")]
                camera: Mutex::new(crate::video::sender::VideoSource::new(CAMERA_KBPS, options.video_encoders.clone())),
                #[cfg(feature = "video")]
                screen: Mutex::new(crate::video::sender::VideoSource::new(SCREEN_KBPS, options.video_encoders.clone())),
                #[cfg(feature = "video")]
                told_sending: Mutex::new(HashMap::new()),
            },
            events_rx,
        ))
    }

    /// One 10 ms microphone frame (480 samples at 48 kHz, mono). Every second one is sent.
    pub async fn push_microphone(&self, frame: &[f32]) -> Result<(), CallError> {
        if self.held.load(Ordering::Relaxed) {
            return Ok(());
        }
        let encoded = {
            let mut capture = self.capture.lock().await;
            capture.set_muted(self.muted.load(std::sync::atomic::Ordering::Relaxed));
            capture.push(frame)?
        };
        let Some(encoded) = encoded else { return Ok(()) };
        if let Some(speaking) = encoded.speaking {
            self.speaking.store(speaking, Ordering::Relaxed);
            let _ = self.events.send(CallEvent::Speaking(speaking));
            let message = if speaking { StatusMessage::Speaking } else { StatusMessage::StoppedSpeaking };
            let _ = self.commands.send(Command::Status(message));
        }
        if let Some(heard) = encoded.muted_speech {
            let _ = self.events.send(CallEvent::SpeakingWhileMuted(heard));
        }
        let links: Vec<Arc<PeerLink>> = self.links.read().await.values().filter(|link| link.sends_audio()).cloned().collect();
        for link in &links {
            let _ = link.send_audio(&encoded.packet).await;
        }
        if !links.is_empty() {
            self.stats.lock().await.audio_packets_sent += 1;
        }
        Ok(())
    }

    /// The next 10 ms for the speakers: every remote participant's audio, mixed. Silence when nothing is ready.
    pub async fn pull_speaker(&self) -> Vec<f32> {
        let mut mixed = vec![0.0f32; FRAME];
        if self.held.load(Ordering::Relaxed) {
            return mixed;
        }
        let mut levels: Vec<(String, f32)> = Vec::new();
        {
            let mut playback = self.playback.lock().await;
            for (key, stream) in playback.iter_mut() {
                let level = match stream.pop() {
                    Some(frame) => {
                        let level = crate::audio::level_dbfs(&frame);
                        for (sum, sample) in mixed.iter_mut().zip(frame) {
                            *sum += sample;
                        }
                        level
                    }
                    None => -96.0,
                };
                levels.push((key.session.clone(), level));
            }
        }
        {
            let tells: HashSet<String> = self.tells_speaking.lock().map(|tells| tells.clone()).unwrap_or_default();
            let mut speaking = self.remote_speaking.lock().await;
            for (session, level) in levels {
                if tells.contains(&session) {
                    continue;
                }
                let state = speaking.entry(session.clone()).or_insert((false, 0));
                if level > SPEAKING_DBFS {
                    state.1 = 0;
                    if !state.0 {
                        state.0 = true;
                        let _ = self.events.send(CallEvent::RemoteSpeaking { session_id: session, speaking: true });
                    }
                } else if state.0 {
                    state.1 += 1;
                    if state.1 >= SPEAKING_HANGOVER {
                        *state = (false, 0);
                        let _ = self.events.send(CallEvent::RemoteSpeaking { session_id: session, speaking: false });
                    }
                }
            }
        }
        for sample in &mut mixed {
            *sample = sample.clamp(-1.0, 1.0);
        }
        self.capture.lock().await.far_end(&mixed);
        mixed
    }

    /// What cleans the microphone, in order, for the log (`webrtc-apm then rnnoise`, `none`).
    pub async fn audio_chain(&self) -> String {
        self.capture.lock().await.processor_description()
    }

    /// Another processing for the microphone from the next frame (the microphone changed, say).
    pub async fn set_processing(&self, processing: Processing) {
        self.capture.lock().await.set_processor(processor_for(processing));
    }

    /// Whether this call takes the echo out of the microphone itself.
    pub async fn cancels_echo(&self) -> bool {
        self.capture.lock().await.cancels_echo()
    }

    /// The echo canceller's own view of the echo, for the log.
    pub async fn echo_report(&self) -> Option<crate::audio::EchoReport> {
        self.capture.lock().await.echo_report()
    }

    /// Writes the far end, the microphone and what is sent to WAV files in `folder` for the rest of the call
    /// ([`CapturePipeline::record_to`]).
    pub async fn record_audio(&self, folder: &std::path::Path) -> std::io::Result<()> {
        self.capture.lock().await.record_to(folder)
    }

    /// Mutes or unmutes the microphone, and tells the others.
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, std::sync::atomic::Ordering::Relaxed);
        // On hold the others see it muted; the choice is told as it is resumed.
        if self.held.load(Ordering::Relaxed) {
            return;
        }
        let _ = self.commands.send(Command::Status(StatusMessage::media(true, !muted)));
        let _ = self.commands.send(Command::Broadcast(Box::new(move |to| PeerMessage::media_state(to, "audio", !muted))));
    }

    /// Turns the camera off (frames pushed are dropped) or on, and tells the others.
    pub fn set_camera(&self, on: bool) {
        self.camera_off.store(!on, std::sync::atomic::Ordering::Relaxed);
        if self.held.load(Ordering::Relaxed) {
            return;
        }
        let _ = self.commands.send(Command::Status(StatusMessage::media(false, on)));
        let _ = self.commands.send(Command::Broadcast(Box::new(move |to| PeerMessage::media_state(to, "video", on))));
    }

    /// Puts the call on hold, or takes it off (call waiting's Hold & Answer and Resume; ARCHITECTURE.md, "Calls").
    /// Held, the others see this client muted with its camera off, nothing of the microphone, the camera or the
    /// screen goes out, the speakers get silence, nothing that arrives is decoded, and the media server is asked to
    /// send no video (paused, where the HPB has `update-sdp`). Taken off hold, the others see the microphone and the
    /// camera as the person last set them ([`Call::set_muted`], [`Call::set_camera`]), and each receiving connection
    /// brings what the app last asked ([`Call::receive`]).
    pub fn set_held(&self, held: bool) {
        if self.held.swap(held, Ordering::Relaxed) == held {
            return;
        }
        let audio = !held && !self.muted.load(Ordering::Relaxed);
        let video = !held && !self.camera_off.load(Ordering::Relaxed);
        let _ = self.commands.send(Command::Status(StatusMessage::media(true, audio)));
        let _ = self.commands.send(Command::Broadcast(Box::new(move |to| PeerMessage::media_state(to, "audio", audio))));
        let _ = self.commands.send(Command::Status(StatusMessage::media(false, video)));
        let _ = self.commands.send(Command::Broadcast(Box::new(move |to| PeerMessage::media_state(to, "video", video))));
        let _ = self.commands.send(Command::Hold(held));
    }

    /// Whether the call is on hold ([`Call::set_held`]).
    pub fn is_held(&self) -> bool {
        self.held.load(Ordering::Relaxed)
    }

    /// Turns live transcription on or off for this client (where `config => call => live-transcription` says the
    /// server has it); [`CallEvent::LiveTranscription`] says when it took, and [`CallEvent::Transcript`]s follow.
    pub fn set_live_transcription(&self, on: bool) {
        let _ = self.commands.send(Command::LiveTranscription(on));
    }

    /// One camera frame (I420), at the camera's own pace (about 30 a second). The encoder follows its size; a
    /// keyframe goes at least every two seconds.
    #[cfg(feature = "video")]
    pub async fn push_camera(&self, frame: &crate::video::I420Frame) -> Result<(), CallError> {
        if self.camera_off.load(std::sync::atomic::Ordering::Relaxed) || self.held.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.push_video(frame, talk_api::signaling::ROOM_VIDEO, &self.camera).await
    }

    /// What the media server should send on the connection receiving `key` (a participant's camera, or their screen),
    /// for the size it is shown at: through the HPB's media server only, a layer where the HPB has `simulcast` (the
    /// publisher may still send one), a pause where it has `update-sdp`. Asked again whenever that connection is
    /// made anew; nothing in a mesh.
    pub fn receive(&self, key: PeerKey, receive: Receive) {
        let _ = self.commands.send(Command::Receive(key, receive));
    }

    /// Starts or stops sharing the screen. The frames come through [`Call::push_screen`].
    pub fn set_screen_share(&self, on: bool) {
        let _ = self.commands.send(Command::ScreenShare(on));
    }

    /// One frame of the shared screen (I420); a separate stream from the camera, at a higher bit rate for text.
    #[cfg(feature = "video")]
    pub async fn push_screen(&self, frame: &crate::video::I420Frame) -> Result<(), CallError> {
        if self.held.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.push_video(frame, talk_api::signaling::ROOM_SCREEN, &self.screen).await
    }

    /// Encodes a frame of one source in each codec its links send, and sends it on them. An encoder that fails
    /// moves its links to another codec, or gives way to software ([`crate::video::sender`]).
    #[cfg(feature = "video")]
    async fn push_video(&self, frame: &crate::video::I420Frame, room_type: &str, source: &Mutex<crate::video::sender::VideoSource>) -> Result<(), CallError> {
        use crate::video::sender::LinkWant;
        let links: Vec<(PeerKey, Arc<PeerLink>)> =
            self.links.read().await.iter().filter(|(key, link)| key.wire_room_type() == room_type && link.sends_video()).map(|(key, link)| (key.clone(), link.clone())).collect();
        let mut wants = Vec::new();
        for (_, link) in &links {
            if let Some(sending) = link.video_sending().await {
                wants.push(LinkWant { link: link.id(), codec: sending.codec, feedback: link.take_video_feedback(), can_switch: sending.can_switch });
            }
        }
        if wants.is_empty() {
            return Ok(());
        }
        let mut source = source.lock().await;
        let encoded = source.push(frame, &wants, Instant::now());
        for (codec, error) in &encoded.errors {
            let _ = self.events.send(CallEvent::Warning(format!("video: the {codec} encoder failed: {error}")));
        }
        for codec in &encoded.failed {
            for (key, link) in &links {
                if wants.iter().any(|want| want.link == link.id() && want.codec == *codec) {
                    let now = link.give_up_video_codec(*codec).await;
                    let now = now.map_or("nothing".to_string(), |now| now.to_string());
                    let _ = self.events.send(CallEvent::Warning(format!("video: the {codec} encoder failed; {} ({}) gets {now}", key.session, key.room_type)));
                }
            }
        }
        let (mut frames_sent, mut packets_sent) = (0u64, 0u64);
        for (codec, frames) in &encoded.frames {
            for frame in frames {
                let mut went = false;
                for (_, link) in &links {
                    if wants.iter().any(|want| want.link == link.id() && want.codec == *codec) {
                        let packets = link.send_video(*codec, &frame.data).await.unwrap_or(0);
                        packets_sent += packets as u64;
                        went |= packets > 0;
                    }
                }
                frames_sent += u64::from(went);
            }
        }
        if frames_sent > 0 {
            let mut stats = self.stats.lock().await;
            stats.video_frames_sent += frames_sent;
            stats.video_packets_sent += packets_sent;
        }
        let mut told = self.told_sending.lock().await;
        told.retain(|key, _| links.iter().any(|(current, _)| current == key));
        for (key, link) in &links {
            let Some(want) = wants.iter().find(|want| want.link == link.id()) else { continue };
            let Some((coder, hardware)) = source.encoder(want.codec) else { continue };
            let now = (link.id(), want.codec, coder.to_string());
            if told.get(key) != Some(&now) {
                let _ = self.events.send(CallEvent::VideoStream { key: key.clone(), sending: true, codec: want.codec, coder: coder.to_string(), hardware });
                told.insert(key.clone(), now);
            }
        }
        Ok(())
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Raises or lowers this client's hand: everyone in the call is told now, and anyone who joins while it is up is
    /// told with the current state (module docs), so a hand raised while joining reaches those already in the call
    /// too.
    pub fn raise_hand(&self, raised: bool) {
        let timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as i64).unwrap_or(0);
        if let Ok(mut hand) = self.hand.lock() {
            *hand = raised.then_some(timestamp);
        }
        let _ = self.commands.send(Command::Broadcast(Box::new(move |to| PeerMessage::raise_hand(to, raised, timestamp))));
    }

    /// Whether the call's signaling is the HPB, which takes this client's session out of the call once its
    /// connection ends, so a leave Talk did not hear is not left standing there.
    pub fn over_hpb(&self) -> bool {
        self.over_hpb
    }

    /// The conversation's session (Talk's) the call is in: the one Talk lists among the call's participants
    /// (`talk_api::signaling::CallPeer::session_id`) until it hears this client left.
    pub fn nextcloud_session(&self) -> String {
        self.nextcloud_session.lock().map(|session| session.clone()).unwrap_or_default()
    }

    /// A reaction in the call (one of `config => call => supported-reactions`).
    pub fn send_reaction(&self, emoji: &str) {
        let emoji = emoji.to_string();
        let _ = self.commands.send(Command::Broadcast(Box::new(move |to| PeerMessage::reaction(to, &emoji))));
    }

    /// Typing in the chat, to everyone in the conversation (only when the person's typing privacy is public).
    pub fn set_typing(&self, typing: bool) {
        let _ = self.commands.send(Command::ToConversation(Box::new(move |to| PeerMessage::typing(to, typing))));
    }

    /// Leaves the call (and its conversation session); as a moderator, `end_for_everyone` ends it for all.
    /// `ticket`: why (the person hung up, or the app quits).
    pub fn leave(&self, ticket: &IntentTicket, end_for_everyone: bool) {
        let _ = self.commands.send(Command::Leave { ticket: *ticket, end_for_everyone, answer: None });
    }

    /// Leaves the call as [`Call::leave`] does, and answers with Talk's answer to the leave, for the app to confirm
    /// it. The call's leave is the only one to send: Talk posts "left the call" for each leave that finds the session
    /// still in the call, so a second sent beside it posts it twice. Closed unanswered when the call had ended
    /// already, or ends before it asked.
    pub fn leave_answered(&self, ticket: &IntentTicket) -> oneshot::Receiver<talk_api::Result<()>> {
        let (answer, answered) = oneshot::channel();
        let _ = self.commands.send(Command::Leave { ticket: *ticket, end_for_everyone: false, answer: Some(answer) });
        answered
    }

    /// Resolves once the call's task has ended: after [`Call::leave`], once the server was told and the HPB's session
    /// and the conversation's session were let go, each as far as it got. For a quit to wait on (with a deadline), as
    /// the process ending would cut the leave short.
    pub async fn ended(&self) {
        let mut ended = self.ended.clone();
        let _ = ended.wait_for(|ended| *ended).await;
    }

    pub async fn stats(&self) -> CallStats {
        self.stats.lock().await.clone()
    }

    pub async fn connected_peers(&self) -> Vec<PeerKey> {
        let mut keys: Vec<PeerKey> = self.links.read().await.keys().cloned().collect();
        keys.sort();
        keys
    }
}

struct Driver {
    #[cfg(feature = "video")]
    video_decoder: Option<crate::video::DecoderFactory>,
    plan: CodecPlan,
    client: Client,
    token: String,
    transport: Transport,
    controller: Controller,
    link_config: LinkConfig,
    publishing: bool,
    publishing_video: bool,
    nick: String,
    /// The links' event channels: negotiation for this task, media for the media task.
    link_tx: Option<mpsc::UnboundedSender<LinkEvent>>,
    media_tx: Option<mpsc::UnboundedSender<LinkEvent>>,
    links: Links,
    playback: Playback,
    events: mpsc::UnboundedSender<CallEvent>,
    stats: Arc<Mutex<CallStats>>,
    muted: Arc<AtomicBool>,
    camera_off: Arc<AtomicBool>,
    /// The call is on hold ([`Call::set_held`]): told as muted with the camera off.
    held: Arc<AtomicBool>,
    /// The hold as the task last took it, for asking each receiving connection again.
    holding: bool,
    speaking: Arc<AtomicBool>,
    tells_speaking: Arc<std::sync::Mutex<HashSet<String>>>,
    /// This client's raised hand (`Call::raise_hand`), told to newcomers.
    hand: Arc<std::sync::Mutex<Option<i64>>>,
    started: Instant,
    /// Participants already told this client's name, so a join is told once.
    told: HashMap<String, ()>,
    /// Mesh: participants told the current state once their connection came up.
    state_told: HashSet<String>,
    /// Media server: when each newcomer is told the state next, and which repeat that is.
    repeats: HashMap<String, (Instant, usize)>,
    /// Media server: the same on the publisher's status channel, to everyone, started again by each newcomer.
    broadcast_repeats: Option<(Instant, usize)>,
    user_id: Option<String>,
    settings: SignalingSettings,
    /// The HPB session, to resume it; none with the internal signaling.
    hpb_session: Option<HpbSession>,
    nextcloud_session: String,
    /// The same, for [`Call::nextcloud_session`].
    shared_session: Arc<std::sync::Mutex<String>>,
    call_flags: u8,
    silent: bool,
    recording_consent: bool,
    incoming_tx: mpsc::UnboundedSender<Incoming>,
    /// Which HPB connection is current: each one taken up again counts one more.
    generation: u64,
    reconnecting: bool,
    /// Messages waiting for the HPB connection to come back.
    outbox: Vec<PeerMessage>,
    /// Media server: what each receiving connection should bring (`Call::receive`), and, once a connection is up,
    /// its sid and what was asked of it last.
    receiving: HashMap<PeerKey, Receive>,
    asked: HashMap<PeerKey, (String, Option<Receive>)>,
}

/// Reads an HPB connection's events into the call's task until it ends.
fn forward_hpb(mut receiver: HpbReceiver, incoming: mpsc::UnboundedSender<Incoming>, generation: u64) {
    tokio::spawn(async move {
        loop {
            match receiver.next().await {
                Ok(HpbEvent::Closed { reason }) => {
                    let _ = incoming.send(Incoming::Lost { generation, reason });
                    break;
                }
                Ok(event) => {
                    if incoming.send(Incoming::Hpb(event)).is_err() {
                        break;
                    }
                }
                Err(error) => {
                    let _ = incoming.send(Incoming::Lost { generation, reason: error.to_string() });
                    break;
                }
            }
        }
    });
}

/// What a reconnecting task needs, apart from the call's task.
struct Reconnect {
    client: Client,
    settings: SignalingSettings,
    token: String,
    session: Option<HpbSession>,
    nextcloud_session: String,
    call_flags: u8,
    silent: bool,
    recording_consent: bool,
    incoming: mpsc::UnboundedSender<Incoming>,
    generation: u64,
}

/// A delay around `base`, between half and one and a half of it.
fn jittered(base: Duration) -> Duration {
    let mut byte = [0u8; 1];
    let _ = getrandom::fill(&mut byte);
    base / 2 + base.mul_f64(f64::from(byte[0]) / 255.0)
}

impl Reconnect {
    /// Tries until it works: resuming the session while the HPB keeps it, then a new session, which joins the room
    /// (the conversation again, for a new Talk session, if the old one is gone) and the call.
    async fn run(mut self) {
        let mut delay = RECONNECT_FIRST;
        loop {
            tokio::time::sleep(jittered(delay)).await;
            delay = (delay * 2).min(RECONNECT_MOST);
            if self.incoming.is_closed() {
                return;
            }
            if let Some(session) = self.session.clone() {
                match hpb::resume(&self.client, &self.settings, &session).await {
                    Ok(Some((sender, receiver))) => {
                        if self.incoming.is_closed() {
                            // The call ended meanwhile: the session goes too.
                            let _ = sender.bye().await;
                            return;
                        }
                        forward_hpb(receiver, self.incoming.clone(), self.generation);
                        let _ = self.incoming.send(Incoming::Reconnected { generation: self.generation, sender, fresh: None });
                        return;
                    }
                    // Gone: from now on, a new session.
                    Ok(None) => self.session = None,
                    Err(_) => continue,
                }
            }
            match self.fresh().await {
                Ok((sender, receiver, fresh)) => {
                    if self.incoming.is_closed() {
                        // The call ended while this joined it again: leave, rather than stay in it unseen.
                        let _ = self.client.leave_call(&CALL_SESSION, &self.token, false).await;
                        let _ = sender.bye().await;
                        let _ = self.client.leave_conversation(&CALL_SESSION, &self.token).await;
                        return;
                    }
                    forward_hpb(receiver, self.incoming.clone(), self.generation);
                    let _ = self.incoming.send(Incoming::Reconnected { generation: self.generation, sender, fresh: Some(fresh) });
                    return;
                }
                Err(error) if matches!(error.status(), Some(401) | Some(403) | Some(404)) => {
                    let _ = self.incoming.send(Incoming::ReconnectFailed(error.to_string()));
                    return;
                }
                Err(_) => {}
            }
        }
    }

    async fn fresh(&mut self) -> talk_api::Result<(HpbSender, HpbReceiver, Fresh)> {
        let (session, sender, mut receiver) = hpb::connect_fresh(&self.client, &self.settings).await?;
        if hpb::join_room(&sender, &mut receiver, &self.token, &self.nextcloud_session).await.is_err() {
            // The Talk session is gone too (the HPB told Talk it left): a new one.
            let joined = self.client.join_conversation(&CALL_SESSION, &self.token, true).await?;
            self.nextcloud_session = joined.session_id;
            hpb::join_room(&sender, &mut receiver, &self.token, &self.nextcloud_session).await?;
        }
        self.client.join_call(&CALL_SESSION, &self.token, self.call_flags, self.silent, self.recording_consent).await?;
        let recording = self.client.conversation(&self.token).await.ok().map(|conversation| conversation.call_recording);
        Ok((sender, receiver, Fresh { session, nextcloud_session: self.nextcloud_session.clone(), recording }))
    }
}

impl Driver {
    async fn run(mut self, mut commands: mpsc::UnboundedReceiver<Command>, mut incoming: mpsc::UnboundedReceiver<Incoming>) {
        let (link_tx, mut link_rx) = mpsc::unbounded_channel::<LinkEvent>();
        let (media_tx, media_rx) = mpsc::unbounded_channel::<LinkEvent>();
        self.link_tx = Some(link_tx.clone());
        self.media_tx = Some(media_tx.clone());
        #[cfg(feature = "video")]
        let decoder = self.video_decoder.clone();
        #[cfg(not(feature = "video"))]
        let decoder = None;
        let media = tokio::spawn(run_media(media_rx, self.links.clone(), self.playback.clone(), self.stats.clone(), self.events.clone(), decoder, self.held.clone()));
        let actions = self.controller.start(now_ms(self.started));
        self.execute(actions, &link_tx).await;
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        let reason = loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(Command::Leave { ticket, end_for_everyone, answer }) => {
                        let left = self.client.leave_call(&ticket, &self.token, end_for_everyone).await;
                        if let Some(answer) = answer {
                            let _ = answer.send(left);
                        }
                        break "left".to_string();
                    }
                    Some(Command::Receive(key, receive)) => {
                        self.receiving.insert(key.clone(), receive);
                        self.ask_receive(&key).await;
                    }
                    Some(Command::Hold(held)) => {
                        self.holding = held;
                        if held {
                            // What arrived before the hold is not played after it.
                            self.playback.lock().await.clear();
                        }
                        let keys: Vec<PeerKey> = self.asked.keys().cloned().collect();
                        for key in keys {
                            self.ask_receive(&key).await;
                        }
                    }
                    Some(Command::ScreenShare(on)) => {
                        let actions = if on { self.controller.start_screen_share(now_ms(self.started)) } else { self.controller.stop_screen_share() };
                        self.execute(actions, &link_tx).await;
                    }
                    Some(Command::Broadcast(make)) => {
                        for session in self.controller.others_in_call() {
                            self.send(&make(&session)).await;
                        }
                    }
                    Some(Command::ToConversation(make)) => {
                        for session in self.controller.others_in_conversation() {
                            self.send(&make(&session)).await;
                        }
                    }
                    Some(Command::Status(message)) => self.send_status(None, &message).await,
                    Some(Command::LiveTranscription(on)) => {
                        let (client, token, events) = (self.client.clone(), self.token.clone(), self.events.clone());
                        tokio::spawn(async move {
                            match client.set_live_transcription(&IntentTicket::person(), &token, on).await {
                                Ok(()) => { let _ = events.send(CallEvent::LiveTranscription(on)); }
                                Err(error) => { let _ = events.send(CallEvent::Warning(format!("live transcription: {error}"))); }
                            }
                        });
                    }
                    None => break "the app went away".to_string(),
                },
                signal = incoming.recv() => match signal {
                    Some(Incoming::Internal(signals)) => {
                        for signal in signals {
                            match signal {
                                InternalSignal::Message(message) => self.on_message(message, &link_tx).await,
                                InternalSignal::UsersInRoom(sessions) => {
                                    let actions = self.controller.set_sessions(sessions, now_ms(self.started));
                                    self.after_participants(actions, &link_tx).await;
                                }
                            }
                        }
                        // The internal signaling says nothing when a moderator ends the call for everyone; its poll's
                        // list of sessions shows it, within about two seconds (`Controller::ended_for_everyone`).
                        if self.controller.ended_for_everyone() {
                            break "ended for everyone".to_string();
                        }
                    }
                    Some(Incoming::Hpb(event)) => match event {
                        HpbEvent::Message { message, .. } => self.on_message(message, &link_tx).await,
                        HpbEvent::Participants { changed, users } => {
                            let now = now_ms(self.started);
                            let actions = match users {
                                Some(users) => self.controller.set_sessions(users, now),
                                None => self.controller.update_sessions(changed, now),
                            };
                            self.after_participants(actions, &link_tx).await;
                        }
                        HpbEvent::RoomLeft(sessions) => {
                            let actions = self.controller.remove_sessions(&sessions, now_ms(self.started));
                            self.after_participants(actions, &link_tx).await;
                        }
                        HpbEvent::CallEndedForEveryone => break "ended for everyone".to_string(),
                        HpbEvent::SwitchTo { room_id, .. } if !room_id.is_empty() && room_id != self.token => {
                            let _ = self.events.send(CallEvent::SwitchTo { token: room_id });
                        }
                        HpbEvent::Recording { status } => { let _ = self.events.send(CallEvent::Recording { status }); }
                        HpbEvent::Transcript { speaker, text, is_final, .. } => {
                            let _ = self.events.send(CallEvent::Transcript { speaker, text, is_final });
                        }
                        HpbEvent::Error { code, message } => { let _ = self.events.send(CallEvent::Warning(format!("{code}: {message}"))); }
                        _ => {}
                    },
                    Some(Incoming::Lost { generation, .. }) if generation != self.generation => {}
                    Some(Incoming::Lost { reason, .. }) => {
                        // The HPB ended the session itself (`bye`), or this is the internal signaling: over.
                        if self.hpb_session.is_none() || reason.starts_with("bye") {
                            break format!("signaling lost: {reason}");
                        }
                        self.start_reconnecting();
                    }
                    Some(Incoming::Reconnected { generation, .. }) if generation != self.generation => {}
                    Some(Incoming::Reconnected { sender, fresh, .. }) => self.reconnected(sender, fresh, &link_tx).await,
                    Some(Incoming::ReconnectFailed(reason)) => break format!("signaling lost: {reason}"),
                    None => break "signaling ended".to_string(),
                },
                Some(event) = link_rx.recv() => self.on_link_event(event).await,
                _ = ticker.tick() => {
                    // Also restarts lost connections, or makes them anew, when their time comes.
                    let actions = self.controller.tick(now_ms(self.started));
                    self.execute(actions, &link_tx).await;
                    self.repeat_state().await;
                }
            }
        };
        for (_, link) in self.links.write().await.drain() {
            link.close().await;
        }
        media.abort();
        if let Transport::Hpb(sender) = &self.transport {
            let _ = sender.bye().await;
        }
        let _ = self.client.leave_conversation(&CALL_SESSION, &self.token).await;
        let _ = self.events.send(CallEvent::Ended { reason });
    }

    fn start_reconnecting(&mut self) {
        if self.reconnecting {
            return;
        }
        self.reconnecting = true;
        self.generation += 1;
        let _ = self.events.send(CallEvent::Reconnecting);
        let reconnect = Reconnect {
            client: self.client.clone(),
            settings: self.settings.clone(),
            token: self.token.clone(),
            session: self.hpb_session.clone(),
            nextcloud_session: self.nextcloud_session.clone(),
            call_flags: self.call_flags,
            silent: self.silent,
            recording_consent: self.recording_consent,
            incoming: self.incoming_tx.clone(),
            generation: self.generation,
        };
        tokio::spawn(reconnect.run());
    }

    async fn reconnected(&mut self, sender: HpbSender, fresh: Option<Fresh>, link_tx: &mpsc::UnboundedSender<LinkEvent>) {
        self.transport = Transport::Hpb(sender);
        self.reconnecting = false;
        let waiting = std::mem::take(&mut self.outbox);
        let Some(fresh) = fresh else {
            // The same session: what waited goes now, and the connections never noticed.
            for message in &waiting {
                self.send(message).await;
            }
            let _ = self.events.send(CallEvent::Reconnected { resumed: true });
            return;
        };
        // A new session: everyone knows this client by its new id, so every connection is made anew.
        let mode = if fresh.session.has("mcu") { Mode::MediaServer } else { Mode::Mesh };
        let mut actions: Vec<Action> = self.controller.peers().into_iter().map(|key| Action::Close { key }).collect();
        self.controller = Controller::new(mode, &fresh.session.session_id, self.publishing || self.publishing_video);
        self.execute(std::mem::take(&mut actions), link_tx).await;
        for (key, link) in self.links.write().await.drain() {
            link.close().await;
            if let Some(media) = &self.media_tx {
                let _ = media.send(LinkEvent::State { key, link: link.id(), state: LinkState::Closed });
            }
        }
        self.playback.lock().await.clear();
        self.asked.clear();
        self.told.clear();
        self.state_told.clear();
        self.repeats.clear();
        self.broadcast_repeats = None;
        if let Ok(mut tells) = self.tells_speaking.lock() {
            tells.clear();
        }
        self.nextcloud_session = fresh.nextcloud_session;
        if let Ok(mut shared) = self.shared_session.lock() {
            shared.clone_from(&self.nextcloud_session);
        }
        let session_id = fresh.session.session_id.clone();
        self.hpb_session = Some(fresh.session);
        let _ = self.events.send(CallEvent::Reconnected { resumed: false });
        let _ = self.events.send(CallEvent::Joined { session_id, mode });
        if let Some(status) = fresh.recording {
            let _ = self.events.send(CallEvent::Recording { status });
        }
        let actions = self.controller.start(now_ms(self.started));
        self.execute(actions, link_tx).await;
        self.publish_participants();
    }

    /// Asks the media server for what the connection receiving `key` should bring (`Call::receive`), once that
    /// connection is up and only when it changed: a layer where the HPB has `simulcast`, the video paused or resumed
    /// where it has `update-sdp`.
    async fn ask_receive(&mut self, key: &PeerKey) {
        if self.controller.mode() != Mode::MediaServer {
            return;
        }
        let Some(sid) = self.controller.sid(key).map(str::to_string) else { return };
        let Some((asked_sid, last)) = self.asked.get(key).cloned() else { return };
        let Some(wanted) = receive_wanted(self.holding, self.receiving.get(key).copied(), last) else { return };
        if asked_sid != sid || last == Some(wanted) {
            return;
        }
        let has = |feature: &str| self.hpb_session.as_ref().is_some_and(|session| session.has(feature));
        let (simulcast, pausing) = (has("simulcast"), has("update-sdp"));
        let was_paused = last == Some(Receive::Paused);
        let (layer, video) = match wanted {
            Receive::Layer { substream, temporal } => (simulcast.then_some((substream, temporal)), (pausing && was_paused).then_some(true)),
            Receive::Paused => (None, pausing.then_some(false)),
        };
        self.asked.insert(key.clone(), (sid.clone(), Some(wanted)));
        if layer.is_some() || video.is_some() {
            self.send(&PeerMessage::select_stream(&key.session, &sid, key.wire_room_type(), layer, video)).await;
        }
    }

    async fn send(&mut self, message: &PeerMessage) {
        if self.reconnecting {
            if self.outbox.len() < OUTBOX {
                self.outbox.push(message.clone());
            }
            return;
        }
        if let Err(error) = self.transport.send(message).await {
            let _ = self.events.send(CallEvent::Warning(format!("signaling: {error}")));
        }
    }

    /// The links whose status channel this client speaks on: one participant's (`to`), or everyone's.
    async fn status_links(&self, to: Option<&str>) -> Vec<Arc<PeerLink>> {
        let own = self.controller.own_session().to_string();
        let mode = self.controller.mode();
        self.links
            .read()
            .await
            .iter()
            .filter(|(key, _)| key.room_type == ROOM_VIDEO)
            .filter(|(key, _)| match mode {
                // The media server hands what its publisher connection says to every subscriber.
                Mode::MediaServer => key.session == own,
                Mode::Mesh => to.is_none_or(|to| key.session == to),
            })
            .map(|(_, link)| link.clone())
            .collect()
    }

    async fn send_status(&self, to: Option<&str>, message: &StatusMessage) {
        for link in self.status_links(to).await {
            link.send_status(message).await;
        }
    }

    /// This client's state as status messages: the microphone (and, when on, speaking), the camera.
    fn state_messages(&self) -> Vec<StatusMessage> {
        let audio = self.microphone_on();
        let mut messages = vec![StatusMessage::media(true, audio)];
        if audio {
            messages.push(if self.speaking.load(Ordering::Relaxed) { StatusMessage::Speaking } else { StatusMessage::StoppedSpeaking });
        }
        messages.push(StatusMessage::media(false, self.camera_on()));
        messages
    }

    fn camera_on(&self) -> bool {
        self.publishing_video && !self.camera_off.load(Ordering::Relaxed) && !self.held.load(Ordering::Relaxed)
    }

    /// The microphone as the others are told it: off while muted or held.
    fn microphone_on(&self) -> bool {
        self.publishing && !self.muted.load(Ordering::Relaxed) && !self.held.load(Ordering::Relaxed)
    }

    /// The microphone and camera as signaling, to one participant, and a raised hand (a lowered one is the
    /// default, and is not told).
    async fn tell_media(&mut self, session: &str) {
        let audio = self.microphone_on();
        let video = self.camera_on();
        self.send(&PeerMessage::media_state(session, "audio", audio)).await;
        self.send(&PeerMessage::media_state(session, "video", video)).await;
        let raised = self.hand.lock().ok().and_then(|hand| *hand);
        if let Some(timestamp) = raised {
            self.send(&PeerMessage::raise_hand(session, true, timestamp)).await;
        }
    }

    fn nick_status(&self) -> StatusMessage {
        StatusMessage::NickChanged { name: self.nick.clone(), user_id: self.user_id.clone() }
    }

    /// The media server's repeats: the state to each newcomer as signaling, and to everyone on the publisher's
    /// channel, at the times of [`STATE_REPEATS`].
    async fn repeat_state(&mut self) {
        let now = Instant::now();
        let due: Vec<String> = self.repeats.iter().filter(|(_, (when, _))| *when <= now).map(|(session, _)| session.clone()).collect();
        for session in due {
            self.tell_media(&session).await;
            if !self.nick.is_empty() {
                self.send(&PeerMessage::nick_changed(&session, &self.nick)).await;
            }
            if let Some((when, step)) = self.repeats.get_mut(&session) {
                *step += 1;
                match STATE_REPEATS.get(*step) {
                    Some(at) => *when += Duration::from_secs(at - STATE_REPEATS[*step - 1]),
                    None => {
                        self.repeats.remove(&session);
                    }
                }
            }
        }
        if let Some((when, step)) = self.broadcast_repeats {
            if when <= now {
                let mut messages = self.state_messages();
                if !self.nick.is_empty() {
                    messages.push(self.nick_status());
                }
                for message in &messages {
                    self.send_status(None, message).await;
                }
                self.broadcast_repeats = STATE_REPEATS.get(step + 1).map(|at| (when + Duration::from_secs(at - STATE_REPEATS[step]), step + 1));
            }
        }
    }

    async fn on_message(&mut self, message: PeerMessage, link_tx: &mpsc::UnboundedSender<LinkEvent>) {
        let from = message.from.clone().unwrap_or_default();
        match message.signal() {
            Signal::Reaction(emoji) => {
                let _ = self.events.send(CallEvent::Reaction { from, emoji });
                return;
            }
            Signal::StartedTyping | Signal::StoppedTyping => {
                let _ = self.events.send(CallEvent::Typing { from, typing: message.kind == "startedTyping" });
                return;
            }
            Signal::ForceMute { peer_id } if peer_id == self.controller.own_session() => {
                self.muted.store(true, Ordering::Relaxed);
                let _ = self.events.send(CallEvent::ForceMuted);
                // The others learn the microphone is off, as when the person mutes.
                self.send_status(None, &StatusMessage::AudioOff).await;
                for session in self.controller.others_in_call() {
                    self.send(&PeerMessage::media_state(&session, "audio", false)).await;
                }
                return;
            }
            Signal::Mute(_) => {
                // Muted, they stop speaking (Talk's web client shows it so).
                let was_speaking = self.controller.in_call().iter().any(|(session, state)| session.session_id == from && state.speaking);
                let actions = self.controller.handle(&message, now_ms(self.started));
                self.execute(actions, link_tx).await;
                if was_speaking && !self.controller.in_call().iter().any(|(session, state)| session.session_id == from && state.speaking) {
                    let _ = self.events.send(CallEvent::RemoteSpeaking { session_id: from, speaking: false });
                }
                self.publish_participants();
                return;
            }
            _ => {}
        }
        let actions = self.controller.handle(&message, now_ms(self.started));
        self.execute(actions, link_tx).await;
        self.publish_participants();
    }

    async fn after_participants(&mut self, actions: Vec<Action>, link_tx: &mpsc::UnboundedSender<LinkEvent>) {
        self.execute(actions, link_tx).await;
        // Newcomers learn the name at once; the microphone and camera once they can take them (module docs).
        let mut newcomers = false;
        for session in self.controller.others_in_call() {
            if self.told.insert(session.clone(), ()).is_none() {
                if !self.nick.is_empty() {
                    self.send(&PeerMessage::nick_changed(&session, &self.nick)).await;
                }
                if self.controller.mode() == Mode::MediaServer {
                    self.repeats.insert(session, (Instant::now(), 0));
                    newcomers = true;
                }
            }
        }
        if newcomers {
            self.broadcast_repeats = Some((Instant::now(), 0));
            self.repeat_state().await;
        }
        let in_call: Vec<String> = self.controller.others_in_call();
        self.told.retain(|session, _| in_call.contains(session));
        self.state_told.retain(|session| in_call.contains(session));
        self.repeats.retain(|session, _| in_call.contains(session));
        if in_call.is_empty() {
            self.broadcast_repeats = None;
        }
        self.publish_participants();
    }

    fn publish_participants(&self) {
        let participants = self
            .controller
            .in_call()
            .into_iter()
            .map(|(session, state): (&SignalingSession, ParticipantState)| Participant {
                session_id: session.session_id.clone(),
                user_id: session.user_id.clone(),
                in_call: session.in_call,
                state,
            })
            .collect();
        let _ = self.events.send(CallEvent::Participants(participants));
    }

    /// Whether `link` is the current link of `key`, not one replaced since (its last events can still be queued).
    async fn current(&self, key: &PeerKey, link: u64) -> bool {
        self.links.read().await.get(key).is_some_and(|current| current.id() == link)
    }

    async fn on_link_event(&mut self, event: LinkEvent) {
        match event {
            LinkEvent::Candidate { key, link, .. } | LinkEvent::State { key, link, .. } if !self.current(&key, link).await => {}
            LinkEvent::Candidate { key, candidate, .. } => {
                if let Some(sid) = self.controller.sid(&key).map(str::to_string) {
                    self.send(&self.controller.outgoing(&key, PeerMessage::candidate(&key.session, &sid, key.wire_room_type(), &candidate))).await;
                }
            }
            // Not sent: optional, and Talk's web client fails on its own form of it (`addIceCandidate` refuses
            // the payload).
            LinkEvent::GatheringComplete { .. } => {}
            LinkEvent::State { key, state, .. } => match state {
                LinkState::Connected => {
                    self.controller.connection_up(&key);
                    // Mesh: a participant learns the state once the connection to them is up, once while they stay.
                    let mesh_peer = self.controller.mode() == Mode::Mesh && key.room_type == ROOM_VIDEO;
                    if mesh_peer && self.state_told.insert(key.session.clone()) {
                        for message in self.state_messages() {
                            self.send_status(Some(&key.session), &message).await;
                        }
                        self.tell_media(&key.session).await;
                    }
                    // A receiving connection made anew is asked again for what it should bring.
                    if let Some(sid) = self.controller.sid(&key).map(str::to_string) {
                        if self.asked.get(&key).is_none_or(|(asked, _)| *asked != sid) {
                            self.asked.insert(key.clone(), (sid, None));
                        }
                        self.ask_receive(&key).await;
                    }
                    let _ = self.events.send(CallEvent::Connected(key));
                }
                LinkState::Failed => {
                    let _ = self.events.send(CallEvent::Disconnected(key.clone()));
                    let actions = self.controller.connection_failed(&key, now_ms(self.started));
                    if let Some(link_tx) = self.link_tx.clone() {
                        self.execute(actions, &link_tx).await;
                    }
                }
                LinkState::Disconnected => {
                    self.controller.connection_lost(&key, now_ms(self.started));
                    let _ = self.events.send(CallEvent::Disconnected(key));
                }
                _ => {}
            },
            LinkEvent::Status { key, text } => {
                let Some(message) = StatusMessage::parse(&text) else { return };
                *self.stats.lock().await.status_received.entry(message.kind().to_string()).or_default() += 1;
                let (changed, speaking) = self.controller.handle_status(&key.session, &message);
                if matches!(message, StatusMessage::Speaking | StatusMessage::StoppedSpeaking) {
                    if let Ok(mut tells) = self.tells_speaking.lock() {
                        tells.insert(key.session.clone());
                    }
                }
                if let Some(speaking) = speaking {
                    let _ = self.events.send(CallEvent::RemoteSpeaking { session_id: key.session.clone(), speaking });
                }
                if changed {
                    self.publish_participants();
                }
            }
            // Media goes to the media task (run_media), never here.
            LinkEvent::Audio { .. } | LinkEvent::Video { .. } => {}
        }
    }

    async fn execute(&mut self, actions: Vec<Action>, link_tx: &mpsc::UnboundedSender<LinkEvent>) {
        let remade = self.controller.take_remade();
        if remade > 0 {
            self.stats.lock().await.connections_remade += remade;
        }
        for action in actions {
            match action {
                Action::CreateOffer { key, sid } => {
                    let own = self.controller.mode() == Mode::Mesh || key.session == self.controller.own_session();
                    // A screen connection carries the screen alone.
                    let (audio, video) = if key.is_screen_out() {
                        (false, true)
                    } else {
                        (self.publishing && own, self.publishing_video && own)
                    };
                    let codecs = self.link_codecs(video);
                    match PeerLink::new(key.clone(), &self.link_config, audio, video, &codecs, link_tx.clone(), self.media_tx.clone().unwrap_or_else(|| link_tx.clone())).await {
                        Ok(link) => match link.create_offer().await {
                            Ok(sdp) => {
                                self.links.write().await.insert(key.clone(), Arc::new(link));
                                let mut offer = self.controller.outgoing(&key, PeerMessage::offer(&key.session, &sid, key.wire_room_type(), &sdp, &self.nick));
                                offer.videocodec = self.publisher_codecs(video);
                                self.send(&offer).await;
                            }
                            Err(error) => self.warn(&key, error),
                        },
                        Err(error) => self.warn(&key, error),
                    }
                }
                Action::AcceptOffer { key, sid, sdp } => self.accept_offer(key, sid, sdp, link_tx).await,
                Action::RestartIce { key, sid } => {
                    let Some(link) = self.links.read().await.get(&key).cloned() else { continue };
                    match link.restart_ice().await {
                        Ok(sdp) => {
                            self.stats.lock().await.ice_restarts += 1;
                            self.send(&self.controller.outgoing(&key, PeerMessage::offer(&key.session, &sid, key.wire_room_type(), &sdp, &self.nick))).await;
                        }
                        Err(error) => self.warn(&key, error),
                    }
                }
                Action::Renegotiate { key, sid, sdp } => {
                    let Some(link) = self.links.read().await.get(&key).cloned() else {
                        // Its link could not be made before: made now.
                        self.accept_offer(key, sid, sdp, link_tx).await;
                        continue;
                    };
                    if link.has_remote(&sdp).await {
                        continue;
                    }
                    match link.accept_offer(&sdp).await {
                        Ok(answer) => {
                            self.stats.lock().await.ice_restarts_answered += 1;
                            self.send(&self.controller.outgoing(&key, PeerMessage::answer(&key.session, &sid, key.wire_room_type(), &answer, &self.nick))).await;
                        }
                        Err(error) => self.warn(&key, error),
                    }
                }
                Action::ApplyAnswer { key, sdp } => {
                    if let Some(link) = self.links.read().await.get(&key).cloned() {
                        if let Err(error) = link.apply_answer(&sdp).await {
                            self.warn(&key, error);
                        }
                    }
                }
                Action::AddCandidate { key, candidate } => {
                    if let Some(link) = self.links.read().await.get(&key).cloned() {
                        let _ = link.add_candidate(&candidate).await;
                    }
                }
                Action::Close { key } => {
                    if let Some(link) = self.links.write().await.remove(&key) {
                        link.close().await;
                    }
                    let _ = self.events.send(CallEvent::Closed(key.clone()));
                    self.playback.lock().await.remove(&key);
                    // The media task forgets the link's decoder.
                    if let Some(media) = &self.media_tx {
                        let _ = media.send(LinkEvent::State { key: key.clone(), link: 0, state: LinkState::Closed });
                    }
                }
                Action::Send(message) => self.send(&message).await,
            }
        }
    }

    /// Makes a link from the other side's offer, and sends the answer.
    async fn accept_offer(&mut self, key: PeerKey, sid: String, sdp: String, link_tx: &mpsc::UnboundedSender<LinkEvent>) {
        let own = self.controller.mode() == Mode::Mesh && key.room_type == talk_api::signaling::ROOM_VIDEO;
        let (audio, video) = (self.publishing && own, self.publishing_video && own);
        let codecs = self.link_codecs(video);
        match PeerLink::new(key.clone(), &self.link_config, audio, video, &codecs, link_tx.clone(), self.media_tx.clone().unwrap_or_else(|| link_tx.clone())).await {
            Ok(link) => match link.accept_offer(&sdp).await {
                Ok(answer) => {
                    self.links.write().await.insert(key.clone(), Arc::new(link));
                    self.send(&self.controller.outgoing(&key, PeerMessage::answer(&key.session, &sid, key.wire_room_type(), &answer, &self.nick))).await;
                }
                Err(error) => self.warn(&key, error),
            },
            Err(error) => self.warn(&key, error),
        }
    }

    /// The video codecs of a new link: those it sends best first on a link that sends (VP8 alone, or the override's,
    /// on the media server's publisher), or every codec this client decodes on one that only receives.
    fn link_codecs(&self, sends_video: bool) -> Vec<VideoCodec> {
        match (sends_video, self.controller.mode()) {
            (true, Mode::MediaServer) => self.plan.publish.clone(),
            (true, Mode::Mesh) => self.plan.send.clone(),
            (false, _) => self.plan.receive.clone(),
        }
    }

    /// The codecs asked of the media server for this client's own stream (an offer's `videocodec`), where they are
    /// other than its default, VP8 alone, and the HPB takes them.
    fn publisher_codecs(&self, sends_video: bool) -> Option<String> {
        let publisher = sends_video && self.controller.mode() == Mode::MediaServer;
        let takes = self.hpb_session.as_ref().is_some_and(|session| session.has("offer-codecs"));
        (publisher && takes && self.plan.publish != [VideoCodec::Vp8]).then(|| self.plan.publish.iter().map(|codec| codec.token()).collect::<Vec<_>>().join(","))
    }

    fn warn(&self, key: &PeerKey, error: impl std::fmt::Display) {
        let _ = self.events.send(CallEvent::Warning(format!("{} ({}): {error}", key.session, key.room_type)));
    }
}

#[cfg(feature = "video")]
type VideoDecoderFactory = crate::video::DecoderFactory;
#[cfg(not(feature = "video"))]
type VideoDecoderFactory = ();

/// The media task: decodes what the links receive, apart from negotiation (PRINCIPLES.md, 4). Audio goes to each
/// participant's playback stream; video is decoded into pictures for the app, asking for a keyframe while a stream
/// has none.
async fn run_media(
    mut media: mpsc::UnboundedReceiver<LinkEvent>,
    links: Links,
    playback: Playback,
    stats: Arc<Mutex<CallStats>>,
    events: mpsc::UnboundedSender<CallEvent>,
    decoder: Option<VideoDecoderFactory>,
    held: Arc<AtomicBool>,
) {
    let _ = &decoder;
    #[cfg(feature = "video")]
    let mut receivers: HashMap<PeerKey, crate::video::VideoReceiver> = HashMap::new();
    let mut keyframe_asked: HashMap<PeerKey, Instant> = HashMap::new();
    let _ = &links;
    let _ = &events;
    while let Some(event) = media.recv().await {
        match event {
            LinkEvent::Audio { key, sequence, payload } => {
                // On hold, nothing that arrives is decoded or played.
                if held.load(Ordering::Relaxed) {
                    *stats.lock().await.audio_packets_received.entry(key.session).or_default() += 1;
                    continue;
                }
                {
                    let mut playback = playback.lock().await;
                    let stream = match playback.entry(key.clone()) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => match PlaybackStream::new() {
                            Ok(stream) => entry.insert(stream),
                            Err(_) => continue,
                        },
                    };
                    let _ = stream.push(sequence, &payload);
                }
                *stats.lock().await.audio_packets_received.entry(key.session).or_default() += 1;
            }
            LinkEvent::Video { key, codec, packet } => {
                *stats.lock().await.video_packets_received.entry(key.session.clone()).or_default() += 1;
                #[cfg(feature = "video")]
                if held.load(Ordering::Relaxed) {
                    // Its decoder goes; the one made after the hold asks for a keyframe to start from.
                    receivers.remove(&key);
                    continue;
                }
                #[cfg(feature = "video")]
                {
                    // A payload type of no codec this client takes: nothing to decode it with.
                    let Some(codec) = codec else { continue };
                    let told = |receiver: &crate::video::VideoReceiver| CallEvent::VideoStream {
                        key: key.clone(),
                        sending: false,
                        codec,
                        coder: receiver.decoder_name().to_string(),
                        hardware: receiver.decoder_hardware(),
                    };
                    // The sender changed codec (its encoder failed): a receiver for the new one.
                    if receivers.get(&key).is_some_and(|receiver| receiver.codec() != codec) {
                        receivers.remove(&key);
                    }
                    let receiver = match receivers.entry(key.clone()) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => match crate::video::VideoReceiver::with_decoder(codec, decoder.as_ref()) {
                            Ok(receiver) => {
                                let _ = events.send(told(&receiver));
                                entry.insert(receiver)
                            }
                            Err(_) => continue,
                        },
                    };
                    let before = receiver.decoder_name().to_string();
                    for frame in receiver.push(*packet) {
                        let _ = events.send(CallEvent::VideoFrame { key: key.clone(), frame });
                    }
                    if receiver.decoder_name() != before {
                        let _ = events.send(told(receiver));
                    }
                    if receiver.wants_keyframe() && keyframe_asked.get(&key).is_none_or(|asked| asked.elapsed() > Duration::from_secs(1)) {
                        keyframe_asked.insert(key.clone(), Instant::now());
                        if let Some(link) = links.read().await.get(&key).cloned() {
                            link.request_keyframe().await;
                        }
                    }
                }
                #[cfg(not(feature = "video"))]
                let _ = (codec, packet);
            }
            LinkEvent::State { key, state: LinkState::Closed, .. } => {
                #[cfg(feature = "video")]
                receivers.remove(&key);
                keyframe_asked.remove(&key);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_call_asks_for_no_video_and_resumed_asks_again() {
        let small = Receive::Layer { substream: 0, temporal: 1 };
        assert_eq!(receive_wanted(true, Some(small), Some(small)), Some(Receive::Paused), "held: paused, whatever was asked");
        assert_eq!(receive_wanted(true, None, None), Some(Receive::Paused));
        assert_eq!(receive_wanted(false, Some(small), Some(Receive::Paused)), Some(small), "resumed: what the app asked");
        assert_eq!(receive_wanted(false, None, Some(Receive::Paused)), Some(Receive::Layer { substream: 2, temporal: 2 }), "resumed with nothing asked: every layer again");
        assert_eq!(receive_wanted(false, None, None), None, "never held, nothing asked: nothing to ask");
    }
}
