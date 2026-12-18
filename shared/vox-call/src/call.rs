//! One call, running (ARCHITECTURE.md, "Calls"): joins the conversation and the call, connects the signaling
//! (internal or the HPB), and drives the [`Controller`]'s actions with the media engine, in one task.
//!
//! The platform's side is three calls and a channel: [`Call::push_microphone`] with each 10 ms microphone frame,
//! [`Call::pull_speaker`] for each 10 ms speaker frame, the controls ([`Call::set_muted`], [`Call::raise_hand`],
//! [`Call::send_reaction`], [`Call::set_typing`], [`Call::leave`]), and the [`CallEvent`]s.
//!
//! Media does not go through the call's task: the microphone and camera are encoded and written to the links
//! directly, what arrives is decoded by a media task of its own (`run_media`), and the speakers read the decoded
//! streams, so signaling work never delays a frame (PRINCIPLES.md, 4).

use crate::audio::{processor_for, CapturePipeline, PlaybackStream, Processing, FRAME};
use crate::controller::{Action, Controller, Mode, ParticipantState, PeerKey};
use crate::engine::{LinkConfig, LinkEvent, LinkState, PeerLink};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use talk_api::hpb::{self, HpbEvent, HpbSender};
use talk_api::signaling::{flags, IceServer, InternalSignal, PeerMessage, Signal, SignalingSession};
use talk_api::Client;
use tokio::sync::{mpsc, Mutex, RwLock};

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
}

impl Default for CallOptions {
    fn default() -> Self {
        Self { audio: true, video: false, nick: String::new(), silent: false, processing: Processing::RnNoise, relay_only: false, ice_servers: None, signaling_url: None }
    }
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
    /// The local speaking state changed (the talking indicator).
    Speaking(bool),
    /// A participant started or stopped speaking, from the level of what arrives from them.
    RemoteSpeaking { session_id: String, speaking: bool },
    Reaction { from: String, emoji: String },
    Typing { from: String, typing: bool },
    /// A moderator muted this client: the microphone is off now.
    ForceMuted,
    /// A picture from a participant's camera or screen (feature `video`).
    #[cfg(feature = "video")]
    VideoFrame { key: PeerKey, frame: crate::video::I420Frame },
    /// Talk asks to move to another conversation's call (the HPB's `switchto`): breakout rooms started or
    /// stopped. The call goes on until the app leaves it; the app follows by leaving and joining `token`'s call.
    SwitchTo { token: String },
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

enum Command {
    Leave { end_for_everyone: bool },
    ScreenShare(bool),
    Broadcast(Box<dyn Fn(&str) -> PeerMessage + Send>),
    ToConversation(Box<dyn Fn(&str) -> PeerMessage + Send>),
}

enum Incoming {
    Internal(Vec<InternalSignal>),
    Hpb(HpbEvent),
    Lost(String),
}

#[derive(Clone)]
enum Transport {
    Internal { client: Client, token: String, session_id: String },
    Hpb(HpbSender),
}

impl Transport {
    async fn send(&self, message: &PeerMessage) -> talk_api::Result<()> {
        match self {
            Transport::Internal { client, token, session_id } => client.send_signaling(token, session_id, std::slice::from_ref(message)).await,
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
    #[cfg(feature = "video")]
    encoder: Arc<Mutex<Option<crate::video::Vp8Encoder>>>,
    #[cfg(feature = "video")]
    screen_encoder: Arc<Mutex<Option<crate::video::Vp8Encoder>>>,
    /// Each participant's speaking state and how many quiet frames since they last spoke.
    remote_speaking: Mutex<HashMap<String, (bool, u32)>>,
}

/// A frame louder than this counts as speech for the remote speaking rings.
const SPEAKING_DBFS: f32 = -45.0;
/// Quiet frames (10 ms) before a participant counts as silent again.
const SPEAKING_HANGOVER: u32 = 40;

/// Counters, for tests and diagnostics.
#[derive(Clone, Debug, Default)]
pub struct CallStats {
    pub audio_packets_sent: u64,
    pub audio_packets_received: HashMap<String, u64>,
    pub video_packets_received: HashMap<String, u64>,
}

/// How long a connection may stay disconnected before it is made again.
const RECONNECT_AFTER: Duration = Duration::from_secs(8);

fn now_ms(start: Instant) -> u64 {
    start.elapsed().as_millis() as u64
}

impl Call {
    /// Joins the conversation and its call. Events arrive on the returned channel until [`CallEvent::Ended`].
    pub async fn start(client: Client, token: &str, options: CallOptions) -> Result<(Call, mpsc::UnboundedReceiver<CallEvent>), CallError> {
        let joined = match client.join_conversation(token, false).await {
            Err(error) if error.status() == Some(409) => client.join_conversation(token, true).await?,
            other => other?,
        };
        // From here on a failure leaves the conversation again, so a call that could not start leaves no session.
        let leave_client = client.clone();
        let started = Self::start_joined(client, token, options, joined).await;
        if started.is_err() {
            let _ = leave_client.leave_conversation(token).await;
        }
        started
    }

    async fn start_joined(
        client: Client,
        token: &str,
        options: CallOptions,
        joined: talk_api::signaling::JoinedConversation,
    ) -> Result<(Call, mpsc::UnboundedReceiver<CallEvent>), CallError> {
        let mut settings = client.signaling_settings(token).await?;
        if let Some(url) = &options.signaling_url {
            settings.server = url.clone();
        }
        let (incoming_tx, incoming_rx) = mpsc::unbounded_channel();
        let (transport, own_session, mode) = if settings.is_external() {
            let (session, sender, mut receiver) = hpb::connect(&client, &settings, token, &joined.session_id).await?;
            let incoming = incoming_tx.clone();
            tokio::spawn(async move {
                loop {
                    match receiver.next().await {
                        Ok(HpbEvent::Closed { reason }) => {
                            let _ = incoming.send(Incoming::Lost(reason));
                            break;
                        }
                        Ok(event) => {
                            if incoming.send(Incoming::Hpb(event)).is_err() {
                                break;
                            }
                        }
                        Err(error) => {
                            let _ = incoming.send(Incoming::Lost(error.to_string()));
                            break;
                        }
                    }
                }
            });
            let mode = if session.has("mcu") { Mode::MediaServer } else { Mode::Mesh };
            (Transport::Hpb(sender), session.session_id, mode)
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
                            let _ = incoming.send(Incoming::Lost(error.to_string()));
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
        if let Err(error) = client.join_call(token, call_flags, options.silent).await {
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
        let _ = events_tx.send(CallEvent::Joined { session_id: own_session.clone(), mode });

        let link_config = LinkConfig { ice_servers: options.ice_servers.clone().unwrap_or_else(|| settings.ice_servers()), relay_only: options.relay_only };
        let driver = Driver {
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
            disconnected: HashMap::new(),
            links: links.clone(),
            playback: playback.clone(),
            events: events_tx.clone(),
            stats: stats.clone(),
            muted: muted.clone(),
            started: Instant::now(),
            told: HashMap::new(),
        };
        tokio::spawn(driver.run(commands_rx, incoming_rx));
        Ok((
            Call {
                commands: commands_tx,
                links,
                playback,
                capture,
                events: events_tx,
                muted,
                stats,
                camera_off: Arc::new(std::sync::atomic::AtomicBool::new(!video)),
                remote_speaking: Mutex::new(HashMap::new()),
                #[cfg(feature = "video")]
                encoder: Arc::new(Mutex::new(None)),
                #[cfg(feature = "video")]
                screen_encoder: Arc::new(Mutex::new(None)),
            },
            events_rx,
        ))
    }

    /// One 10 ms microphone frame (480 samples at 48 kHz, mono). Every second one is sent.
    pub async fn push_microphone(&self, frame: &[f32]) -> Result<(), CallError> {
        let encoded = {
            let mut capture = self.capture.lock().await;
            capture.set_muted(self.muted.load(std::sync::atomic::Ordering::Relaxed));
            capture.push(frame)?
        };
        let Some(encoded) = encoded else { return Ok(()) };
        if let Some(speaking) = encoded.speaking {
            let _ = self.events.send(CallEvent::Speaking(speaking));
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
            let mut speaking = self.remote_speaking.lock().await;
            for (session, level) in levels {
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

    /// Mutes or unmutes the microphone, and tells the others.
    pub fn set_muted(&self, muted: bool) {
        self.muted.store(muted, std::sync::atomic::Ordering::Relaxed);
        let _ = self.commands.send(Command::Broadcast(Box::new(move |to| PeerMessage::media_state(to, "audio", !muted))));
    }

    /// Turns the camera off (frames pushed are dropped) or on, and tells the others.
    pub fn set_camera(&self, on: bool) {
        self.camera_off.store(!on, std::sync::atomic::Ordering::Relaxed);
        let _ = self.commands.send(Command::Broadcast(Box::new(move |to| PeerMessage::media_state(to, "video", on))));
    }

    /// One camera frame (I420), at the camera's own pace (about 30 a second). The encoder follows its size; a
    /// keyframe goes at least every two seconds.
    #[cfg(feature = "video")]
    pub async fn push_camera(&self, frame: &crate::video::I420Frame) -> Result<(), CallError> {
        if self.camera_off.load(std::sync::atomic::Ordering::Relaxed) {
            return Ok(());
        }
        self.push_video(frame, talk_api::signaling::ROOM_VIDEO, &self.encoder, 800).await
    }

    /// Starts or stops sharing the screen. The frames come through [`Call::push_screen`].
    pub fn set_screen_share(&self, on: bool) {
        let _ = self.commands.send(Command::ScreenShare(on));
    }

    /// One frame of the shared screen (I420); a separate stream from the camera, at a higher bit rate for text.
    #[cfg(feature = "video")]
    pub async fn push_screen(&self, frame: &crate::video::I420Frame) -> Result<(), CallError> {
        self.push_video(frame, talk_api::signaling::ROOM_SCREEN, &self.screen_encoder, 1500).await
    }

    #[cfg(feature = "video")]
    async fn push_video(&self, frame: &crate::video::I420Frame, room_type: &str, encoder: &Mutex<Option<crate::video::Vp8Encoder>>, bitrate: u32) -> Result<(), CallError> {
        let links: Vec<Arc<PeerLink>> = self.links.read().await.iter().filter(|(key, link)| key.wire_room_type() == room_type && link.sends_video()).map(|(_, link)| link.clone()).collect();
        if links.is_empty() {
            return Ok(());
        }
        let encoded = {
            let mut encoder = encoder.lock().await;
            let fresh = encoder.is_none();
            if fresh {
                *encoder = Some(crate::video::Vp8Encoder::new(frame.width, frame.height, bitrate, 30).map_err(|error| CallError::Video(error.to_string()))?);
            }
            let encoder = encoder.as_mut().expect("made above");
            match encoder.encode(frame, fresh) {
                Ok(encoded) => encoded,
                // The size changed: start again at the new size.
                Err(_) => {
                    *encoder = crate::video::Vp8Encoder::new(frame.width, frame.height, bitrate, 30).map_err(|error| CallError::Video(error.to_string()))?;
                    encoder.encode(frame, true).map_err(|error| CallError::Video(error.to_string()))?
                }
            }
        };
        for frame in &encoded {
            for link in &links {
                let _ = link.send_video(&frame.data, Duration::from_millis(33)).await;
            }
        }
        Ok(())
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn raise_hand(&self, raised: bool) {
        let timestamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as i64).unwrap_or(0);
        let _ = self.commands.send(Command::Broadcast(Box::new(move |to| PeerMessage::raise_hand(to, raised, timestamp))));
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
    pub fn leave(&self, end_for_everyone: bool) {
        let _ = self.commands.send(Command::Leave { end_for_everyone });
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
    /// Connections lost for now, since when: one that does not come back is made again.
    disconnected: HashMap<PeerKey, Instant>,
    links: Links,
    playback: Playback,
    events: mpsc::UnboundedSender<CallEvent>,
    stats: Arc<Mutex<CallStats>>,
    muted: Arc<std::sync::atomic::AtomicBool>,
    started: Instant,
    /// Participants already told this client's state, so a join is told once.
    told: HashMap<String, ()>,
}

impl Driver {
    async fn run(mut self, mut commands: mpsc::UnboundedReceiver<Command>, mut incoming: mpsc::UnboundedReceiver<Incoming>) {
        let (link_tx, mut link_rx) = mpsc::unbounded_channel::<LinkEvent>();
        let (media_tx, media_rx) = mpsc::unbounded_channel::<LinkEvent>();
        self.link_tx = Some(link_tx.clone());
        self.media_tx = Some(media_tx.clone());
        let media = tokio::spawn(run_media(media_rx, self.links.clone(), self.playback.clone(), self.stats.clone(), self.events.clone()));
        let actions = self.controller.start(now_ms(self.started));
        self.execute(actions, &link_tx).await;
        let mut ticker = tokio::time::interval(Duration::from_secs(1));
        let reason = loop {
            tokio::select! {
                command = commands.recv() => match command {
                    Some(Command::Leave { end_for_everyone }) => {
                        let _ = self.client.leave_call(&self.token, end_for_everyone).await;
                        break "left".to_string();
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
                        HpbEvent::CallEndedForEveryone => break "ended for everyone".to_string(),
                        HpbEvent::SwitchTo { room_id, .. } if !room_id.is_empty() && room_id != self.token => {
                            let _ = self.events.send(CallEvent::SwitchTo { token: room_id });
                        }
                        HpbEvent::Error { code, message } => { let _ = self.events.send(CallEvent::Warning(format!("{code}: {message}"))); }
                        _ => {}
                    },
                    Some(Incoming::Lost(reason)) => break format!("signaling lost: {reason}"),
                    None => break "signaling ended".to_string(),
                },
                Some(event) = link_rx.recv() => self.on_link_event(event).await,
                _ = ticker.tick() => {
                    let actions = self.controller.tick(now_ms(self.started));
                    self.execute(actions, &link_tx).await;
                    // Lost for longer than ICE takes to come back: made again, as a failure is.
                    let lost: Vec<PeerKey> = self.disconnected.iter().filter(|(_, since)| since.elapsed() >= RECONNECT_AFTER).map(|(key, _)| key.clone()).collect();
                    for key in lost {
                        self.disconnected.remove(&key);
                        let actions = self.controller.connection_failed(&key, now_ms(self.started));
                        self.execute(actions, &link_tx).await;
                    }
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
        let _ = self.client.leave_conversation(&self.token).await;
        let _ = self.events.send(CallEvent::Ended { reason });
    }

    async fn send(&self, message: &PeerMessage) {
        if let Err(error) = self.transport.send(message).await {
            let _ = self.events.send(CallEvent::Warning(format!("signaling: {error}")));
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
                self.muted.store(true, std::sync::atomic::Ordering::Relaxed);
                let _ = self.events.send(CallEvent::ForceMuted);
                // The others learn the microphone is off, as when the person mutes.
                for session in self.controller.others_in_call() {
                    self.send(&PeerMessage::media_state(&session, "audio", false)).await;
                }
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
        // Tell newcomers this client's state: microphone and camera, and the name.
        let muted = self.muted.load(std::sync::atomic::Ordering::Relaxed);
        for session in self.controller.others_in_call() {
            if self.told.insert(session.clone(), ()).is_none() {
                self.send(&PeerMessage::media_state(&session, "audio", self.publishing && !muted)).await;
                self.send(&PeerMessage::media_state(&session, "video", self.publishing_video)).await;
                if !self.nick.is_empty() {
                    self.send(&PeerMessage::nick_changed(&session, &self.nick)).await;
                }
            }
        }
        let in_call: Vec<String> = self.controller.others_in_call();
        self.told.retain(|session, _| in_call.contains(session));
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

    async fn on_link_event(&mut self, event: LinkEvent) {
        match event {
            LinkEvent::Candidate { key, candidate } => {
                if let Some(sid) = self.controller.sid(&key).map(str::to_string) {
                    self.send(&PeerMessage::candidate(&key.session, &sid, key.wire_room_type(), &candidate)).await;
                }
            }
            // Not sent: optional, and Talk's web client fails on its own form of it (`addIceCandidate` refuses
            // the payload).
            LinkEvent::GatheringComplete { .. } => {}
            LinkEvent::State { key, state } => match state {
                LinkState::Connected => {
                    self.disconnected.remove(&key);
                    let _ = self.events.send(CallEvent::Connected(key));
                }
                LinkState::Failed => {
                    self.disconnected.remove(&key);
                    let _ = self.events.send(CallEvent::Disconnected(key.clone()));
                    let actions = self.controller.connection_failed(&key, now_ms(self.started));
                    if let Some(link_tx) = self.link_tx.clone() {
                        self.execute(actions, &link_tx).await;
                    }
                }
                LinkState::Disconnected => {
                    self.disconnected.entry(key.clone()).or_insert_with(Instant::now);
                    let _ = self.events.send(CallEvent::Disconnected(key));
                }
                _ => {}
            },
            // Media goes to the media task (run_media), never here.
            LinkEvent::Audio { .. } | LinkEvent::Video { .. } => {}
        }
    }

    async fn execute(&mut self, actions: Vec<Action>, link_tx: &mpsc::UnboundedSender<LinkEvent>) {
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
                    match PeerLink::new(key.clone(), &self.link_config, audio, video, link_tx.clone(), self.media_tx.clone().unwrap_or_else(|| link_tx.clone())).await {
                        Ok(link) => match link.create_offer().await {
                            Ok(sdp) => {
                                self.links.write().await.insert(key.clone(), Arc::new(link));
                                self.send(&PeerMessage::offer(&key.session, &sid, key.wire_room_type(), &sdp, &self.nick)).await;
                            }
                            Err(error) => self.warn(&key, error),
                        },
                        Err(error) => self.warn(&key, error),
                    }
                }
                Action::AcceptOffer { key, sid, sdp } => {
                    let own = self.controller.mode() == Mode::Mesh && key.room_type == talk_api::signaling::ROOM_VIDEO;
                    let (audio, video) = (self.publishing && own, self.publishing_video && own);
                    match PeerLink::new(key.clone(), &self.link_config, audio, video, link_tx.clone(), self.media_tx.clone().unwrap_or_else(|| link_tx.clone())).await {
                        Ok(link) => match link.accept_offer(&sdp).await {
                            Ok(answer) => {
                                self.links.write().await.insert(key.clone(), Arc::new(link));
                                self.send(&PeerMessage::answer(&key.session, &sid, key.wire_room_type(), &answer, &self.nick)).await;
                            }
                            Err(error) => self.warn(&key, error),
                        },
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
                    self.disconnected.remove(&key);
                    if let Some(link) = self.links.write().await.remove(&key) {
                        link.close().await;
                    }
                    self.playback.lock().await.remove(&key);
                    // The media task forgets the link's decoder.
                    if let Some(media) = &self.media_tx {
                        let _ = media.send(LinkEvent::State { key: key.clone(), state: LinkState::Closed });
                    }
                }
                Action::Send(message) => self.send(&message).await,
            }
        }
    }

    fn warn(&self, key: &PeerKey, error: impl std::fmt::Display) {
        let _ = self.events.send(CallEvent::Warning(format!("{} ({}): {error}", key.session, key.room_type)));
    }
}

/// The media task: decodes what the links receive, apart from negotiation (PRINCIPLES.md, 4). Audio goes to each
/// participant's playback stream; video is decoded into pictures for the app, asking for a keyframe while a stream
/// has none.
async fn run_media(
    mut media: mpsc::UnboundedReceiver<LinkEvent>,
    links: Links,
    playback: Playback,
    stats: Arc<Mutex<CallStats>>,
    events: mpsc::UnboundedSender<CallEvent>,
) {
    #[cfg(feature = "video")]
    let mut receivers: HashMap<PeerKey, crate::video::VideoReceiver> = HashMap::new();
    let mut keyframe_asked: HashMap<PeerKey, Instant> = HashMap::new();
    let _ = &links;
    let _ = &events;
    while let Some(event) = media.recv().await {
        match event {
            LinkEvent::Audio { key, sequence, payload } => {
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
            LinkEvent::Video { key, packet } => {
                *stats.lock().await.video_packets_received.entry(key.session.clone()).or_default() += 1;
                #[cfg(feature = "video")]
                {
                    let receiver = match receivers.entry(key.clone()) {
                        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                        std::collections::hash_map::Entry::Vacant(entry) => match crate::video::VideoReceiver::new() {
                            Ok(receiver) => entry.insert(receiver),
                            Err(_) => continue,
                        },
                    };
                    for frame in receiver.push(*packet) {
                        let _ = events.send(CallEvent::VideoFrame { key: key.clone(), frame });
                    }
                    if receiver.wants_keyframe() && keyframe_asked.get(&key).is_none_or(|asked| asked.elapsed() > Duration::from_secs(1)) {
                        keyframe_asked.insert(key.clone(), Instant::now());
                        if let Some(link) = links.read().await.get(&key).cloned() {
                            link.request_keyframe().await;
                        }
                    }
                }
                #[cfg(not(feature = "video"))]
                let _ = packet;
            }
            LinkEvent::State { key, state: LinkState::Closed } => {
                #[cfg(feature = "video")]
                receivers.remove(&key);
                keyframe_asked.remove(&key);
            }
            _ => {}
        }
    }
}
