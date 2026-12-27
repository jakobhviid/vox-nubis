//! Calls on the Mac (ROADMAP.md, M3, step 12; ARCHITECTURE.md, "Audio on the Mac", "Video on the Mac"): the account's
//! own call driven by the core's rules and `vox-call`, with the Mac's microphone, speakers, camera and screen at its
//! edges.
//!
//! **What is whose.** Which call this client is in, how far joining has come, the leaves the server has not confirmed
//! and the call buttons are the core's (`vox_core::calls::CallControls`, through the driver), as on Linux; so are when
//! the sheet before joining shows, "You are muted" and push to talk (`vox_core::call_basics`), the call bar's words
//! and the recording's consent. The call itself is `vox-call`'s. Swift records and plays with one AVAudioEngine and
//! hands 10 ms frames each way ([`CallSession::push_microphone`], [`CallSession::pull_speaker`]) from a thread of its
//! own, never from the audio's render callbacks, so nothing here runs on Core Audio's real-time thread.
//!
//! **The processing** follows Settings' Noise Suppression and whether macOS's voice processing runs
//! ([`processing`]): the system's echo cancellation (`EchoCancellation::Platform`) while it runs, AEC3 when it is off
//! or will not start, so the echo is always cancelled once.
//!
//! **Video:** Swift pushes the camera's and the shared screen's pictures as I420 ([`CallSession::push_camera`],
//! [`CallSession::push_screen`]) from its capture queues, and gets each participant's pictures through a
//! [`CallVideoSink`], at most 20 a second a tile, as Linux's window draws them. VideoToolbox's encoders and decoders
//! come from the probe (`crate::video`). Where the tiles go is the core's `call_layout`, kept here per call
//! ([`CallSession::arrange`]), and so is the order of the raised hands (`call_basics::RaisedHands`).
//!
//! **A tile's menu, breakout rooms and live transcription:** what a tile's menu offers is the layout's
//! ([`CallSession::tile_menu`]); a call moves with breakout rooms through the HPB's `switchto`
//! ([`CallUpdate::SwitchTo`]) and, on the internal signaling, by the core's reading of the list
//! ([`Account::breakout_call_move`]); live transcription's lines come worded by the core ([`CallUpdate::Caption`]).

use talk_api::IntentTicket;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use talk_api::Client;
use vox_call::audio::{EchoCancellation, Processing};
use vox_call::call::{Call, CallEvent, CallOptions, Participant};
use vox_call::controller::{Mode, PeerKey};
use vox_core::call_basics::{self, Entry, HandToast, MutedNotice, PushToTalk, RaisedHands, Recording, Shared};
use vox_core::breakout::Follower;
use vox_core::call_layout::{Arrangement, LayoutChoice, LayoutState, StripPlacement, StripSide, Tile, TileAction, TileKind};
use vox_core::calls::{self as core_calls, Buttons, Generation, Phase, Start};
use vox_core::driver::AccountDriver;
use vox_core::i18n::tr;
use vox_core::settings::NoiseSuppression as Noise;

use crate::account::{Account, AccountEvent, AccountListener};
use crate::details::ready_session;
use crate::video::VideoPicture;
use crate::{cancellable, runtime, BridgeError};

/// One's own tile's key in the layout ([`CallSession::arrange`]); a participant's is their session, their shared
/// screen's `screen:` and their session.
pub const OWN_TILE: &str = "own";

/// A received tile is given at most this many pictures a second: each drawn costs a frame of the window's, for little
/// the eye gains past it (as Linux's window).
const PICTURES_A_SECOND: u64 = 20;

/// How a call is entered, as the core tells them apart (`vox_core::call_basics::Entry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallEntry {
    /// The person starts or joins it: the call buttons, the call bar's Join, a missed call's Call Back.
    Start,
    /// The person answers a call that rings: the ring's Answer.
    Answer,
    /// The call moves by itself, with breakout rooms opening or closing: no sheet, unless the server asks for the
    /// recording's consent.
    Move,
}

impl From<CallEntry> for Entry {
    fn from(entry: CallEntry) -> Self {
        match entry {
            CallEntry::Start => Entry::Start,
            CallEntry::Answer => Entry::Answer,
            CallEntry::Move => Entry::Move,
        }
    }
}

/// What starting or joining a conversation's call does ([`Account::begin_call`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallPlan {
    pub generation: u64,
    /// This client is in that call already, or joining it: its window comes forward, nothing else.
    pub present: bool,
    /// The sheet before joining shows first (`vox_core::call_basics::shows_sheet`).
    pub sheet: bool,
    /// The server asks for the recording's consent: the sheet says so, and its button is Agree and Join.
    pub consent: bool,
    /// The conversation's name, the call window's title.
    pub name: String,
    /// The sheet's button: Join, or Agree and Join.
    pub join_label: String,
    /// The sheet's line about the recording, where the server asks for consent.
    pub recording_line: Option<String>,
    /// The emoji the server takes as reactions in a call, in its order (`call_basics::reactions`).
    pub reactions: Vec<String>,
    /// The server offers live transcription: the call window's switch shows (`call_basics::live_transcription`).
    pub live_transcription: bool,
}

/// What a conversation's call buttons and call bar show (`vox_core::calls::Buttons`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallButtons {
    /// No call: start one, if the account may.
    Start { enabled: bool },
    /// A call others are in: join it (the call bar shows).
    Join,
    /// This client is joining.
    Joining,
    /// This client is in the call.
    InCall,
    /// This client's call here is on hold: the bar says so, with Resume (`vox_core::calls::on_hold_bar_text`).
    OnHold,
}

impl From<Buttons> for CallButtons {
    fn from(buttons: Buttons) -> Self {
        match buttons {
            Buttons::Start { enabled } => CallButtons::Start { enabled },
            Buttons::Join => CallButtons::Join,
            Buttons::Joining => CallButtons::Joining,
            Buttons::InCall => CallButtons::InCall,
            Buttons::OnHold => CallButtons::OnHold,
        }
    }
}

/// How many people are in a call this client is not in, for the call bar.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallCount {
    /// "Call in progress · 3 people", or "You're in this call on another device" (`elsewhere`).
    pub words: String,
    /// Nobody but a session this client left behind (a leave not confirmed yet): the bar hides.
    pub only_left_behind: bool,
    /// The account is in the call on another device, never named (Talk's sessions name none).
    pub elsewhere: bool,
    /// The bar's button: "Join", or "Join Here" where the account is in the call elsewhere.
    pub join: String,
}

/// What Swift tells as it joins.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct JoinRequest {
    /// Joined muted, from the sheet.
    pub muted: bool,
    /// macOS's voice processing runs on the call's engine: the system cancels the echo.
    pub voice_processing: bool,
    /// The person agreed to the recording in the sheet.
    pub recording_consent: bool,
    /// The camera is on as the call starts (the sheet's switch, Start Video Call, Answer with Video). The call sends
    /// video whenever it is on, so it can be turned on later in a call started without it.
    pub camera_on: bool,
    /// The video codecs to offer in place of the chosen ones, as `VOX_NUBIS_CODECS` on Linux (`h264,vp8`): a Dev
    /// build's `-codecs`, for checks; empty for the chosen ones.
    pub codecs: String,
    /// Tiles to a page of the grid, fewer than the core's sixteen: a Dev build's `-callPageSize`, for a check of the
    /// pages with few people; 0 for the core's.
    pub page_size: u32,
}

/// Someone else in the call.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallPerson {
    pub session_id: String,
    /// Their user id, for their picture; empty for a guest.
    pub user_id: String,
    pub name: String,
    pub microphone_on: bool,
    /// Their camera, as they tell it: their pictures show only while it is on.
    pub camera_on: bool,
    /// Their raised hand's place in the order the hands went up, from 1; 0 while lowered.
    pub hand: u32,
    /// The hand's words: "Hand 2 of 3", or "Hand raised" alone; empty while lowered.
    pub hand_words: String,
}

/// Where the tiles go (`vox_core::call_layout::Arrangement`), by their keys: [`OWN_TILE`], a participant's session, a
/// shared screen's `screen:` and its sharer's session.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CallArrangement {
    /// Nobody else is in the call: one's own tile alone, unless hidden.
    Waiting { own: Option<String> },
    /// One other filling the stage, one's own small in a corner.
    Solo { other: String, own: Option<String> },
    /// A page of the grid, `across` tiles to a line: `page` of `pages`, from 0, laid out for `cells` tiles (a later
    /// page's keep the first page's size, from its upper left).
    Grid { tiles: Vec<String>, across: u32, page: u32, pages: u32, cells: u32 },
    /// One tile on the stage, the others in a strip at its side, or below it.
    Stage { stage: String, strip: Vec<String>, below: bool },
}

impl From<Arrangement> for CallArrangement {
    fn from(arrangement: Arrangement) -> Self {
        match arrangement {
            Arrangement::Waiting { own } => CallArrangement::Waiting { own },
            Arrangement::Solo { other, own } => CallArrangement::Solo { other, own },
            Arrangement::Grid { tiles, across, page, pages, cells } => CallArrangement::Grid { tiles, across, page: page as u32, pages: pages as u32, cells: cells as u32 },
            Arrangement::Stage { stage, strip, side } => CallArrangement::Stage { stage, strip, below: side == StripSide::Below },
        }
    }
}

/// The layout the person chose: the grid, or one on the stage and the others in a strip.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallLayout {
    Grid,
    Speaker,
}

/// Where a call's pictures go: Swift's, which draws them. Called from the bridge's threads, never the main one.
#[uniffi::export(with_foreign)]
pub trait CallVideoSink: Send + Sync {
    /// A picture for the tile of `key` (a participant's session, or `screen:` and theirs).
    fn picture(&self, key: String, picture: VideoPicture);
}

/// What the call tells Swift, in its order.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum CallUpdate {
    /// In the call; `over_hpb`: through the High Performance Backend.
    Joined { over_hpb: bool },
    /// Who else is in the call, with their names once known.
    People { people: Vec<CallPerson> },
    /// A connection to someone came up: media flows.
    Connected,
    /// This client started or stopped speaking.
    OwnSpeaking { speaking: bool },
    /// Someone else started or stopped speaking.
    Speaking { session_id: String, speaking: bool },
    /// "You are muted" shows or goes (`vox_core::call_basics::MutedNotice`).
    MutedNotice { shown: bool },
    /// The microphone was muted or unmuted here other than by its button: push to talk, or a moderator.
    Muted { muted: bool },
    /// A moderator muted this client.
    ForceMuted,
    /// The HPB connection dropped; media goes on while it is taken up again.
    Reconnecting,
    Reconnected,
    /// The server's recording of the call changed (on joining too): starting, on, failed or off.
    Recording { recording: CallRecording },
    /// The call is over without this client leaving: why, in words, and its kind for the mini window's line
    /// (`mini_call::mini_line`).
    Ended { words: String, ending: CallEnding },
    /// This client's raised hand's place in the order, from 1 (0 lowered), with its words.
    OwnHand { position: u32, words: String },
    /// A participant's shared screen came (its first picture) or went: its tile's key and its name ("Bob's screen").
    Screen { key: String, name: String, shown: bool },
    /// Others raised their hands (`call_basics::HandToast`): the notice over the controls says `words` ("Bob raised a
    /// hand", grown to "Bob and Carol raised their hands" while it shows), or, with none, goes, as every hand it named
    /// is down again.
    HandToast { words: Option<String> },
    /// Someone sent a reaction: it floats up over the stage with their name ("Someone" while not known), and VoiceOver
    /// hears `spoken` ("Bob reacted with 👍").
    Reaction { name: String, emoji: String, spoken: String },
    /// Talk moves the call to `token`'s (the HPB's `switchto`, as breakout rooms open or close): Swift leaves this one
    /// and joins that one's, with the camera as it was.
    SwitchTo { token: String },
    /// Live transcription was turned on or off for this client (its switch, or the server's answer to it).
    LiveTranscription { on: bool },
    /// A line of live transcription while it is on, as the call window shows it ("Bob: Good morning";
    /// `call_basics::caption`).
    Caption { text: String },
}

/// An item of a tile's menu ([`CallSession::tile_menu`]; `vox_core::call_layout::TileAction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallTileAction {
    PutOnStage,
    BackToLayout,
    HideMyVideo,
    OpenInNewWindow,
    PinForMe,
    Unpin,
}

impl From<TileAction> for CallTileAction {
    fn from(action: TileAction) -> Self {
        match action {
            TileAction::PutOnStage => CallTileAction::PutOnStage,
            TileAction::BackToLayout => CallTileAction::BackToLayout,
            TileAction::HideMyVideo => CallTileAction::HideMyVideo,
            TileAction::OpenInNewWindow => CallTileAction::OpenInNewWindow,
            TileAction::PinForMe => CallTileAction::PinForMe,
            TileAction::Unpin => CallTileAction::Unpin,
        }
    }
}

/// A tile's menu item: what it does and its words.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallTileItem {
    pub action: CallTileAction,
    pub label: String,
}

/// The server's recording of the call, as the call window shows it (`vox_core::call_basics::Recording`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum CallRecording {
    #[default]
    Off,
    Starting,
    On,
    Failed,
}

impl From<Recording> for CallRecording {
    fn from(recording: Recording) -> Self {
        match recording {
            Recording::Off => CallRecording::Off,
            Recording::Starting => CallRecording::Starting,
            Recording::On => CallRecording::On,
            Recording::Failed => CallRecording::Failed,
        }
    }
}

impl From<CallRecording> for Recording {
    fn from(recording: CallRecording) -> Self {
        match recording {
            CallRecording::Off => Recording::Off,
            CallRecording::Starting => Recording::Starting,
            CallRecording::On => Recording::On,
            CallRecording::Failed => Recording::Failed,
        }
    }
}

/// The recording's mark in the call window: its words ("Recording", "Recording Soon", "Recording Failed"; empty while
/// off) and its tooltip.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RecordingMark {
    pub label: String,
    pub tooltip: String,
    /// The mini window's badge shows: while it records or is about to.
    pub badge: bool,
}

#[uniffi::export]
pub fn recording_mark(recording: CallRecording) -> RecordingMark {
    let recording = Recording::from(recording);
    RecordingMark { label: recording.label().to_string(), tooltip: recording.tooltip().to_string(), badge: recording.badge() }
}

/// What VoiceOver hears as the recording changes, if anything (`call_basics::Recording::announcement`).
#[uniffi::export]
pub fn recording_announcement(before: CallRecording, now: CallRecording) -> Option<String> {
    Recording::announcement(before.into(), now.into()).map(str::to_string)
}

/// How a call ended without this client leaving (`vox_core::mini_call::Ending`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallEnding {
    /// A moderator ended it for everyone.
    ForEveryone,
    /// The connection to it was lost.
    Lost,
    /// It ended.
    Ended,
    /// Another call took its place here: nothing to say.
    Replaced,
}

impl CallEnding {
    fn from_reason(reason: &str) -> Self {
        match vox_core::mini_call::Ending::from_reason(reason, None) {
            vox_core::mini_call::Ending::ForEveryone(_) => CallEnding::ForEveryone,
            vox_core::mini_call::Ending::Lost => CallEnding::Lost,
            vox_core::mini_call::Ending::Ended => CallEnding::Ended,
        }
    }
}

/// Where a call's updates go: Swift's, which takes each to the main actor in order.
#[uniffi::export(with_foreign)]
pub trait CallListener: Send + Sync {
    fn event(&self, update: CallUpdate);
}

/// Counters for the log and the checks: packets each way and the levels of what was sent and played, and the video's
/// frames and packets each way, its pictures' sizes and its codecs.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CallStatistics {
    pub packets_sent: u64,
    /// Packets received from each participant, by session.
    pub packets_received: HashMap<String, u64>,
    /// The last microphone frame's level as it went to the call, dBFS (before processing).
    pub microphone_dbfs: f32,
    /// The last frame the speakers were given, dBFS.
    pub speakers_dbfs: f32,
    /// Video frames that went out (camera and screen) and their RTP packets, on every connection together.
    pub video_frames_sent: u64,
    pub video_packets_sent: u64,
    /// The pictures pushed by Swift: the camera's and the screen's, and the last one's size ("640x360").
    pub camera_pictures: u64,
    pub screen_pictures: u64,
    pub sent_size: String,
    /// Video packets received from each participant, by session; pictures decoded, and the last one's size, by tile.
    pub video_packets_received: HashMap<String, u64>,
    pub pictures_received: HashMap<String, u64>,
    pub received_sizes: HashMap<String, String>,
    /// The codecs: the call's offer, and each stream's codec with its encoder or decoder ("sending VP8 to ... encoded
    /// by libvpx (software)").
    pub video_lines: Vec<String>,
}

/// Whether macOS's voice processing should run for a call, by Settings' Noise Suppression: for the system's choice
/// and for RNNoise after it; WebRTC's and Off are the app's own processing, with AEC3 for the echo.
pub fn wants_voice_processing(choice: Noise) -> bool {
    matches!(choice, Noise::System | Noise::RnNoise)
}

/// The microphone's processing for Settings' choice, with `voice_processing` saying whether macOS's runs. The echo is
/// cancelled once, always: by macOS while its voice processing runs, else by AEC3. Noise is suppressed once:
/// - **macOS** (the default): the system's alone; where it will not start, RNNoise after AEC3.
/// - **RNNoise:** RNNoise after the system's (Wide Spectrum leaves the noise to it).
/// - **WebRTC's:** Linux's chain, AEC3 then RNNoise, with the system's off.
/// - **Off:** AEC3 alone, the system's off, as it suppresses noise too.
pub fn processing(choice: Noise, voice_processing: bool) -> Processing {
    let echo_cancellation = if voice_processing { EchoCancellation::Platform } else { EchoCancellation::Aec3 };
    let noise_suppression = match choice {
        Noise::System => !voice_processing,
        Noise::RnNoise | Noise::WebRtc => true,
        Noise::Off => false,
    };
    Processing { echo_cancellation, noise_suppression }
}

/// The log's line for the processing a call runs, which says which echo canceller it is.
fn processing_line(processing: Processing, chain: &str, aec3_built_in: bool) -> String {
    let canceller = match processing.echo_cancellation {
        EchoCancellation::Platform => "macOS's voice processing",
        EchoCancellation::Aec3 if aec3_built_in => "AEC3",
        EchoCancellation::Aec3 => "none (AEC3 is not built in)",
        EchoCancellation::Off => "none",
    };
    format!("audio: echo cancellation {canceller}; the microphone goes through {chain}")
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The call resumed ([`Account::resume_call`]), and the one put on hold in its place, if any.
#[derive(Debug, Clone, uniffi::Record)]
pub struct ResumedCall {
    pub generation: u64,
    pub token: String,
    pub held: Option<u64>,
}

/// The call on hold ([`Account::held_call`]): "On hold: Design review" for the current call's window, and "On Hold"
/// for its own.
#[derive(Debug, Clone, uniffi::Record)]
pub struct HeldCall {
    pub token: String,
    pub generation: u64,
    pub line: String,
    pub subtitle: String,
}

/// The call this client runs, shared by the account (which hangs it up) and its session object.
#[derive(Default)]
pub(crate) struct CallsShared {
    running: Mutex<Option<Arc<Running>>>,
    /// The call on hold (call waiting's Hold & Answer): still connected, muted ([`vox_call::call::Call::set_held`]).
    held: Mutex<Option<Arc<Running>>>,
    /// Breakout rooms opening and closing, read off each list ([`Account::breakout_call_move`]).
    follower: Mutex<Follower>,
}

impl CallsShared {
    fn take(&self, generation: Generation) -> Option<Arc<Running>> {
        let mut running = locked(&self.running);
        if running.as_ref().is_some_and(|call| call.generation == generation) {
            running.take()
        } else {
            None
        }
    }

    fn take_any(&self) -> Option<Arc<Running>> {
        locked(&self.running).take()
    }

    fn take_held(&self, generation: Generation) -> Option<Arc<Running>> {
        let mut held = locked(&self.held);
        if held.as_ref().is_some_and(|call| call.generation == generation) {
            held.take()
        } else {
            None
        }
    }

    /// The list says this client's call of `generation` is over (a moderator ended it, which the internal signaling
    /// does not tell): its media stops and Swift hears it ended.
    pub(crate) fn over(&self, generation: Generation) {
        if let Some(running) = self.take(generation) {
            // A breakout room's call is over as its lobby comes on with the rooms closing; the same list may show the
            // close, and the call go back to the parent (`Follower::ended`).
            locked(&self.follower).ended(&running.token);
            running.stop();
            running.listener.event(CallUpdate::Ended { words: tr("The call has ended").to_string(), ending: CallEnding::Ended });
        }
    }
}

/// A call that runs.
struct Running {
    generation: Generation,
    token: String,
    call: Arc<Call>,
    /// The call's own Nextcloud session, to leave with.
    client: Client,
    listener: Arc<dyn CallListener>,
    video_sink: Arc<dyn CallVideoSink>,
    /// Where the conversation's layout is kept (`AccountFiles::call_layout`), by account and conversation.
    files: vox_core::files::AccountFiles,
    account_key: String,
    stopped: AtomicBool,
    started: Instant,
    state: Mutex<RunState>,
    /// The levels of the last frames each way, in hundredths of a dB.
    microphone_level: AtomicI32,
    speakers_level: AtomicI32,
    /// The pictures Swift pushed, the camera's and the screen's.
    camera_pictures: AtomicU64,
    screen_pictures: AtomicU64,
}

#[derive(Default)]
struct RunState {
    muted: bool,
    muted_notice: MutedNotice,
    push_to_talk: PushToTalk,
    /// Names by `s:<session>` and `u:<user>`, from the conversation's participants.
    names: HashMap<String, String>,
    names_asked: Option<Instant>,
    people: Vec<Participant>,
    /// Who speaks, by tile key ([`OWN_TILE`] or a session), and when each last started, for the layout.
    speaking: HashMap<String, (bool, Option<u64>)>,
    /// The raised hands in their order, by tile key, one's own included.
    hands: RaisedHands,
    /// Others' hands said ("Bob raised a hand"), from the join on; and whether its notice was told to show.
    hand_toast: Option<HandToast>,
    hand_toast_shown: bool,
    /// This client's session in the call, left out of the hands said.
    own_session: String,
    /// The participants' shared screens shown, in the order they came: their tile keys and names.
    screens: Vec<(String, String)>,
    layout: LayoutState,
    /// The grid's pages at the last arrangement, for turning them.
    pages: usize,
    /// The last arrangement, for a tile's menu.
    arranged: Option<Arrangement>,
    /// Live transcription is on for this client: its lines go to Swift.
    transcription: bool,
    /// When each tile was last given a picture, how many it got and the last one's size.
    last_picture: HashMap<String, Instant>,
    pictures: HashMap<String, u64>,
    sizes: HashMap<String, String>,
    sent_size: String,
    /// The video's lines for the log and the statistics, each once and again on a change, by what it is about.
    video_lines: Vec<(String, String)>,
}

impl Running {
    fn now_ms(&self) -> u64 {
        self.started.elapsed().as_millis() as u64
    }

    fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
    }

    fn muted_notice(&self, change: Option<bool>) {
        if let Some(shown) = change {
            self.listener.event(CallUpdate::MutedNotice { shown });
        }
    }

    fn set_muted(&self, muted: bool) {
        self.call.set_muted(muted);
        let change = {
            let mut state = locked(&self.state);
            state.muted = muted;
            state.muted_notice.muted(muted, self.now_ms())
        };
        self.muted_notice(change);
    }

    fn name(names: &HashMap<String, String>, participant: &Participant) -> String {
        names
            .get(&format!("s:{}", participant.session_id))
            .or_else(|| names.get(&format!("u:{}", participant.user_id)).filter(|_| !participant.user_id.is_empty()))
            .cloned()
            .or_else(|| participant.state.nick.clone().filter(|nick| !nick.is_empty()))
            .unwrap_or_else(|| if participant.user_id.is_empty() { tr("Guest").to_string() } else { participant.user_id.clone() })
    }

    /// The video's line in the log every 10 seconds: what went out, and what came in from each participant.
    fn video_summary(&self, stats: &CallStatistics) -> String {
        let mut each: Vec<String> = stats
            .pictures_received
            .iter()
            .map(|(tile, pictures)| {
                let session = tile.strip_prefix("screen:").unwrap_or(tile);
                let what = if tile.starts_with("screen:") { " (screen)" } else { "" };
                let size = stats.received_sizes.get(tile).map(String::as_str).unwrap_or("?");
                let packets = stats.video_packets_received.get(session).copied().unwrap_or(0);
                format!("{}{what} {pictures} pictures at {size}, {packets} packets", self.who(session))
            })
            .collect();
        each.sort();
        let received = if each.is_empty() { "nothing".to_string() } else { each.join("; ") };
        format!(
            "video: sent {} frames in {} packets (camera {} pictures at {}, screen {}); received {received}",
            stats.video_frames_sent,
            stats.video_packets_sent,
            stats.camera_pictures,
            if stats.sent_size.is_empty() { "-" } else { &stats.sent_size },
            stats.screen_pictures
        )
    }

    /// The packets received from each participant for the log, by name ("Alice 512, Bob 498"), or "none".
    fn received_by_name(&self, received: &HashMap<String, u64>) -> String {
        let state = locked(&self.state);
        let mut each: Vec<String> = received
            .iter()
            .map(|(session, packets)| {
                let name = state
                    .people
                    .iter()
                    .find(|participant| &participant.session_id == session)
                    .map(|participant| Self::name(&state.names, participant))
                    .unwrap_or_else(|| session.chars().take(8).collect());
                format!("{name} {packets}")
            })
            .collect();
        each.sort();
        if each.is_empty() { "none".to_string() } else { each.join(", ") }
    }

    /// A raised hand's place and words, or `(0, "")` while lowered.
    fn hand(hands: &RaisedHands, key: &str) -> (u32, String) {
        hands.position(key).map_or((0, String::new()), |(position, count)| (position as u32, call_basics::hand_tooltip(position, count)))
    }

    /// Others' hands as `people` tell them now, for the notice (`HandToast`): `Some(Some(words))` when it shows or
    /// grows, `Some(None)` when every hand it named is down while it was told to show, `None` for no change.
    fn say_hands(state: &mut RunState, people: &[Participant], now_ms: i64) -> Option<Option<String>> {
        let others: Vec<(String, String, Option<i64>)> = people
            .iter()
            .filter(|person| person.state.hand_raised && person.session_id != state.own_session)
            .map(|person| (person.session_id.clone(), Self::name(&state.names, person), person.state.hand_raised_at))
            .collect();
        let raised: Vec<(&str, &str, Option<i64>)> = others.iter().map(|(key, name, at)| (key.as_str(), name.as_str(), *at)).collect();
        let toast = state.hand_toast.get_or_insert_with(|| HandToast::new(now_ms));
        if let Some(words) = toast.update(&raised, now_ms) {
            state.hand_toast_shown = true;
            return Some(Some(words));
        }
        if state.hand_toast_shown && toast.all_lowered() {
            state.hand_toast_shown = false;
            return Some(None);
        }
        None
    }

    /// Tells who is in the call; asks the conversation's participants for names not known yet, at most every five
    /// seconds.
    fn tell_people(self: &Arc<Self>) {
        let (people, own_hand, ask, renamed) = {
            let mut state = locked(&self.state);
            let unknown = state.people.iter().any(|participant| {
                !state.names.contains_key(&format!("s:{}", participant.session_id)) && !state.names.contains_key(&format!("u:{}", participant.user_id))
            });
            let ask = unknown && state.names_asked.is_none_or(|asked| asked.elapsed() >= Duration::from_secs(5));
            if ask {
                state.names_asked = Some(Instant::now());
            }
            let people = state
                .people
                .iter()
                .map(|participant| {
                    let (hand, hand_words) = Self::hand(&state.hands, &participant.session_id);
                    CallPerson {
                        session_id: participant.session_id.clone(),
                        user_id: participant.user_id.clone(),
                        name: Self::name(&state.names, participant),
                        microphone_on: participant.microphone_on(),
                        camera_on: participant.camera_on(),
                        hand,
                        hand_words,
                    }
                })
                .collect();
            // A screen named before its sharer's name was known takes it now.
            let mut renamed = Vec::new();
            let names: Vec<(String, String)> = state
                .screens
                .iter()
                .filter_map(|(key, name)| {
                    let owner = state.people.iter().find(|participant| key.strip_prefix("screen:") == Some(participant.session_id.as_str()))?;
                    let now = vox_core::mini_call::screen_name(&Self::name(&state.names, owner));
                    (now != *name).then(|| (key.clone(), now))
                })
                .collect();
            for (key, name) in names {
                if let Some(screen) = state.screens.iter_mut().find(|(known, _)| *known == key) {
                    screen.1 = name.clone();
                }
                renamed.push((key, name));
            }
            (people, Self::hand(&state.hands, OWN_TILE), ask, renamed)
        };
        self.listener.event(CallUpdate::People { people });
        for (key, name) in renamed {
            self.listener.event(CallUpdate::Screen { key, name, shown: true });
        }
        self.listener.event(CallUpdate::OwnHand { position: own_hand.0, words: own_hand.1 });
        if ask {
            let this = self.clone();
            runtime().spawn(async move {
                let Ok(participants) = this.client.participants(&this.token, false).await else { return };
                {
                    let mut state = locked(&this.state);
                    for participant in participants.iter().filter(|participant| !participant.display_name.is_empty()) {
                        for session in &participant.session_ids {
                            state.names.insert(format!("s:{session}"), participant.display_name.clone());
                        }
                        if participant.actor_type == "users" {
                            state.names.insert(format!("u:{}", participant.actor_id), participant.display_name.clone());
                        }
                    }
                }
                if !this.stopped.load(Ordering::Relaxed) {
                    this.tell_people();
                }
            });
        }
    }

    /// One of the call's events, for Swift and the core's rules. False once the call is over.
    fn on_event(self: &Arc<Self>, event: CallEvent, driver: &AccountDriver) -> bool {
        match event {
            CallEvent::Joined { session_id, mode } => {
                {
                    // Hands up before this join (or this reconnection) are not said.
                    let mut state = locked(&self.state);
                    state.own_session = session_id;
                    state.hand_toast = Some(HandToast::new(wall_ms()));
                }
                self.listener.event(CallUpdate::Joined { over_hpb: mode == Mode::MediaServer || self.call.over_hpb() });
            }
            CallEvent::Participants(people) => {
                let (gone, toast) = {
                    let mut state = locked(&self.state);
                    let now = wall_ms();
                    let raised: Vec<(String, Option<i64>)> = people.iter().filter(|person| person.state.hand_raised).map(|person| (person.session_id.clone(), person.state.hand_raised_at)).collect();
                    state.hands.sync(raised.iter().map(|(key, at)| (key.as_str(), *at)), |key| key == OWN_TILE, now);
                    let toast = Self::say_hands(&mut state, &people, now);
                    // A screen whose sharer left goes with them.
                    let (kept, gone): (Vec<_>, Vec<_>) = std::mem::take(&mut state.screens).into_iter().partition(|(key, _)| people.iter().any(|person| key.strip_prefix("screen:") == Some(person.session_id.as_str())));
                    state.screens = kept;
                    state.people = people;
                    (gone, toast)
                };
                for (key, name) in gone {
                    self.listener.event(CallUpdate::Screen { key, name, shown: false });
                }
                self.tell_people();
                if let Some(words) = toast {
                    self.listener.event(CallUpdate::HandToast { words });
                }
            }
            CallEvent::Connected(key) => {
                log::info!("call: connected to a participant ({})", key.room_type);
                self.listener.event(CallUpdate::Connected);
            }
            CallEvent::Speaking(speaking) => {
                self.spoke(OWN_TILE, speaking);
                self.listener.event(CallUpdate::OwnSpeaking { speaking });
            }
            CallEvent::SpeakingWhileMuted(heard) => {
                let change = locked(&self.state).muted_notice.speech(heard, self.now_ms());
                self.muted_notice(change);
            }
            CallEvent::RemoteSpeaking { session_id, speaking } => {
                self.spoke(&session_id, speaking);
                self.listener.event(CallUpdate::Speaking { session_id, speaking });
            }
            CallEvent::ForceMuted => {
                self.set_muted(true);
                self.listener.event(CallUpdate::ForceMuted);
                self.listener.event(CallUpdate::Muted { muted: true });
            }
            CallEvent::Reconnecting => self.listener.event(CallUpdate::Reconnecting),
            CallEvent::Reconnected { resumed } => {
                log::info!("call: the HPB connection is back, resumed {resumed}");
                self.listener.event(CallUpdate::Reconnected);
            }
            CallEvent::Recording { status } => self.listener.event(CallUpdate::Recording { recording: Recording::from_status(status).into() }),
            CallEvent::Warning(warning) => log::warn!("call: {}", vox_core::failure::redact(&warning)),
            CallEvent::Ended { reason } => {
                log::info!("call: ended without leaving: {}", vox_core::failure::redact(&reason));
                driver.calls(|controls| controls.ended(self.generation));
                // On hold, the others ended it: nothing is held any more.
                driver.held_over(self.generation);
                if !self.stopped.swap(true, Ordering::Relaxed) {
                    self.listener.event(CallUpdate::Ended { words: core_calls::ended_words(&reason).to_string(), ending: CallEnding::from_reason(&reason) });
                }
                return false;
            }
            CallEvent::VideoFrame { key, frame } => self.picture(&key, frame),
            CallEvent::Closed(key) if key.room_type == talk_api::signaling::ROOM_SCREEN => {
                let tile = format!("screen:{}", key.session);
                let gone = {
                    let mut state = locked(&self.state);
                    let gone = state.screens.iter().position(|(known, _)| *known == tile).map(|index| state.screens.remove(index));
                    state.last_picture.remove(&tile);
                    gone
                };
                if let Some((key, name)) = gone {
                    self.listener.event(CallUpdate::Screen { key, name, shown: false });
                }
            }
            CallEvent::VideoCodecs(plan) => {
                let names = |codecs: &[vox_call::codecs::VideoCodec]| codecs.iter().map(|codec| codec.name()).collect::<Vec<_>>().join(", ");
                self.video_line("offered", format!("offered: sending {}; receiving {}; through the HPB {}", names(&plan.send), names(&plan.receive), names(&plan.publish)));
            }
            CallEvent::VideoStream { key, sending, codec, coder, hardware } => {
                let rung = if hardware { "hardware" } else { "software" };
                let (what, line) = if sending {
                    (format!("{} {} sending", key.session, key.room_type), format!("sending {codec} to {} ({}), encoded by {coder} ({rung})", self.who(&key.session), key.room_type))
                } else {
                    (format!("{} {} receiving", key.session, key.room_type), format!("receiving {codec} from {} ({}), decoded by {coder} ({rung})", self.who(&key.session), key.room_type))
                };
                self.video_line(&what, line);
            }
            CallEvent::Reaction { from, emoji } => {
                let name = {
                    let state = locked(&self.state);
                    // Translators: a participant whose name is not known yet, in a call.
                    state.people.iter().find(|participant| participant.session_id == from).map(|participant| Self::name(&state.names, participant)).unwrap_or_else(|| tr("Someone").to_string())
                };
                let spoken = call_basics::reaction_spoken(&name, &emoji);
                self.listener.event(CallUpdate::Reaction { name, emoji, spoken });
            }
            CallEvent::SwitchTo { token } => {
                log::info!("call: Talk moves the call to another conversation's (breakout rooms)");
                self.listener.event(CallUpdate::SwitchTo { token });
            }
            CallEvent::LiveTranscription(on) => {
                locked(&self.state).transcription = on;
                self.listener.event(CallUpdate::LiveTranscription { on });
            }
            CallEvent::Transcript { speaker, text, .. } => {
                let caption = {
                    let state = locked(&self.state);
                    let name = state.people.iter().find(|participant| participant.session_id == speaker).map(|participant| Self::name(&state.names, participant));
                    let own = name.is_none() && state.own_session == speaker;
                    state.transcription.then(|| call_basics::caption(name.as_deref(), own, &text))
                };
                if let Some(text) = caption {
                    self.listener.event(CallUpdate::Caption { text });
                }
            }
            // Typing in the chat is not shown in a call (the chat beside it shows it).
            other => log::debug!("call: not shown on the Mac: {other:?}"),
        }
        true
    }

    async fn statistics(&self) -> CallStatistics {
        let stats = self.call.stats().await;
        let state = locked(&self.state);
        CallStatistics {
            packets_sent: stats.audio_packets_sent,
            packets_received: stats.audio_packets_received,
            microphone_dbfs: self.microphone_level.load(Ordering::Relaxed) as f32 / 100.0,
            speakers_dbfs: self.speakers_level.load(Ordering::Relaxed) as f32 / 100.0,
            video_frames_sent: stats.video_frames_sent,
            video_packets_sent: stats.video_packets_sent,
            camera_pictures: self.camera_pictures.load(Ordering::Relaxed),
            screen_pictures: self.screen_pictures.load(Ordering::Relaxed),
            sent_size: state.sent_size.clone(),
            video_packets_received: stats.video_packets_received,
            pictures_received: state.pictures.clone(),
            received_sizes: state.sizes.clone(),
            video_lines: state.video_lines.iter().map(|(_, line)| line.clone()).collect(),
        }
    }

    /// A participant's name for the log, by session ("Alice"), or the session's start where not known yet.
    fn who(&self, session: &str) -> String {
        let state = locked(&self.state);
        state.people.iter().find(|participant| participant.session_id == session).map(|participant| Self::name(&state.names, participant)).unwrap_or_else(|| session.chars().take(8).collect())
    }

    /// A video line for the log, once, and again when what it is about changes (a fallback to another codec).
    fn video_line(&self, what: &str, line: String) {
        let mut state = locked(&self.state);
        match state.video_lines.iter_mut().find(|(known, _)| known == what) {
            Some((_, known)) if *known == line => return,
            Some((_, known)) => known.clone_from(&line),
            None => state.video_lines.push((what.to_string(), line.clone())),
        }
        drop(state);
        log::info!("video: {line}");
    }

    /// A tile started or stopped speaking, for the layout's speaker and its grid's first page.
    fn spoke(&self, key: &str, speaking: bool) {
        let now = self.now_ms();
        let mut state = locked(&self.state);
        let entry = state.speaking.entry(key.to_string()).or_insert((false, None));
        if speaking && !entry.0 {
            entry.1 = Some(now);
        }
        entry.0 = speaking;
    }

    /// A participant's picture: to Swift's sink at most [`PICTURES_A_SECOND`] a second a tile, counted, and a shared
    /// screen's first one says the screen came.
    fn picture(&self, key: &PeerKey, frame: vox_call::video::Picture) {
        let vox_call::video::Picture::I420(frame) = frame else { return };
        let screen = key.room_type == talk_api::signaling::ROOM_SCREEN;
        let tile = if screen { format!("screen:{}", key.session) } else { key.session.clone() };
        let now = Instant::now();
        let (due, came) = {
            let mut state = locked(&self.state);
            *state.pictures.entry(tile.clone()).or_default() += 1;
            let size = format!("{}x{}", frame.width, frame.height);
            if state.sizes.get(&tile) != Some(&size) {
                state.sizes.insert(tile.clone(), size);
            }
            // A session no longer in the call: what still arrives from it (late, from a queue on the way) shows
            // nothing, and does not bring its screen back.
            if !state.people.iter().any(|participant| participant.session_id == key.session) {
                return;
            }
            let due = state.last_picture.get(&tile).is_none_or(|last| now.duration_since(*last) >= Duration::from_millis(1000 / PICTURES_A_SECOND));
            if due {
                state.last_picture.insert(tile.clone(), now);
            }
            let came = (screen && !state.screens.iter().any(|(known, _)| *known == tile)).then(|| {
                let owner = state.people.iter().find(|participant| participant.session_id == key.session).map(|participant| Self::name(&state.names, participant)).unwrap_or_default();
                let name = vox_core::mini_call::screen_name(&owner);
                state.screens.push((tile.clone(), name.clone()));
                name
            });
            (due, came)
        };
        if let Some(name) = came {
            self.listener.event(CallUpdate::Screen { key: tile.clone(), name, shown: true });
        }
        if due {
            self.video_sink.picture(tile, VideoPicture { width: frame.width, height: frame.height, data: frame.data });
        }
    }

    /// The tiles as the layout takes them: one's own, the others in the order they came, then the shares.
    fn tiles(state: &RunState, own_camera_on: bool) -> Vec<Tile> {
        let speaking = |key: &str| state.speaking.get(key).copied().unwrap_or((false, None));
        let own = speaking(OWN_TILE);
        std::iter::once(Tile { key: OWN_TILE.to_string(), kind: TileKind::Own, camera_on: own_camera_on, speaking: own.0 && !state.muted, last_spoke_ms: own.1 })
            .chain(state.people.iter().map(|participant| {
                let (now, last) = speaking(&participant.session_id);
                Tile { key: participant.session_id.clone(), kind: TileKind::Person, camera_on: participant.camera_on(), speaking: now, last_spoke_ms: last }
            }))
            .chain(state.screens.iter().map(|(key, _)| Tile::new(key, TileKind::Screen)))
            .collect()
    }
}

/// Milliseconds since the epoch, the raised hands' clock (Talk's `raiseHand` `timestamp`).
fn wall_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as i64).unwrap_or(0)
}

/// Tells the server this client left the call, over the call's own session, within the core's deadline; kept until
/// the server confirms, so an unconfirmed leave is told again at the next refresh (`AccountDriver::leaving`).
fn leave_on_server(driver: &AccountDriver, listener: &Arc<dyn AccountListener>, running: &Running) {
    // The leave goes on its own; only Quit waits for it.
    drop(leave_on_server_for(driver, listener, running, IntentTicket::person()));
}

/// [`leave_on_server`] with the leave's ticket (the person's, or `LEAVE_ON_QUIT` at Quit): the task that sends it and
/// takes its answer, which Quit waits for.
fn leave_on_server_for(driver: &AccountDriver, listener: &Arc<dyn AccountListener>, running: &Running, ticket: IntentTicket) -> tokio::task::JoinHandle<()> {
    let (generation, token, call, client) = (running.generation, running.token.clone(), running.call.clone(), running.client.clone());
    driver.leaving(generation, &token, client.clone(), call.over_hpb());
    let session = call.nextcloud_session();
    driver.calls(|controls| controls.left_behind(generation, session));
    // The call's own leave is the one sent (Talk posts "left the call" for each); its answer confirms it.
    let answer = call.leave_answered(&ticket);
    let (driver, listener) = (driver.clone(), listener.clone());
    runtime().spawn(async move {
        let outcome = AccountDriver::leave_through_call(&ticket, &client, &token, answer).await;
        drop(call);
        log::info!("call: the leave was answered, confirmed {}", outcome.is_ok());
        if let Some(notice) = driver.leave_answered(generation, outcome) {
            listener.event(AccountEvent::CallNotice { text: notice.to_string() });
        }
    })
}

/// A running call, as Swift holds it: the audio's two edges and the controls.
#[derive(uniffi::Object)]
pub struct CallSession {
    running: Arc<Running>,
}

#[uniffi::export]
impl CallSession {
    /// One 10 ms microphone frame, 480 samples at 48 kHz, mono. From Swift's audio thread of its own (not a
    /// render callback): it waits for the encoder, a fraction of a millisecond.
    pub fn push_microphone(&self, frame: Vec<f32>) {
        if self.running.stopped.load(Ordering::Relaxed) || frame.len() != vox_call::audio::FRAME {
            return;
        }
        let level = vox_call::audio::level_dbfs(&frame);
        self.running.microphone_level.store((level * 100.0) as i32, Ordering::Relaxed);
        let call = self.running.call.clone();
        if let Err(error) = runtime().block_on(async move { call.push_microphone(&frame).await }) {
            log::warn!("call: a microphone frame was not sent: {error}");
        }
    }

    /// The next 10 ms for the speakers, everyone mixed: 480 samples at 48 kHz, mono; silence when nothing is ready.
    pub fn pull_speaker(&self) -> Vec<f32> {
        if self.running.stopped.load(Ordering::Relaxed) {
            return vec![0.0; vox_call::audio::FRAME];
        }
        let call = self.running.call.clone();
        let frame = runtime().block_on(async move { call.pull_speaker().await });
        let level = vox_call::audio::level_dbfs(&frame);
        self.running.speakers_level.store((level * 100.0) as i32, Ordering::Relaxed);
        frame
    }

    /// Mutes or unmutes the microphone (its button, ⇧⌘M), and tells the others.
    pub fn set_muted(&self, muted: bool) {
        self.running.set_muted(muted);
    }

    pub fn is_muted(&self) -> bool {
        locked(&self.running.state).muted
    }

    /// The system heard speech start or stop while muted (voice processing's muted speech activity, where the app's
    /// own reading of the microphone hears silence).
    pub fn muted_speech(&self, speaking: bool) {
        let change = locked(&self.running.state).muted_notice.speech(speaking, self.running.now_ms());
        self.running.muted_notice(change);
    }

    /// The person closed "You are muted" (or pressed its Unmute, which unmutes too).
    pub fn dismiss_muted_notice(&self) {
        let change = locked(&self.running.state).muted_notice.dismissed(self.running.now_ms());
        self.running.muted_notice(change);
    }

    /// Push to talk's key went down (Space in the call window): a muted microphone is on while it is held.
    pub fn talk_pressed(&self) {
        let unmute = {
            let mut state = locked(&self.running.state);
            let muted = state.muted;
            state.push_to_talk.press(muted)
        };
        if unmute {
            self.running.set_muted(false);
            self.running.listener.event(CallUpdate::Muted { muted: false });
        }
    }

    /// Push to talk's key came up, or the window lost the focus: muted again where the key had unmuted it.
    pub fn talk_released(&self) {
        let mute = locked(&self.running.state).push_to_talk.release();
        if mute {
            self.running.set_muted(true);
            self.running.listener.event(CallUpdate::Muted { muted: true });
        }
    }

    /// macOS's voice processing started or stopped on the call's engine (a device change restarts it): the
    /// processing follows from the next frame.
    pub fn voice_processing_changed(&self, account: Arc<Account>, voice_processing: bool) {
        let choice = Noise::parse(&account.settings.get().noise_suppression);
        let chosen = processing(choice, voice_processing);
        let call = self.running.call.clone();
        let chain = runtime().block_on(async move {
            call.set_processing(chosen).await;
            call.audio_chain().await
        });
        log::info!("{}", processing_line(chosen, &chain, vox_call::audio::APM_BUILT_IN));
    }

    /// Packets and levels each way, and the video's frames, packets, sizes and codecs, for the log and the checks.
    pub async fn statistics(&self) -> CallStatistics {
        let running = self.running.clone();
        cancellable(None, async move { Ok(running.statistics().await) }).await.unwrap_or(CallStatistics {
            packets_sent: 0,
            packets_received: HashMap::new(),
            microphone_dbfs: -96.0,
            speakers_dbfs: -96.0,
            video_frames_sent: 0,
            video_packets_sent: 0,
            camera_pictures: 0,
            screen_pictures: 0,
            sent_size: String::new(),
            video_packets_received: HashMap::new(),
            pictures_received: HashMap::new(),
            received_sizes: HashMap::new(),
            video_lines: Vec::new(),
        })
    }

    /// One picture of the camera (I420), from Swift's capture queue at the camera's pace: encoded and sent while the
    /// camera is on (its encoder takes a fraction of the frame's time). Dropped while it is off.
    pub fn push_camera(&self, picture: VideoPicture) {
        self.push_video(picture, false);
    }

    /// One picture of the shared screen (I420), while sharing ([`CallSession::set_screen_share`]).
    pub fn push_screen(&self, picture: VideoPicture) {
        self.push_video(picture, true);
    }

    /// Turns the camera on or off and tells the others; its pictures go only while it is on.
    pub fn set_camera(&self, on: bool) {
        log::info!("call: camera {}", if on { "on" } else { "off" });
        self.running.call.set_camera(on);
    }

    /// Starts or stops sharing the screen: a stream of its own to everyone (ARCHITECTURE.md, "Calls").
    pub fn set_screen_share(&self, on: bool) {
        log::info!("call: screen sharing {}", if on { "starts" } else { "stops" });
        self.running.call.set_screen_share(on);
    }

    /// Raises or lowers this client's hand: everyone is told, and its place in the order comes back as
    /// [`CallUpdate::OwnHand`].
    pub fn raise_hand(&self, raised: bool) {
        self.running.call.raise_hand(raised);
        locked(&self.running.state).hands.set(OWN_TILE, raised, None, wall_ms());
        self.running.tell_people();
    }

    /// Sends a reaction (one of [`CallPlan::reactions`]) to everyone in the call; Swift floats it up as "You" at once.
    pub fn send_reaction(&self, emoji: String) {
        self.running.call.send_reaction(&emoji);
    }

    /// Where the tiles go now, on a stage of `width` by `height` points (`narrow`: one tile to a line), with one's own
    /// camera on or off (`vox_core::call_layout::LayoutState::arrange`).
    pub fn arrange(&self, width: f64, height: f64, narrow: bool, own_camera_on: bool) -> CallArrangement {
        let now = self.running.now_ms();
        let mut state = locked(&self.running.state);
        let tiles = Running::tiles(&state, own_camera_on);
        let arrangement = state.layout.arrange(&tiles, now, width, height, narrow);
        state.pages = match &arrangement {
            Arrangement::Grid { pages, .. } => *pages,
            _ => 1,
        };
        state.arranged = Some(arrangement.clone());
        arrangement.into()
    }

    /// The grid's next (`forward`) or previous page (its pager's buttons, Page Down and Page Up): whether there is
    /// one; the window arranges again.
    pub fn turn_page(&self, forward: bool) -> bool {
        let mut state = locked(&self.running.state);
        let pages = state.pages;
        state.layout.turn_page(forward, pages)
    }

    /// The one tile of the mini window's stage (`vox_core::call_layout::LayoutState::mini_stage`): a shared screen,
    /// else the pinned person, else the active speaker, else the first of the others; none while nobody else is in
    /// the call. Asked when the tiles change and once a second while the mini window shows, as the active speaker's
    /// hold runs on time.
    pub fn mini_stage(&self, own_camera_on: bool) -> Option<String> {
        let now = self.running.now_ms();
        let mut state = locked(&self.running.state);
        let tiles = Running::tiles(&state, own_camera_on);
        state.layout.mini_stage(&tiles, now)
    }

    /// A tile clicked: onto the stage, or back to the layout when it is there by a click already.
    pub fn click_tile(&self, key: String) {
        locked(&self.running.state).layout.click(&key);
    }

    /// What the tile's menu offers now, in its order (`LayoutState::tile_menu`): Put on Stage or Back to Layout, then
    /// Hide My Video (one's own), Open in New Window (a shared screen), or Pin for Me or Unpin (a person).
    pub fn tile_menu(&self, key: String) -> Vec<CallTileItem> {
        let state = locked(&self.running.state);
        let Some(arranged) = state.arranged.as_ref() else { return Vec::new() };
        let kind = if key == OWN_TILE {
            TileKind::Own
        } else if key.starts_with("screen:") {
            TileKind::Screen
        } else {
            TileKind::Person
        };
        state.layout.tile_menu(arranged, &key, kind).into_iter().map(|action| CallTileItem { action: action.into(), label: action.label().to_string() }).collect()
    }

    /// Pin for Me or Unpin: the person stays on the speaker view's stage and first in the grid, for oneself.
    pub fn toggle_pin(&self, key: String) {
        locked(&self.running.state).layout.toggle_pin(&key);
    }

    /// The tile pinned for oneself, for the pin in its name's pill.
    pub fn pinned(&self) -> Option<String> {
        locked(&self.running.state).layout.pinned().map(str::to_string)
    }

    /// A shared screen opened in a window of its own (`out`), which takes it off the stage, or closed again.
    pub fn pop_out(&self, key: String, out: bool) {
        log::info!("call: a shared screen {} a window of its own", if out { "opens in" } else { "leaves" });
        locked(&self.running.state).layout.pop_out(&key, out);
    }

    /// Hide My Video: one's own tile is not shown, to oneself, for this call.
    pub fn set_hide_own(&self, hidden: bool) {
        locked(&self.running.state).layout.hide_own = hidden;
    }

    pub fn hides_own(&self) -> bool {
        locked(&self.running.state).layout.hide_own
    }

    /// Hide People Without Video, kept for the conversation's next call, as the layout is.
    pub fn set_hide_without_video(&self, hidden: bool) {
        let remembered = {
            let mut state = locked(&self.running.state);
            state.layout.hide_without_video = hidden;
            state.layout.remembered()
        };
        if let Err(error) = self.running.files.save_call_layout(&self.running.account_key, &self.running.token, &remembered) {
            log::warn!("call: the layout was not kept: {error}");
        }
    }

    pub fn hides_without_video(&self) -> bool {
        locked(&self.running.state).layout.hide_without_video
    }

    /// Turns live transcription on or off for this client, where the server offers it ([`CallPlan::live_transcription`]):
    /// [`CallUpdate::LiveTranscription`] says when the server took it, and [`CallUpdate::Caption`]s follow while it is
    /// on. Off, no line goes to Swift from then on.
    pub fn set_live_transcription(&self, on: bool) {
        log::info!("call: live transcription {}", if on { "asked for" } else { "turned off" });
        if !on {
            locked(&self.running.state).transcription = false;
        }
        self.running.call.set_live_transcription(on);
    }

    /// The layout chosen: the grid, or the speaker view.
    /// Grid or Speaker View, kept for the conversation's next call.
    pub fn set_layout(&self, layout: CallLayout) {
        let remembered = {
            let mut state = locked(&self.running.state);
            state.layout.choice = match layout {
                CallLayout::Grid => LayoutChoice::Grid,
                CallLayout::Speaker => LayoutChoice::Speaker,
            };
            state.layout.remembered()
        };
        if let Err(error) = self.running.files.save_call_layout(&self.running.account_key, &self.running.token, &remembered) {
            log::warn!("call: the layout was not kept: {error}");
        }
    }

    pub fn layout(&self) -> CallLayout {
        match locked(&self.running.state).layout.choice {
            LayoutChoice::Grid => CallLayout::Grid,
            LayoutChoice::Speaker => CallLayout::Speaker,
        }
    }

    /// The window is small and out of the way while this client shares (one tile alone), or back.
    pub fn set_compact(&self, compact: bool) {
        locked(&self.running.state).layout.compact = compact;
    }

    /// Records the far end, the microphone and what is sent to WAV files in `folder` for the rest of the call
    /// (`docs/echo-test-plan.md`), a Dev build's `-audioDump`.
    pub fn record_audio(&self, folder: String) -> bool {
        let call = self.running.call.clone();
        match runtime().block_on(async move { call.record_audio(std::path::Path::new(&folder)).await }) {
            Ok(()) => true,
            Err(error) => {
                log::warn!("call: the recording did not start: {error}");
                false
            }
        }
    }

    pub fn generation(&self) -> u64 {
        self.running.generation
    }

    pub fn token(&self) -> String {
        self.running.token.clone()
    }
}

impl CallSession {
    fn push_video(&self, picture: VideoPicture, screen: bool) {
        if self.running.stopped.load(Ordering::Relaxed) {
            return;
        }
        let Ok(frame) = vox_call::video::I420Frame::new(picture.width, picture.height, picture.data) else {
            log::warn!("call: a picture of {}x{} had the wrong size", picture.width, picture.height);
            return;
        };
        let counter = if screen { &self.running.screen_pictures } else { &self.running.camera_pictures };
        counter.fetch_add(1, Ordering::Relaxed);
        if !screen {
            let size = format!("{}x{}", frame.width, frame.height);
            let mut state = locked(&self.running.state);
            if state.sent_size != size {
                state.sent_size = size;
            }
        }
        let call = self.running.call.clone();
        let sent = runtime().block_on(async move { if screen { call.push_screen(&frame).await } else { call.push_camera(&frame).await } });
        if let Err(error) = sent {
            log::warn!("call: a picture was not sent: {error}");
        }
    }
}

/// What the call's window says while this client shares: "Sharing Your Screen" for a whole display, "Sharing
/// Keynote" for an app's window (by the app's name), "Sharing a Window" without one.
/// The button that takes the call on hold back (`vox_core::calls::resume_label`).
#[uniffi::export]
pub fn call_resume_label() -> String {
    core_calls::resume_label().to_string()
}

#[uniffi::export]
pub fn sharing_title(whole_screen: bool, app: Option<String>) -> String {
    if whole_screen { Shared::Screen.title() } else { Shared::Window(app).title() }
}

/// What holds the call window's controls up over video (`call_basics::ControlsHeld`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct CallControlsHeld {
    /// A menu or popover of the controls is open.
    pub menu_open: bool,
    /// The keyboard is in the controls.
    pub keyboard_inside: bool,
    /// VoiceOver runs.
    pub screen_reader: bool,
    /// A line over the controls says something (a camera's problem, "You are muted").
    pub saying: bool,
    /// The pointer rests on the controls.
    pub pointer_on: bool,
}

/// Whether the call window's controls hide now, the hide delay after the pointer last moved, a key or the window
/// coming forward (`call_basics::controls_hide`): only over video, and while nothing holds them up.
#[uniffi::export]
pub fn call_controls_hide(video: bool, held: CallControlsHeld) -> bool {
    let CallControlsHeld { menu_open, keyboard_inside, screen_reader, saying, pointer_on } = held;
    call_basics::controls_hide(video, call_basics::ControlsHeld { menu_open, keyboard_inside, screen_reader, saying, pointer_on })
}

/// Whether the call window's controls float over the stage's foot (`call_basics::controls_float`): over video, unless
/// the grid's pager or a strip of people under the stage would sit under them.
#[uniffi::export]
pub fn call_controls_float(video: bool, pages: bool, strip_below: bool) -> bool {
    call_basics::controls_float(video, pages, strip_below)
}

/// A shared screen's zoom in its window of its own, one step in or out from `now` (the scale shown), with `fit` the
/// scale that fits the window and `zoom` the one chosen (none while fitted): the next zoom, none to fit
/// (`call_basics::zoom_step`).
#[uniffi::export]
pub fn share_zoom_step(now: f64, fit: f64, zoom: Option<f64>, inwards: bool) -> Option<f64> {
    call_basics::zoom_step(now, fit, zoom, inwards)
}

/// What a shared screen's zoom says: "Fit" while fitted, else its percentage (`call_basics::zoom_label`).
#[uniffi::export]
pub fn share_zoom_label(zoom: Option<f64>) -> String {
    call_basics::zoom_label(zoom)
}

/// The largest zoom of a shared screen in its window of its own (`call_basics::ZOOM_STEPS`' last).
#[uniffi::export]
pub fn share_zoom_most() -> f64 {
    call_basics::ZOOM_STEPS[call_basics::ZOOM_STEPS.len() - 1]
}

/// At most this many reactions float over the stage at once (`call_basics::REACTIONS_AT_ONCE`), as on Linux.
#[uniffi::export]
pub fn call_reactions_at_once() -> u32 {
    call_basics::REACTIONS_AT_ONCE as u32
}

/// The call bar's words over the conversation whose call this client holds, beside Resume
/// (`vox_core::calls::on_hold_bar_text`).
#[uniffi::export]
pub fn call_on_hold_bar_words() -> String {
    core_calls::on_hold_bar_text().to_string()
}

/// The call bar's words for a call one is not in, with the count once known.
#[uniffi::export]
pub fn call_bar_words(people: Option<u32>) -> String {
    core_calls::call_bar_text(people.map(|count| count as usize), false)
}

#[uniffi::export]
impl Account {
    /// Starts or joins the conversation's call (the call buttons, the call bar, Call Back), or answers it (the
    /// ring's Answer): one call at a time, so a call this client has elsewhere is hung up. Its ring stops here, and a
    /// missed call that goes on is done with. None when the conversation is not in the list or not connected.
    pub fn begin_call(&self, token: String, entry: CallEntry) -> Option<CallPlan> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.begin_call(token, entry),
        };
        let (Some(session), Some(conversation)) = (self.driver.session(), self.driver.conversation(&token)) else { return None };
        let consent = core_calls::needs_consent(&session.talk(), &conversation);
        let sheet = call_basics::shows_sheet(entry.into(), consent);
        let plan = |generation, present| CallPlan {
            generation,
            present,
            sheet,
            consent,
            name: conversation.display_name.clone(),
            join_label: call_basics::join_label(consent).to_string(),
            recording_line: consent.then(|| tr(call_basics::RECORDING_LINE).to_string()),
            reactions: call_basics::reactions(&session.talk().config),
            live_transcription: call_basics::live_transcription(&session.talk().config),
        };
        match self.driver.start_call(&token, sheet) {
            Start::Present(generation) => Some(plan(generation, true)),
            Start::Begin { generation, replaces } => {
                if let Some((_, replaced, phase)) = replaces {
                    if let Some(running) = self.calls.take(replaced) {
                        running.stop();
                        running.listener.event(CallUpdate::Ended { words: String::new(), ending: CallEnding::Replaced });
                        if phase.tells_server() {
                            leave_on_server(&self.driver, &self.listener, &running);
                        }
                    }
                }
                log::info!("call: begun, generation {generation}, sheet {sheet}, consent {consent}");
                Some(plan(generation, false))
            }
        }
    }

    /// The person chose Join in the sheet before joining: joining goes on, unless the call was hung up meanwhile.
    pub fn call_ready(&self, generation: u64) -> bool {
        self.driver.calls(|controls| controls.ready(generation))
    }

    /// Whether macOS's voice processing should run for a call, by Settings' Noise Suppression ([`processing`]).
    pub fn call_wants_voice_processing(&self) -> bool {
        wants_voice_processing(Noise::parse(&self.settings.get().noise_suppression))
    }

    /// Joins the call of `generation` (from [`Account::begin_call`]). Its updates go to `listener` until it ends. A
    /// join that comes through after the person hung up is left at once, and answers `Cancelled`.
    pub async fn join_call(&self, generation: u64, token: String, request: JoinRequest, listener: Arc<dyn CallListener>, video_sink: Arc<dyn CallVideoSink>) -> Result<Arc<CallSession>, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.join_call(generation, token, request, listener, video_sink)).await,
        };
        let session = ready_session(&self.driver).await?;
        let chosen = processing(Noise::parse(&self.settings.get().noise_suppression), request.voice_processing);
        // The layout the conversation's calls had last, and Settings' People Strip, as on Linux.
        let account_key = session.account.key();
        let remembered = self.files.call_layout(&account_key, &token);
        let strip = StripPlacement::parse(&self.settings.get().call_strip);
        // The call sends video whenever the camera is on, so it can be turned on in a call started without it; the
        // camera starts as the person chose.
        let forced = vox_call::codecs::parse_codecs(&request.codecs);
        let mut options = CallOptions {
            audio: true,
            video: true,
            nick: session.account.display_name.clone(),
            processing: chosen,
            recording_consent: request.recording_consent,
            codecs: (!forced.is_empty()).then_some(forced),
            ..Default::default()
        };
        // A Nextcloud session of the call's own (`Client::fresh_session`), which the leave uses too.
        let client = session.client.fresh_session();
        let starting = client.clone();
        let joining = token.clone();
        let started = cancellable(None, async move {
            // VideoToolbox's encoders and decoders, once the probe is done (it started at launch).
            if let Ok(Some((encoders, decoders))) = tokio::task::spawn_blocking(crate::video::factories).await {
                options.video_encoders = Some(encoders);
                options.video_decoder = Some(decoders);
            }
            Call::start(starting, &joining, options, &IntentTicket::person()).await.map_err(|error| match error {
                vox_call::call::CallError::Api(api) => match api.untrusted_certificate() {
                    Some(certificate) => BridgeError::UntrustedCertificate { certificate: crate::account::Certificate::from(certificate) },
                    None => BridgeError::Failed {
                        reason: vox_core::failure::say(vox_core::failure::Action::JoinCall, &api),
                        kind: vox_core::failure::Kind::of(&api).into(),
                    },
                },
                other => {
                    log::error!("call: joining failed: {}", vox_core::failure::redact(&other.to_string()));
                    BridgeError::Failed { reason: format!("{}.", vox_core::failure::Action::JoinCall.failed()), kind: crate::failure::FailureKind::Local }
                }
            })
        })
        .await;
        let (call, mut events) = match started {
            Ok(started) => started,
            Err(error) => {
                self.driver.calls(|controls| controls.failed(generation));
                log::info!("call: joining failed: {error}");
                return Err(error);
            }
        };
        let mut layout = LayoutState::new(remembered, strip);
        layout.page_size = request.page_size as usize;
        let running = Arc::new(Running {
            generation,
            token: token.clone(),
            call: Arc::new(call),
            client,
            listener,
            video_sink,
            files: self.files.clone(),
            account_key: account_key.clone(),
            stopped: AtomicBool::new(false),
            started: Instant::now(),
            state: Mutex::new(RunState { layout, ..RunState::default() }),
            microphone_level: AtomicI32::new(-9600),
            speakers_level: AtomicI32::new(-9600),
            camera_pictures: AtomicU64::new(0),
            screen_pictures: AtomicU64::new(0),
        });
        if !self.driver.call_joined(generation) {
            log::info!("call: hung up while joining: left at once");
            running.stop();
            leave_on_server(&self.driver, &self.listener, &running);
            return Err(BridgeError::Cancelled);
        }
        if request.muted {
            running.set_muted(true);
        }
        if !request.camera_on {
            running.call.set_camera(false);
        }
        let chain = running.call.audio_chain().await;
        log::info!("{}", processing_line(chosen, &chain, vox_call::audio::APM_BUILT_IN));
        *locked(&self.calls.running) = Some(running.clone());
        // The call's events, in order, with "You are muted" kept to time and the statistics in the log.
        let (driver, events_running, calls) = (self.driver.clone(), running.clone(), self.calls.clone());
        runtime().spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut seconds = 0u64;
            loop {
                tokio::select! {
                    event = events.recv() => match event {
                        Some(event) => {
                            // Ended by the server, as a breakout room's lobby does when its rooms close: the call may
                            // still go back to the parent (`Follower::ended`).
                            if matches!(&event, CallEvent::Ended { reason } if reason != "left") {
                                locked(&calls.follower).ended(&events_running.token);
                            }
                            if !events_running.on_event(event, &driver) {
                                break;
                            }
                        }
                        None => break,
                    },
                    _ = tick.tick() => {
                        if events_running.stopped.load(Ordering::Relaxed) {
                            break;
                        }
                        let change = locked(&events_running.state).muted_notice.tick(events_running.now_ms());
                        events_running.muted_notice(change);
                        seconds += 1;
                        if seconds.is_multiple_of(10) {
                            let stats = events_running.statistics().await;
                            let received = events_running.received_by_name(&stats.packets_received);
                            log::info!(
                                "call: sent {} packets, microphone {:.1} dBFS; received {}, speakers {:.1} dBFS",
                                stats.packets_sent, stats.microphone_dbfs, received, stats.speakers_dbfs
                            );
                            log::info!("{}", events_running.video_summary(&stats));
                        }
                    }
                }
            }
        });
        Ok(Arc::new(CallSession { running }))
    }

    /// Hangs up the call of `generation` (Leave, ⇧⌘H, closing its window before joining): over here at once, the media
    /// stopped, then the server is told. A call that is no longer the current one only goes.
    pub fn hang_up(&self, generation: u64) {
        let phase = self.driver.calls(|controls| controls.hang_up(generation));
        log::info!("call: hung up, generation {generation}, phase {phase:?}");
        if let Some(running) = self.calls.take(generation) {
            running.stop();
            if phase.is_some_and(Phase::tells_server) {
                leave_on_server(&self.driver, &self.listener, &running);
            }
        }
        // The call on hold, hung up (its own window, or Quit): it was in the call, so the server is told.
        if let Some(running) = self.calls.take_held(generation) {
            running.stop();
            if self.driver.held_over(generation) {
                leave_on_server(&self.driver, &self.listener, &running);
            }
        }
    }

    /// Hold & Answer, from a waiting ring's panel or notification (call waiting): as [`Account::begin_call`], with the
    /// call this client is in, where it is up and none is held, put on hold rather than hung up
    /// (`AccountDriver::answer_holding`): still connected, muted for the others, nothing of it played
    /// ([`vox_call::call::Call::set_held`]). `held` in the plan names the call put on hold, whose devices Swift lets go.
    pub fn hold_and_answer(&self, token: String, entry: CallEntry) -> Option<CallPlan> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.hold_and_answer(token, entry),
        };
        let (Some(session), Some(conversation)) = (self.driver.session(), self.driver.conversation(&token)) else { return None };
        let consent = core_calls::needs_consent(&session.talk(), &conversation);
        let sheet = call_basics::shows_sheet(entry.into(), consent);
        let answered = self.driver.answer_holding(&token, sheet);
        if let Some((_, held)) = answered.held {
            let running = self.calls.take(held);
            if let Some(running) = running {
                running.call.set_held(true);
                log::info!("call: generation {held} on hold");
                *locked(&self.calls.held) = Some(running);
            }
        }
        let Start::Begin { generation, replaces } = answered.start else { return None };
        if let Some((_, replaced, phase)) = replaces {
            if let Some(running) = self.calls.take(replaced) {
                running.stop();
                running.listener.event(CallUpdate::Ended { words: String::new(), ending: CallEnding::Replaced });
                if phase.tells_server() {
                    leave_on_server(&self.driver, &self.listener, &running);
                }
            }
        }
        Some(CallPlan {
            generation,
            present: false,
            sheet,
            consent,
            name: conversation.display_name.clone(),
            join_label: call_basics::join_label(consent).to_string(),
            recording_line: consent.then(|| tr(call_basics::RECORDING_LINE).to_string()),
            reactions: call_basics::reactions(&session.talk().config),
            live_transcription: call_basics::live_transcription(&session.talk().config),
        })
    }

    /// Resume ("On hold: …"'s button, or the held call's own window): the call on hold is this client's call again and
    /// the current one, where one is up, goes on hold in its place (`AccountDriver::resume_held`). The resumed call's
    /// listener hears who is in it again (its people, screens and hand), as what came while held was not drawn. None
    /// when nothing is held, or the current call is on its way in.
    pub fn resume_call(&self) -> Option<ResumedCall> {
        let swap = self.driver.resume_held()?;
        let resumed = self.calls.take_held(swap.resumed.1);
        let current = locked(&self.calls.running).take();
        if let Some(current) = current {
            match swap.held.as_ref().is_some_and(|(_, held)| *held == current.generation) {
                true => {
                    current.call.set_held(true);
                    *locked(&self.calls.held) = Some(current);
                }
                false => *locked(&self.calls.running) = Some(current),
            }
        }
        let resumed = resumed?;
        resumed.call.set_held(false);
        resumed.tell_people();
        *locked(&self.calls.running) = Some(resumed.clone());
        log::info!("call: generation {} resumed", resumed.generation);
        Some(ResumedCall { generation: resumed.generation, token: resumed.token.clone(), held: swap.held.map(|(_, generation)| generation) })
    }

    /// The call on hold, if any: its conversation's token and name, and its generation, for the call window's
    /// "On hold: …" (`vox_core::calls::on_hold_line`).
    pub fn held_call(&self) -> Option<HeldCall> {
        let (key, generation) = self.driver.held_call()?;
        let name = self.driver.app().conversation(&key).map(|conversation| conversation.display_name).unwrap_or_default();
        Some(HeldCall { token: key.token.clone(), generation, line: core_calls::on_hold_line(&name), subtitle: core_calls::on_hold_subtitle().to_string() })
    }

    /// Whether the account may end the conversation's call for everyone: a moderator's
    /// (`vox_core::calls::can_end_for_everyone`).
    pub fn call_can_end_for_everyone(&self, token: String) -> bool {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.call_can_end_for_everyone(token),
        };
        self.driver.conversation(&token).is_some_and(|conversation| core_calls::can_end_for_everyone(&conversation))
    }

    /// Ends the call of `generation` for everyone (End Call for Everyone…, asked about first), as Linux's window does:
    /// over here at once, as hanging up is; then Talk is asked over the call's own session, the one in the call
    /// (`DELETE call` with `all`), which must still be in it, so the call's own leave waits for Talk's answer. Refused
    /// or unanswered, the person has still left, and a notice says the call goes on for the others.
    pub fn end_call_for_everyone(&self, generation: u64) {
        let phase = self.driver.calls(|controls| controls.hang_up(generation));
        log::info!("call: ending it for everyone, generation {generation}, phase {phase:?}");
        let Some(running) = self.calls.take(generation) else { return };
        running.stop();
        if !phase.is_some_and(Phase::tells_server) {
            return;
        }
        let (token, call, client) = (running.token.clone(), running.call.clone(), running.client.clone());
        self.driver.leaving(generation, &token, client.clone(), call.over_hpb());
        let session = call.nextcloud_session();
        self.driver.calls(|controls| controls.left_behind(generation, session));
        let (driver, listener) = (self.driver.clone(), self.listener.clone());
        runtime().spawn(async move {
            let deadline = vox_core::driver::LEAVE_DEADLINE;
            let ended = match tokio::time::timeout(deadline, client.leave_call(&IntentTicket::person(), &token, true)).await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err(format!("no answer within {} seconds", deadline.as_secs())),
            };
            // Ended or not, this client leaves: the call's own leave closes its connections and its session.
            let left = if ended.is_ok() { Ok(()) } else { AccountDriver::leave_call(&IntentTicket::person(), &client, &token).await };
            call.leave(&IntentTicket::person(), false);
            drop(call);
            if let Err(error) = ended {
                log::warn!("call: ending it for everyone failed: {}", vox_core::failure::redact(&error));
                listener.event(AccountEvent::CallNotice { text: tr("The call could not be ended for everyone. You left it; it goes on for the others.").to_string() });
            }
            if let Some(notice) = driver.leave_answered(generation, left) {
                listener.event(AccountEvent::CallNotice { text: notice.to_string() });
            }
        });
    }

    /// Quitting during a call: hung up, and Talk told once, by the call's own leave, waiting a few seconds at most for
    /// its answer and the rest of that leave (the HPB's session, the conversation).
    pub async fn hang_up_for_quit(&self) {
        // A call on hold is left as any hung up call, its leave waited for within the same few seconds as the
        // current call's: with no other call, the app could end before it went, leaving a muted ghost in the call.
        let mut held_leave = None;
        if let Some((_, held)) = self.driver.held_call() {
            if let Some(running) = self.calls.take_held(held) {
                running.stop();
                if self.driver.held_over(held) {
                    held_leave = Some(leave_on_server_for(&self.driver, &self.listener, &running, vox_core::driver::LEAVE_ON_QUIT));
                }
            }
        }
        let held_left = async move {
            if let Some(leave) = held_leave {
                let _ = leave.await;
            }
        };
        // The current call, where Talk is to be told it left.
        let current = self.driver.calls(|controls| controls.current().map(|(_, generation, phase)| (generation, phase)));
        let mut leaving = None;
        if let Some((generation, phase)) = current {
            self.driver.calls(|controls| controls.hang_up(generation));
            if let Some(running) = self.calls.take_any() {
                running.stop();
                leaving = phase.tells_server().then_some(running);
            }
        }
        let current_left = leaving.map(|running| {
            let answer = running.call.leave_answered(&vox_core::driver::LEAVE_ON_QUIT);
            let (call, client, token) = (running.call.clone(), running.client.clone(), running.token.clone());
            // The other accounts shown in the call get their earlier status back in the same few seconds.
            let key = vox_core::store::AccountKey::from_kept(running.account_key.clone()).conversation(&token);
            let statuses = self.driver.app().call_ended(key);
            async move {
                let (left, _, _) = tokio::join!(AccountDriver::leave_through_call(&vox_core::driver::LEAVE_ON_QUIT, &client, &token, answer), call.ended(), statuses);
                log::info!("call: left on quitting, confirmed {}", left.is_ok());
            }
        });
        let _ = cancellable(None, async move {
            let current_left = async move {
                if let Some(left) = current_left {
                    left.await;
                }
            };
            let _ = tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(current_left, held_left) }).await;
            Ok(())
        })
        .await;
    }

    /// Quitting, or an update's restart, with no call left: In a Call on Every Account's status writes still going
    /// (a call's put-back asked for just before) waited for, 3 seconds at most, so the other accounts do not stay "In
    /// a call" (`AppStore::statuses_settled`).
    pub async fn statuses_settled_for_quit(&self) {
        let app = self.driver.app();
        let _ = cancellable(None, async move {
            let _ = tokio::time::timeout(Duration::from_secs(3), app.statuses_settled()).await;
            Ok(())
        })
        .await;
    }

    /// What the conversation's call buttons and call bar show. `can_start`: the account may start a call here (the
    /// conversation's `Here.call`).
    pub fn call_buttons(&self, token: String, can_start: bool) -> CallButtons {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.call_buttons(token, can_start),
        };
        let has_call = self.driver.conversation(&token).is_some_and(|conversation| conversation.has_call);
        self.driver.calls(|controls| controls.buttons(&token, has_call, can_start)).into()
    }

    /// The conversation whose call this client is in or joining, and the call's generation.
    pub fn current_call(&self) -> Option<CurrentCall> {
        self.driver.calls(|controls| {
            controls.current().filter(|(_, _, phase)| phase.is_active()).map(|(token, generation, phase)| CurrentCall {
                token: token.to_string(),
                generation,
                joined: phase == Phase::InCall,
            })
        })
    }

    /// After each update of the list: the conversation this client's call moves to, as breakout rooms opened or closed
    /// (`vox_core::breakout::Follower`, which reads what the HPB's `switchto` would say off the list, so a call on the
    /// internal signaling follows too; through the HPB the move has usually happened already), a call the rooms closing
    /// ended among them (`Follower::ended`). Every list counts,
    /// with a call or without, so only a change seen moves a call: the first list after the start only sets what is
    /// known.
    pub fn breakout_call_move(&self) -> Option<String> {
        let current = self.driver.calls(|controls| controls.current().filter(|(_, _, phase)| phase.is_active()).map(|(token, _, _)| token.to_string()));
        let list = self.driver.list();
        let moves = locked(&self.calls.follower).observe(list.all(), current.as_slice());
        let step = moves.into_iter().next()?;
        log::info!("call: breakout rooms {} the call moves", if list.get(&step.to).and_then(|room| room.breakout_parent()).is_some() { "opened:" } else { "closed:" });
        Some(step.to)
    }

    /// Who ended the conversation's call for everyone, where its newest message tells it (`call_ended_everyone`), for
    /// the mini window's "Bob ended the call".
    pub fn call_ender(&self, token: String) -> Option<String> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.call_ender(token),
        };
        let list = self.driver.list();
        vox_core::mini_call::ender(list.get(&token).and_then(|conversation| conversation.last_message.as_ref()))
    }

    /// The call bar's count of a call this client is not in (`GET call/{token}`), without the account and the
    /// sessions this client left behind, and whether the account is in it on another device
    /// (`vox_core::calls::call_count`).
    pub async fn call_count(&self, token: String) -> Result<CallCount, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.call_count(token)).await,
        };
        let session = ready_session(&self.driver).await?;
        let mut left_behind = self.driver.calls(|controls| controls.sessions_left_behind(&token));
        // The call on hold is this client's too, not the account's on another device; its Join is Resume.
        if let Some(held) = locked(&self.calls.held).as_ref().filter(|held| held.token == token) {
            left_behind.push(held.call.nextcloud_session());
        }
        cancellable(None, async move {
            let peers = session.client.call_participants(&token).await?;
            let count = core_calls::call_count(&peers, &left_behind, &vox_core::store::identities::Own::user(&session.account.user_id));
            Ok(CallCount {
                words: core_calls::call_bar_text(Some(count.people), count.elsewhere),
                only_left_behind: count.only_left_behind,
                elsewhere: count.elsewhere,
                join: core_calls::call_bar_join(count.elsewhere),
            })
        })
        .await
    }
}

/// This client's call, as the window and the menus show it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CurrentCall {
    pub token: String,
    pub generation: u64,
    /// In the call, not joining or before joining.
    pub joined: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_echo_is_cancelled_once_whatever_the_choice() {
        for choice in [Noise::System, Noise::RnNoise, Noise::WebRtc, Noise::Off] {
            for voice_processing in [true, false] {
                let chosen = processing(choice, voice_processing);
                let expected = if voice_processing { EchoCancellation::Platform } else { EchoCancellation::Aec3 };
                assert_eq!(chosen.echo_cancellation, expected, "{choice:?}, voice processing {voice_processing}");
            }
        }
    }

    #[test]
    fn noise_is_suppressed_once() {
        assert_eq!(processing(Noise::System, true), Processing::PLATFORM);
        assert!(processing(Noise::System, false).noise_suppression, "RNNoise where the system's will not start");
        assert!(processing(Noise::RnNoise, true).noise_suppression);
        assert_eq!(processing(Noise::WebRtc, false), Processing::default());
        assert!(!processing(Noise::Off, false).noise_suppression);
    }

    #[test]
    fn the_systems_processing_runs_for_its_choices() {
        assert!(wants_voice_processing(Noise::System) && wants_voice_processing(Noise::RnNoise));
        assert!(!wants_voice_processing(Noise::WebRtc) && !wants_voice_processing(Noise::Off));
    }

    #[test]
    fn the_log_says_which_canceller_runs() {
        assert_eq!(processing_line(Processing::PLATFORM, "none", false), "audio: echo cancellation macOS's voice processing; the microphone goes through none");
        let aec3 = processing(Noise::Off, false);
        assert!(processing_line(aec3, "webrtc-apm", true).contains("echo cancellation AEC3;"));
        assert!(processing_line(aec3, "none", false).contains("AEC3 is not built in"));
    }

    fn person(session: &str, nick: &str, hand: bool) -> Participant {
        let state = vox_call::controller::ParticipantState { nick: Some(nick.to_string()), hand_raised: hand, ..Default::default() };
        Participant { session_id: session.to_string(), user_id: String::new(), in_call: 1, state }
    }

    #[test]
    fn others_hands_are_said_once_joined_and_the_notice_goes_once_they_are_down() {
        let mut state = RunState { own_session: "me".into(), hand_toast: Some(HandToast::new(1_000)), ..RunState::default() };
        // The first participants are taken as they are: a hand up before the join is not said.
        assert_eq!(Running::say_hands(&mut state, &[person("a", "Alice", true)], 2_000), None);
        // One's own hand is never said; another's is.
        let raised = [person("a", "Alice", true), person("b", "Bob", true), person("me", "Me", true)];
        assert_eq!(Running::say_hands(&mut state, &raised, 3_000), Some(Some("Bob raised a hand".into())));
        assert_eq!(Running::say_hands(&mut state, &raised, 3_500), None, "nothing new");
        // Bob's hand down: the notice that named him goes, once.
        let lowered = [person("a", "Alice", true), person("b", "Bob", false)];
        assert_eq!(Running::say_hands(&mut state, &lowered, 4_000), Some(None));
        assert_eq!(Running::say_hands(&mut state, &lowered, 4_500), None);
    }

    #[test]
    fn the_controls_follow_the_cores_rules() {
        let free = CallControlsHeld { menu_open: false, keyboard_inside: false, screen_reader: false, saying: false, pointer_on: false };
        assert!(call_controls_hide(true, free));
        assert!(!call_controls_hide(false, free), "without video they stay");
        assert!(!call_controls_hide(true, CallControlsHeld { screen_reader: true, ..free }));
        assert!(!call_controls_hide(true, CallControlsHeld { pointer_on: true, ..free }));
        assert!(call_controls_float(true, false, false));
        assert!(!call_controls_float(true, true, false) && !call_controls_float(true, false, true) && !call_controls_float(false, false, false));
    }

    #[test]
    fn a_move_with_breakout_rooms_asks_nothing_unless_the_recording_needs_consent() {
        assert!(!call_basics::shows_sheet(CallEntry::Move.into(), false));
        assert!(call_basics::shows_sheet(CallEntry::Move.into(), true));
        assert!(call_basics::shows_sheet(CallEntry::Start.into(), false));
    }

    #[test]
    fn a_tiles_menu_reaches_swift_with_the_cores_words() {
        let mut layout = LayoutState::default();
        let tiles = [Tile::new(OWN_TILE, TileKind::Own), Tile::new("a", TileKind::Person), Tile::new("b", TileKind::Person)];
        let arranged = layout.arrange(&tiles, 0, 1200.0, 600.0, false);
        layout.toggle_pin("a");
        let items: Vec<CallTileItem> = layout.tile_menu(&arranged, "a", TileKind::Person).into_iter().map(|action| CallTileItem { action: action.into(), label: action.label().to_string() }).collect();
        assert_eq!(items, [
            CallTileItem { action: CallTileAction::PutOnStage, label: "Put on Stage".into() },
            CallTileItem { action: CallTileAction::Unpin, label: "Unpin".into() },
        ]);
    }

    #[test]
    fn a_shared_screens_zoom_is_the_cores() {
        assert_eq!(share_zoom_step(0.8, 0.8, None, true), Some(1.0));
        assert_eq!(share_zoom_step(1.0, 0.8, Some(1.0), false), None);
        assert_eq!(share_zoom_label(Some(2.0)), "200%");
        assert_eq!(share_zoom_most(), 4.0);
    }

    #[test]
    fn the_call_bar_counts_people() {
        assert_eq!(call_bar_words(None), "Call in progress");
        assert_eq!(call_bar_words(Some(3)), "Call in progress · 3 people");
    }

    #[test]
    fn the_recording_reaches_swift_as_its_state() {
        use vox_core::talk_api::signaling::recording;
        assert_eq!(CallRecording::from(Recording::from_status(recording::STARTING_AUDIO)), CallRecording::Starting);
        let failed = recording_mark(CallRecording::Failed);
        assert_eq!((failed.label.as_str(), failed.badge), ("Recording Failed", false));
        assert_eq!(recording_mark(CallRecording::Off).label, "");
        assert_eq!(recording_announcement(CallRecording::On, CallRecording::Off).as_deref(), Some("The recording of this call stopped"));
        assert_eq!(recording_announcement(CallRecording::On, CallRecording::On), None);
    }
}
