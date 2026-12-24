//! Calls on the Mac (ROADMAP.md, M3, step 12, its first half: audio; ARCHITECTURE.md, "Audio on the Mac"): the
//! account's own call driven by the core's rules and `vox-call`, with the Mac's microphone and speakers at its edges.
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

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use talk_api::Client;
use vox_call::audio::{EchoCancellation, Processing};
use vox_call::call::{Call, CallEvent, CallOptions, Participant};
use vox_call::controller::Mode;
use vox_core::call_basics::{self, Entry, MutedNotice, PushToTalk};
use vox_core::calls::{self as core_calls, Buttons, Generation, Phase, Start};
use vox_core::driver::AccountDriver;
use vox_core::i18n::tr;
use vox_core::settings::NoiseSuppression as Noise;

use crate::account::{Account, AccountEvent, AccountListener};
use crate::details::not_connected;
use crate::{cancellable, runtime, BridgeError};

/// How a call is entered, as the core tells them apart (`vox_core::call_basics::Entry`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum CallEntry {
    /// The person starts or joins it: the call buttons, the call bar's Join, a missed call's Call Back.
    Start,
    /// The person answers a call that rings: the ring's Answer.
    Answer,
}

impl From<CallEntry> for Entry {
    fn from(entry: CallEntry) -> Self {
        match entry {
            CallEntry::Start => Entry::Start,
            CallEntry::Answer => Entry::Answer,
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
    /// The call rang out here unanswered and went on: its missed call's notification goes.
    pub missed_goes: bool,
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
}

impl From<Buttons> for CallButtons {
    fn from(buttons: Buttons) -> Self {
        match buttons {
            Buttons::Start { enabled } => CallButtons::Start { enabled },
            Buttons::Join => CallButtons::Join,
            Buttons::Joining => CallButtons::Joining,
            Buttons::InCall => CallButtons::InCall,
        }
    }
}

/// How many people are in a call this client is not in, for the call bar.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallCount {
    /// "Call in progress · 3 people".
    pub words: String,
    /// Nobody but a session this client left behind (a leave not confirmed yet): the bar hides.
    pub only_left_behind: bool,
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
}

/// Someone else in the call.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CallPerson {
    pub session_id: String,
    /// Their user id, for their picture; empty for a guest.
    pub user_id: String,
    pub name: String,
    pub microphone_on: bool,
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
    /// The call is recorded, or no longer.
    Recording { on: bool },
    /// The call is over without this client leaving: why, in words.
    Ended { words: String },
}

/// Where a call's updates go: Swift's, which takes each to the main actor in order.
#[uniffi::export(with_foreign)]
pub trait CallListener: Send + Sync {
    fn event(&self, update: CallUpdate);
}

/// Counters for the log and the checks: packets each way and the levels of what was sent and played.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct CallStatistics {
    pub packets_sent: u64,
    /// Packets received from each participant, by session.
    pub packets_received: HashMap<String, u64>,
    /// The last microphone frame's level as it went to the call, dBFS (before processing).
    pub microphone_dbfs: f32,
    /// The last frame the speakers were given, dBFS.
    pub speakers_dbfs: f32,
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

/// The call this client runs, shared by the account (which hangs it up) and its session object.
#[derive(Default)]
pub(crate) struct CallsShared {
    running: Mutex<Option<Arc<Running>>>,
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

    /// The list says this client's call of `generation` is over (a moderator ended it, which the internal signaling
    /// does not tell): its media stops and Swift hears it ended.
    pub(crate) fn over(&self, generation: Generation) {
        if let Some(running) = self.take(generation) {
            running.stop();
            running.listener.event(CallUpdate::Ended { words: tr("The call has ended").to_string() });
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
    stopped: AtomicBool,
    started: Instant,
    state: Mutex<RunState>,
    /// The levels of the last frames each way, in hundredths of a dB.
    microphone_level: AtomicI32,
    speakers_level: AtomicI32,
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

    /// Tells who is in the call; asks the conversation's participants for names not known yet, at most every five
    /// seconds.
    fn tell_people(self: &Arc<Self>) {
        let (people, ask) = {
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
                .map(|participant| CallPerson {
                    session_id: participant.session_id.clone(),
                    user_id: participant.user_id.clone(),
                    name: Self::name(&state.names, participant),
                    microphone_on: participant.microphone_on(),
                })
                .collect();
            (people, ask)
        };
        self.listener.event(CallUpdate::People { people });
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
            CallEvent::Joined { mode, .. } => self.listener.event(CallUpdate::Joined { over_hpb: mode == Mode::MediaServer || self.call.over_hpb() }),
            CallEvent::Participants(people) => {
                locked(&self.state).people = people;
                self.tell_people();
            }
            CallEvent::Connected(key) => {
                log::info!("call: connected to a participant ({})", key.room_type);
                self.listener.event(CallUpdate::Connected);
            }
            CallEvent::Speaking(speaking) => self.listener.event(CallUpdate::OwnSpeaking { speaking }),
            CallEvent::SpeakingWhileMuted(heard) => {
                let change = locked(&self.state).muted_notice.speech(heard, self.now_ms());
                self.muted_notice(change);
            }
            CallEvent::RemoteSpeaking { session_id, speaking } => self.listener.event(CallUpdate::Speaking { session_id, speaking }),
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
            CallEvent::Recording { status } => self.listener.event(CallUpdate::Recording { on: status != 0 }),
            CallEvent::Warning(warning) => log::warn!("call: {}", vox_core::failure::redact(&warning)),
            CallEvent::Ended { reason } => {
                log::info!("call: ended without leaving: {}", vox_core::failure::redact(&reason));
                driver.calls(|controls| controls.ended(self.generation));
                if !self.stopped.swap(true, Ordering::Relaxed) {
                    self.listener.event(CallUpdate::Ended { words: core_calls::ended_words(&reason).to_string() });
                }
                return false;
            }
            // Video, screens, reactions, typing, transcripts and breakout rooms come with the second half.
            other => log::debug!("call: not shown on the Mac yet: {other:?}"),
        }
        true
    }

    async fn statistics(&self) -> CallStatistics {
        let stats = self.call.stats().await;
        CallStatistics {
            packets_sent: stats.audio_packets_sent,
            packets_received: stats.audio_packets_received,
            microphone_dbfs: self.microphone_level.load(Ordering::Relaxed) as f32 / 100.0,
            speakers_dbfs: self.speakers_level.load(Ordering::Relaxed) as f32 / 100.0,
        }
    }
}

/// Tells the server this client left the call, over the call's own session, within the core's deadline; kept until
/// the server confirms, so an unconfirmed leave is told again at the next refresh (`AccountDriver::leaving`).
fn leave_on_server(driver: &AccountDriver, listener: &Arc<dyn AccountListener>, running: &Running) {
    let (generation, token, call, client) = (running.generation, running.token.clone(), running.call.clone(), running.client.clone());
    driver.leaving(generation, &token, client.clone(), call.over_hpb());
    let session = call.nextcloud_session();
    driver.calls(|controls| controls.left_behind(generation, session));
    call.leave(false);
    let (driver, listener) = (driver.clone(), listener.clone());
    runtime().spawn(async move {
        let outcome = AccountDriver::leave_call(&client, &token).await;
        drop(call);
        log::info!("call: the leave was answered, confirmed {}", outcome.is_ok());
        if let Some(notice) = driver.leave_answered(generation, outcome) {
            listener.event(AccountEvent::CallNotice { text: notice.to_string() });
        }
    });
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

    /// Packets and levels each way, for the log and the checks.
    pub async fn statistics(&self) -> CallStatistics {
        let running = self.running.clone();
        cancellable(None, async move { Ok(running.statistics().await) }).await.unwrap_or(CallStatistics {
            packets_sent: 0,
            packets_received: HashMap::new(),
            microphone_dbfs: -96.0,
            speakers_dbfs: -96.0,
        })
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

/// The call bar's words for a call one is not in, with the count once known.
#[uniffi::export]
pub fn call_bar_words(people: Option<u32>) -> String {
    core_calls::call_bar_text(people.map(|count| count as usize))
}

#[uniffi::export]
impl Account {
    /// Starts or joins the conversation's call (the call buttons, the call bar, Call Back), or answers it (the
    /// ring's Answer): one call at a time, so a call this client has elsewhere is hung up. Its ring stops here, and a
    /// missed call that goes on is done with. None when the conversation is not in the list or not connected.
    pub fn begin_call(&self, token: String, entry: CallEntry) -> Option<CallPlan> {
        let (Some(session), Some(conversation)) = (self.driver.session(), self.driver.conversation(&token)) else { return None };
        let missed_goes = self.driver.missed_goes_on(&token);
        self.driver.forget_missed(&token);
        self.driver.stop_ringing(&token);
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
            missed_goes,
        };
        match self.driver.calls(|controls| controls.start(&token, sheet)) {
            Start::Present(generation) => Some(plan(generation, true)),
            Start::Begin { generation, replaces } => {
                if let Some((_, replaced, phase)) = replaces {
                    if let Some(running) = self.calls.take(replaced) {
                        running.stop();
                        running.listener.event(CallUpdate::Ended { words: String::new() });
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
    pub async fn join_call(&self, generation: u64, token: String, request: JoinRequest, listener: Arc<dyn CallListener>) -> Result<Arc<CallSession>, BridgeError> {
        let session = self.driver.session().ok_or_else(not_connected)?;
        let chosen = processing(Noise::parse(&self.settings.get().noise_suppression), request.voice_processing);
        let options = CallOptions {
            audio: true,
            video: false,
            nick: session.account.display_name.clone(),
            processing: chosen,
            recording_consent: request.recording_consent,
            ..Default::default()
        };
        // A Nextcloud session of the call's own (`Client::fresh_session`), which the leave uses too.
        let client = session.client.fresh_session();
        let starting = client.clone();
        let joining = token.clone();
        let started = cancellable(None, async move {
            Call::start(starting, &joining, options).await.map_err(|error| match error {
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
        let running = Arc::new(Running {
            generation,
            token: token.clone(),
            call: Arc::new(call),
            client,
            listener,
            stopped: AtomicBool::new(false),
            started: Instant::now(),
            state: Mutex::new(RunState::default()),
            microphone_level: AtomicI32::new(-9600),
            speakers_level: AtomicI32::new(-9600),
        });
        if !self.driver.calls(|controls| controls.joined(generation)) {
            log::info!("call: hung up while joining: left at once");
            running.stop();
            leave_on_server(&self.driver, &self.listener, &running);
            return Err(BridgeError::Cancelled);
        }
        if request.muted {
            running.set_muted(true);
        }
        let chain = running.call.audio_chain().await;
        log::info!("{}", processing_line(chosen, &chain, vox_call::audio::APM_BUILT_IN));
        *locked(&self.calls.running) = Some(running.clone());
        // The call's events, in order, with "You are muted" kept to time and the statistics in the log.
        let (driver, events_running) = (self.driver.clone(), running.clone());
        runtime().spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut seconds = 0u64;
            loop {
                tokio::select! {
                    event = events.recv() => match event {
                        Some(event) => {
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
    }

    /// Quitting during a call: hung up, and the server told directly, waiting a few seconds at most for its answer
    /// and the call's own leave (the HPB's session, the conversation).
    pub async fn hang_up_for_quit(&self) {
        let current = self.driver.calls(|controls| controls.current().map(|(_, generation, phase)| (generation, phase)));
        let Some((generation, phase)) = current else { return };
        self.driver.calls(|controls| controls.hang_up(generation));
        let Some(running) = self.calls.take_any() else { return };
        running.stop();
        if !phase.tells_server() {
            return;
        }
        running.call.leave(false);
        let (call, client, token) = (running.call.clone(), running.client.clone(), running.token.clone());
        let _ = cancellable(None, async move {
            let _ = tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(client.leave_call(&token, false), call.ended()) }).await;
            log::info!("call: left on quitting");
            Ok(())
        })
        .await;
    }

    /// What the conversation's call buttons and call bar show. `can_start`: the account may start a call here (the
    /// conversation's `Here.call`).
    pub fn call_buttons(&self, token: String, can_start: bool) -> CallButtons {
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

    /// The call bar's count of a call this client is not in (`GET call/{token}`), without the sessions it left behind.
    pub async fn call_count(&self, token: String) -> Result<CallCount, BridgeError> {
        let session = self.driver.session().ok_or_else(not_connected)?;
        let left_behind = self.driver.calls(|controls| controls.sessions_left_behind(&token));
        cancellable(None, async move {
            let peers = session.client.call_participants(&token).await?;
            let (people, left_out) = core_calls::people_in_call_but(&peers, &left_behind);
            Ok(CallCount { words: core_calls::call_bar_text(Some(people)), only_left_behind: left_out && people == 0 })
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

    #[test]
    fn the_call_bar_counts_people() {
        assert_eq!(call_bar_words(None), "Call in progress");
        assert_eq!(call_bar_words(Some(3)), "Call in progress · 3 people");
    }
}
