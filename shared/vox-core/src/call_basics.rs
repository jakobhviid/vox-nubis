//! The call basics from Teams (ROADMAP.md, M4), as pure rules every app shares: when the sheet before joining shows
//! and what it carries into the join, when "You are muted" shows, the order of raised hands, push to talk, and what
//! the call says while this client shares.
//!
//! - **The sheet before joining** ([`shows_sheet`], [`JoinChoices`]): when the person starts or joins a call, not
//!   when answering one that rings (the caller waits), nor when the call moves by itself (breakout rooms); but
//!   always where the server asks for the recording's consent, which is a line in it rather than a step of its own.
//! - **"You are muted"** ([`MutedNotice`]): speech heard while muted, for a while, shows it; not at once after
//!   muting, not for a cough, and not again for a while after it went by itself or was dismissed.
//! - **Raised hands in order** ([`RaisedHands`]): by when each was raised, as the raiser's own clock told it (Talk's
//!   `raiseHand` carries it), else when this client first saw it.
//! - **A raised hand said** ([`HandToast`]): "Alice raised a hand" when someone else raises one, never for one's own
//!   or for hands that were up before joining; hands raised close together share one toast.
//! - **Push to talk** ([`PushToTalk`]): a held key unmutes, and letting go mutes again.
//! - **Sharing** ([`Shared::title`]): what the call says while this client shares.
//! - **The recording** ([`Recording`]): how the call window shows the server's recording of the call, and what a
//!   screen reader hears as it starts, stops or fails.
//! - **The controls over video** ([`controls_hide`]): they hide a while after the pointer last moved, only over video
//!   and while nothing holds them up.
//! - **Reactions** ([`reactions`]): the emoji the server takes in a call, and what a screen reader hears of one.
//! - **Live transcription** ([`live_transcription`], [`caption`]): whether the server offers it, and its latest line
//!   as the call window shows it.
//! - **A shared screen's zoom** ([`zoom_step`], [`zoom_label`]): the steps a share in a window of its own zooms by,
//!   and what its zoom says.
//!
//! The apps feed them what happened, with the time in milliseconds of a clock of their own, and show what they say.

use crate::i18n::{fill, to_translate, tr, tr_n};

/// How a call is entered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Entry {
    /// The person starts or joins it (a conversation's call buttons, the call bar's Join).
    Start,
    /// The person answers a call that rings (its notification, its dialog, the top bar icon).
    Answer,
    /// The call moves by itself (breakout rooms opening or closing), or is joined again after a refusal.
    Move,
}

/// Whether the sheet before joining shows: when starting or joining, and wherever the server asks for the recording's
/// consent (`consent`), as the sheet is where it is asked.
pub fn shows_sheet(entry: Entry, consent: bool) -> bool {
    entry == Entry::Start || consent
}

/// What the person chose in the sheet before joining, carried into the join. Devices are the platform's names,
/// `None` for the system's default; they are the same settings the app keeps for every call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct JoinChoices {
    pub muted: bool,
    pub camera: bool,
    pub microphone: Option<String>,
    pub speakers: Option<String>,
    pub camera_device: Option<String>,
}

impl JoinChoices {
    /// The sheet's choices as it opens: the microphone on, and the camera as the button pressed asked (a video call
    /// or not). Joining muted is not remembered from one call to the next: a call joined muted by a choice made
    /// last week would go unnoticed, while the devices are kept, as the app's settings.
    pub fn new(video: bool, microphone: Option<String>, speakers: Option<String>, camera_device: Option<String>) -> Self {
        JoinChoices { muted: false, camera: video, microphone, speakers, camera_device }
    }
}

/// The sheet's button: Join, or Agree and Join where the call may be recorded, so agreeing is the person's own act.
pub fn join_label(consent: bool) -> &'static str {
    // Translators: the button that joins a call where the server asks the participants to agree to its recording.
    if consent { tr("Agree and Join") } else { tr("Join") }
}

/// The sheet's line about the recording, where the server asks for consent.
// Translators: shown above the join button before a call that the server may record.
pub const RECORDING_LINE: &str = to_translate("This call may be recorded. Join only if you agree to being recorded.");

/// Speech heard while muted shows the notice once it has gone on this long (milliseconds of the speaking state,
/// which lasts a second past the last loud frame): a cough or a word does not.
pub const MUTED_SPEECH_HOLD_MS: u64 = 2_000;
/// Not within this long of muting: finishing a sentence after pressing Mute is not a mistake.
pub const MUTED_GRACE_MS: u64 = 3_000;
/// Shown, it goes this long after the speech stopped.
pub const MUTED_HIDE_AFTER_MS: u64 = 4_000;
/// After it went by itself, not again for this long.
pub const MUTED_AGAIN_MS: u64 = 60_000;
/// After the person dismissed it, not again for this long: they know, and may be talking to someone in the room.
pub const MUTED_DISMISSED_MS: u64 = 300_000;

/// "You are muted", when speech is heard while the microphone is muted. Each call returns the notice's new
/// visibility when it changed. The app calls [`MutedNotice::tick`] now and then (once a second is enough) while
/// speech goes on or the notice shows.
#[derive(Clone, Debug, Default)]
pub struct MutedNotice {
    muted_since: Option<u64>,
    speech_since: Option<u64>,
    speech_ended: Option<u64>,
    shown: bool,
    quiet_until: u64,
}

impl MutedNotice {
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// The microphone was muted or unmuted. Unmuted, the notice goes, and the hold-off with it: the person acted.
    pub fn muted(&mut self, muted: bool, now_ms: u64) -> Option<bool> {
        match (muted, self.muted_since) {
            (true, None) => {
                self.muted_since = Some(now_ms);
                None
            }
            (false, Some(_)) => {
                self.muted_since = None;
                self.speech_since = None;
                self.speech_ended = None;
                self.quiet_until = 0;
                self.set_shown(false)
            }
            _ => None,
        }
    }

    /// The microphone, muted, heard speech start or stop (the call's speaking state of what it would send).
    pub fn speech(&mut self, speaking: bool, now_ms: u64) -> Option<bool> {
        if speaking {
            if self.speech_since.is_none() || self.speech_ended.is_some() {
                self.speech_since = Some(now_ms);
            }
            self.speech_ended = None;
        } else if self.speech_since.is_some() && self.speech_ended.is_none() {
            self.speech_ended = Some(now_ms);
        }
        self.tick(now_ms)
    }

    /// The person closed the notice: not again for a good while.
    pub fn dismissed(&mut self, now_ms: u64) -> Option<bool> {
        self.quiet_until = now_ms + MUTED_DISMISSED_MS;
        self.set_shown(false)
    }

    /// Time passed: the notice shows once speech has gone on long enough, and goes a while after it stopped.
    pub fn tick(&mut self, now_ms: u64) -> Option<bool> {
        let Some(muted_since) = self.muted_since else { return self.set_shown(false) };
        if self.shown {
            if self.speech_ended.is_some_and(|ended| now_ms.saturating_sub(ended) >= MUTED_HIDE_AFTER_MS) {
                self.quiet_until = now_ms + MUTED_AGAIN_MS;
                self.speech_since = None;
                self.speech_ended = None;
                return self.set_shown(false);
            }
            return None;
        }
        let since = self.speech_since.filter(|_| self.speech_ended.is_none())?;
        let long_enough = now_ms.saturating_sub(since) >= MUTED_SPEECH_HOLD_MS;
        let after_grace = now_ms.saturating_sub(muted_since) >= MUTED_GRACE_MS;
        if long_enough && after_grace && now_ms >= self.quiet_until {
            return self.set_shown(true);
        }
        None
    }

    fn set_shown(&mut self, shown: bool) -> Option<bool> {
        (self.shown != shown).then(|| {
            self.shown = shown;
            shown
        })
    }
}

/// The raised hands of a call, in the order they were raised: by the time each raiser's client told (milliseconds
/// since the epoch, Talk's `raiseHand` `timestamp`), else when this client first saw the hand, the earlier first;
/// hands raised at the same moment in the order seen. A hand that stays up keeps its first time, whatever is told
/// again. The raisers' clocks may differ a little, as with Talk's web client, which orders them the same way.
#[derive(Clone, Debug, Default)]
pub struct RaisedHands {
    /// Who, when raised, and the order seen.
    hands: Vec<(String, i64, u64)>,
    seen: u64,
}

impl RaisedHands {
    /// Raises `key`'s hand (`raised_at`: as told, `None` or 0 when not told, then `now_ms`) or lowers it (`raised`
    /// false). Whether the order changed.
    pub fn set(&mut self, key: &str, raised: bool, raised_at: Option<i64>, now_ms: i64) -> bool {
        let known = self.hands.iter().position(|(hand, ..)| hand == key);
        match (raised, known) {
            (true, None) => {
                self.seen += 1;
                let at = raised_at.filter(|at| *at > 0).unwrap_or(now_ms);
                self.hands.push((key.to_string(), at, self.seen));
                self.hands.sort_by_key(|(_, at, seen)| (*at, *seen));
                true
            }
            (false, Some(index)) => {
                self.hands.remove(index);
                true
            }
            _ => false,
        }
    }

    /// The hands as a call's participants tell them now (`raised`: each key whose hand is up, with its time as told):
    /// new ones added, lowered ones and those who left taken out. Whether the order changed.
    pub fn sync<'a>(&mut self, raised: impl IntoIterator<Item = (&'a str, Option<i64>)>, keep: impl Fn(&str) -> bool, now_ms: i64) -> bool {
        let raised: Vec<(&str, Option<i64>)> = raised.into_iter().collect();
        let before = self.hands.len();
        self.hands.retain(|(hand, ..)| keep(hand) || raised.iter().any(|(key, _)| key == hand));
        let mut changed = self.hands.len() != before;
        for (key, at) in raised {
            changed |= self.set(key, true, at, now_ms);
        }
        changed
    }

    /// `key`'s place in the order, from 1, and how many hands are up.
    pub fn position(&self, key: &str) -> Option<(usize, usize)> {
        self.hands.iter().position(|(hand, ..)| hand == key).map(|index| (index + 1, self.hands.len()))
    }

    /// The keys with a hand up, first raised first.
    pub fn order(&self) -> Vec<&str> {
        self.hands.iter().map(|(hand, ..)| hand.as_str()).collect()
    }

    pub fn is_empty(&self) -> bool {
        self.hands.is_empty()
    }
}

/// A raised hand's words beside its number: "Hand 2 of 3", or "Hand raised" when it is the only one.
pub fn hand_tooltip(position: usize, count: usize) -> String {
    // Translators: the tooltip of a raised hand in a call. {position} is its place in the order the hands went up.
    if count <= 1 { tr("Hand raised").to_string() } else { fill(tr("Hand {position} of {count}"), &[("position", &position), ("count", &count)]) }
}

/// How long after a hand is said another one joins its toast rather than making one of its own.
pub const HAND_TOAST_GATHERS_MS: i64 = 5_000;

/// A short toast when others raise their hands: "Alice raised a hand", "Alice and Bob raised their hands". Not for
/// one's own (the app leaves it out of what it gives), and not for the hands that were up when this client joined:
/// the first participants it hears of are taken as they are, and a hand whose raiser's clock says it went up before
/// the join is not said either. Hands raised within [`HAND_TOAST_GATHERS_MS`] of the last one said are said together,
/// in one toast that grows, so several hands going up at once are one toast, not a flood. A hand lowered and raised
/// again is said again. Once every hand a toast names is down again, the toast is moot ([`HandToast::all_lowered`]):
/// one still waiting behind another toast would say what is no longer so.
#[derive(Clone, Debug)]
pub struct HandToast {
    joined_ms: i64,
    /// The hands up when last told, by key; `None` until the first participants.
    up: Option<Vec<String>>,
    /// The names in the toast now, the keys of their hands, and when the last of them was said.
    said: Vec<String>,
    said_keys: Vec<String>,
    said_at: Option<i64>,
}

impl HandToast {
    /// `joined_ms`: when this client joined the call, on the same clock as the raisers' times.
    pub fn new(joined_ms: i64) -> Self {
        Self { joined_ms, up: None, said: Vec::new(), said_keys: Vec::new(), said_at: None }
    }

    /// The others' hands up now (key, name, when raised as told), as each update of the participants tells them.
    /// Answers the toast's words when a hand went up since the last update: a new toast, or the one showing grown
    /// (the app shows it again or changes its title while it shows).
    pub fn update(&mut self, raised: &[(&str, &str, Option<i64>)], now_ms: i64) -> Option<String> {
        let keys: Vec<String> = raised.iter().map(|(key, ..)| key.to_string()).collect();
        let before = self.up.replace(keys)?;
        let new: Vec<(&str, &str)> = raised
            .iter()
            .filter(|(key, ..)| !before.iter().any(|known| known == key))
            .filter(|(.., at)| at.is_none_or(|at| at <= 0 || at >= self.joined_ms))
            .map(|(key, name, _)| (*key, *name))
            .collect();
        if new.is_empty() {
            return None;
        }
        if self.said_at.is_none_or(|at| now_ms - at > HAND_TOAST_GATHERS_MS) {
            self.said.clear();
            self.said_keys.clear();
        }
        for (key, name) in new {
            if !self.said.iter().any(|said| said == name) {
                self.said.push(name.to_string());
            }
            if !self.said_keys.iter().any(|said| said == key) {
                self.said_keys.push(key.to_string());
            }
        }
        self.said_at = Some(now_ms);
        Some(hands_raised(&self.said))
    }

    /// Whether every hand the last toast named is down again, as the last update told: the app drops that toast then,
    /// rather than show it late behind another one.
    pub fn all_lowered(&self) -> bool {
        let up = self.up.as_deref().unwrap_or_default();
        !self.said_keys.is_empty() && !self.said_keys.iter().any(|key| up.contains(key))
    }
}

/// "Alice raised a hand", "Alice and Bob raised their hands", "Alice, Bob and Carol raised their hands", "Alice and
/// 3 others raised their hands".
pub fn hands_raised(names: &[String]) -> String {
    match names {
        [] => String::new(),
        // Translators: a toast in a call. {one}, {two} and {three} are participants' names.
        [one] => fill(tr("{one} raised a hand"), &[("one", one)]),
        [one, two] => fill(tr("{one} and {two} raised their hands"), &[("one", one), ("two", two)]),
        [one, two, three] => fill(tr("{one}, {two} and {three} raised their hands"), &[("one", one), ("two", two), ("three", three)]),
        // Translators: a toast in a call. {one} is a participant's name, {count} how many more raised a hand.
        [one, rest @ ..] => fill(tr_n("{one} and {count} other raised their hands", "{one} and {count} others raised their hands", rest.len() as u64), &[("one", one), ("count", &rest.len())]),
    }
}

/// Talk's own reactions in a call, for a server that does not list them (`config => call => supported-reactions`).
pub const DEFAULT_REACTIONS: [&str; 12] = ["❤️", "🎉", "👏", "👋", "👍", "👎", "🔥", "😂", "🤩", "🤔", "😲", "😥"];

/// At most this many reactions float over a call's stage at once; more are not shown, so a burst cannot bury it.
pub const REACTIONS_AT_ONCE: usize = 12;

/// The reactions the server takes in a call (its Talk capabilities' `config`, `call => supported-reactions`), in its
/// order, else Talk's own list ([`DEFAULT_REACTIONS`]).
pub fn reactions(config: &serde_json::Value) -> Vec<String> {
    config
        .pointer("/call/supported-reactions")
        .and_then(|value| value.as_array())
        .map(|list| list.iter().filter_map(|emoji| emoji.as_str().filter(|emoji| !emoji.is_empty()).map(str::to_string)).collect::<Vec<_>>())
        .filter(|list| !list.is_empty())
        .unwrap_or_else(|| DEFAULT_REACTIONS.iter().map(|emoji| emoji.to_string()).collect())
}

/// What a screen reader hears as someone's reaction floats over the call: "Bob reacted with 👍".
pub fn reaction_spoken(name: &str, emoji: &str) -> String {
    // Translators: what a screen reader says when someone sends a reaction in a call. {name} is theirs, {emoji} the
    // reaction.
    fill(tr("{name} reacted with {emoji}"), &[("name", &name), ("emoji", &emoji)])
}

/// Whether the server offers live transcription in its calls (its Talk capabilities' `config`, `call =>
/// live-transcription`): the call window's switch shows only then.
pub fn live_transcription(config: &serde_json::Value) -> bool {
    config.pointer("/call/live-transcription").and_then(serde_json::Value::as_bool).unwrap_or(false)
}

/// A line of live transcription as the call window shows it: who said it and what ("Bob: Good morning"; "You: ..."
/// for one's own, `own`), the text alone while the speaker's name is not known.
pub fn caption(speaker: Option<&str>, own: bool, text: &str) -> String {
    // Translators: oneself, before the caption of what one said in a call's live transcription.
    let name = if own { Some(tr("You")) } else { speaker.filter(|name| !name.trim().is_empty()) };
    match name {
        // Translators: a line of a call's live transcription: who spoke, and what they said.
        Some(name) => fill(tr("{name}: {text}"), &[("name", &name), ("text", &text)]),
        None => text.to_string(),
    }
}

/// The steps a shared screen in a window of its own zooms by, as a share of the screen's own pixels.
pub const ZOOM_STEPS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];

/// The zoom one step in or out from `now` (the scale shown), where `fit` is the scale that fits the window: `None`
/// fits it again. Out past the fit is the fit; in past the last step stays at `zoom`, the zoom chosen (`None` while
/// fitted).
pub fn zoom_step(now: f64, fit: f64, zoom: Option<f64>, inwards: bool) -> Option<f64> {
    match inwards {
        true => ZOOM_STEPS.iter().copied().find(|step| *step > now * 1.01).or(zoom),
        false => ZOOM_STEPS.iter().rev().copied().find(|step| *step < now * 0.99).filter(|step| *step > fit * 1.01),
    }
}

/// What a shared screen's zoom says: "Fit" while fitted (pressing it fits again), else its percentage ("150%").
pub fn zoom_label(zoom: Option<f64>) -> String {
    match zoom {
        // Translators: a button that fits a shared screen to its window; it shows the zoom's percentage otherwise.
        None => tr("Fit").to_string(),
        Some(zoom) => format!("{}%", (zoom * 100.0).round()),
    }
}

/// Push to talk: while a key is held in the call's window, a muted microphone is on, and letting go (or the window
/// losing the focus) mutes it again. A key held while the microphone is on does nothing, and the key repeating
/// while held is one press.
#[derive(Clone, Debug, Default)]
pub struct PushToTalk {
    held: bool,
}

impl PushToTalk {
    /// The key went down; true when the microphone is to be turned on now.
    pub fn press(&mut self, muted: bool) -> bool {
        if self.held || !muted {
            return false;
        }
        self.held = true;
        true
    }

    /// The key came up, or the window lost the focus; true when the microphone is to be muted again.
    pub fn release(&mut self) -> bool {
        std::mem::take(&mut self.held)
    }

    pub fn is_held(&self) -> bool {
        self.held
    }
}

/// What this client shares, as far as the platform tells.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Shared {
    /// A whole screen.
    Screen,
    /// A window, by its app's name or its title where the platform tells it.
    Window(Option<String>),
}

impl Shared {
    /// What the call says while sharing: "Sharing Your Screen", "Sharing Keynote", "Sharing a Window".
    pub fn title(&self) -> String {
        match self {
            // Translators: the title of a call's window while one shares one's whole screen.
            Shared::Screen => tr("Sharing Your Screen").to_string(),
            // Translators: the title of a call's window while one shares a window. {name} is its app's name or title.
            Shared::Window(Some(name)) if !name.trim().is_empty() => fill(tr("Sharing {name}"), &[("name", &name.trim())]),
            Shared::Window(_) => tr("Sharing a Window").to_string(),
        }
    }
}

/// The server's recording of the call, as the call window shows it (`talk_api::signaling::recording`): a mark in
/// its title bar or header while it starts, runs or failed, and nothing otherwise. Recording is a privacy matter, so
/// both apps show every state and a screen reader hears each change.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Recording {
    #[default]
    Off,
    /// A moderator started it and the recording server has not said it runs yet.
    Starting,
    /// The server records the call, its video or its audio alone.
    On,
    /// The recording server reported an error: nothing is recorded.
    Failed,
}

impl Recording {
    /// The state a recording status from Talk (the conversation's `callRecording`, the signaling's `recording`
    /// message) stands for; an unknown one shows as recording, the side a privacy mark errs on.
    pub fn from_status(status: u8) -> Self {
        use talk_api::signaling::recording;
        match status {
            recording::NONE => Recording::Off,
            recording::STARTING_VIDEO | recording::STARTING_AUDIO => Recording::Starting,
            recording::FAILED => Recording::Failed,
            _ => Recording::On,
        }
    }

    /// The small call window's and the compact view's badge: while it records or is about to, not once it failed.
    pub fn badge(self) -> bool {
        matches!(self, Recording::Starting | Recording::On)
    }

    /// The mark's words: "Recording", "Recording Soon", "Recording Failed"; empty while off.
    pub fn label(self) -> &'static str {
        match self {
            Recording::Off => "",
            // Translators: the mark in a call's header while the server records the call, and its tooltip.
            Recording::On => tr("Recording"),
            // Translators: the mark in a call's header while the call's recording is starting.
            Recording::Starting => tr("Recording Soon"),
            // Translators: the mark in a call's header once the call's recording failed; it records nothing.
            Recording::Failed => tr("Recording Failed"),
        }
    }

    /// The mark's tooltip, which a screen reader also hears as the state changes; empty while off.
    pub fn tooltip(self) -> &'static str {
        match self {
            Recording::Off => "",
            // Translators: the tooltip of the mark in a call's header while the server records the call, also said
            // by a screen reader when a recording starts.
            Recording::On => tr("This call is being recorded"),
            // Translators: the tooltip of the mark in a call's header while its recording starts, also said by a
            // screen reader.
            Recording::Starting => tr("The recording of this call is starting"),
            // Translators: the tooltip of the mark in a call's header once its recording failed, also said by a
            // screen reader.
            Recording::Failed => tr("The recording of this call stopped with an error"),
        }
    }

    /// What a screen reader hears as the recording goes from `before` to `now`: the new state's tooltip, or that it
    /// stopped. Joining a call that is recorded counts as a change from off, so it is said then too.
    pub fn announcement(before: Recording, now: Recording) -> Option<&'static str> {
        match (before, now) {
            _ if before == now => None,
            (Recording::Failed, Recording::Off) => None,
            // Translators: said by a screen reader when the server stops recording the call.
            (_, Recording::Off) => Some(tr("The recording of this call stopped")),
            _ => Some(now.tooltip()),
        }
    }
}

/// What holds a call's controls up over video, as FaceTime's do and the Mac's call window and Linux's call window
/// have them (docs/mac-design.md, "The call window"; DESIGN.md, "The call window").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ControlsHeld {
    /// A menu or popover of the controls is open.
    pub menu_open: bool,
    /// The keyboard is in the controls (the focus there, shown as keyboard focus).
    pub keyboard_inside: bool,
    /// A screen reader runs (Orca, VoiceOver): the controls stay where it found them.
    pub screen_reader: bool,
    /// The controls say something besides their buttons: live transcription's line, a status line, what is shared.
    pub saying: bool,
    /// The pointer rests on the controls (Linux's floating pill over video), not moving.
    pub pointer_on: bool,
}

/// Whether the call's controls hide, [`crate::mini_call::CONTROLS_HIDE_MS`] after the pointer last moved, a key was
/// pressed or the window came forward (each shows them again): only while someone's video or a shared screen shows,
/// and nothing holds them up.
pub fn controls_hide(video: bool, held: ControlsHeld) -> bool {
    let ControlsHeld { menu_open, keyboard_inside, screen_reader, saying, pointer_on } = held;
    video && !(menu_open || keyboard_inside || screen_reader || saying || pointer_on)
}

/// Whether the call's controls float over the stage's foot (DESIGN.md, "The call window"): while someone's video or a
/// shared screen shows, unless something at the stage's foot would sit under them, the grid's pages or the strip of
/// people under the stage (a tile clicked onto the stage, a shared screen with the strip below); then they sit under
/// the stage, as without video.
pub fn controls_float(video: bool, pages: bool, strip_below: bool) -> bool {
    video && !pages && !strip_below
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_transcription_is_offered_where_the_server_says_and_its_lines_name_the_speaker() {
        assert!(live_transcription(&serde_json::json!({"call": {"live-transcription": true}})));
        assert!(!live_transcription(&serde_json::json!({"call": {}})));
        assert_eq!(caption(Some("Bob"), false, "Good morning"), "Bob: Good morning");
        assert_eq!(caption(Some("Bob"), true, "Hello"), "You: Hello");
        assert_eq!(caption(None, false, "Hello"), "Hello");
        assert_eq!(caption(Some(" "), false, "Hello"), "Hello");
    }

    #[test]
    fn a_shared_screen_zooms_by_steps_from_the_fit() {
        // Fitted at 0.8: in goes to the next step past it, out from there comes back to the fit.
        assert_eq!(zoom_step(0.8, 0.8, None, true), Some(1.0));
        assert_eq!(zoom_step(1.0, 0.8, Some(1.0), false), None);
        assert_eq!(zoom_step(2.0, 0.8, Some(2.0), false), Some(1.5));
        // At the last step, in stays there.
        assert_eq!(zoom_step(4.0, 0.8, Some(4.0), true), Some(4.0));
        // Out never goes below the fit: from 0.5 with the fit at 0.3, the next step (0.25) is past it, so it fits.
        assert_eq!(zoom_step(0.5, 0.3, Some(0.5), false), None);
        assert_eq!(zoom_label(None), "Fit");
        assert_eq!(zoom_label(Some(1.5)), "150%");
    }

    #[test]
    fn a_recording_shows_every_state_and_each_change_is_said() {
        use talk_api::signaling::recording;
        let states = [recording::NONE, recording::VIDEO, recording::AUDIO, recording::STARTING_VIDEO, recording::STARTING_AUDIO, recording::FAILED, 9].map(Recording::from_status);
        assert_eq!(states, [Recording::Off, Recording::On, Recording::On, Recording::Starting, Recording::Starting, Recording::Failed, Recording::On]);
        assert_eq!(states.map(Recording::label), ["", "Recording", "Recording", "Recording Soon", "Recording Soon", "Recording Failed", "Recording"]);
        assert_eq!(states.map(Recording::badge), [false, true, true, true, true, false, true], "no badge once it failed");
        let said = |before, now| Recording::announcement(before, now);
        assert_eq!(said(Recording::Off, Recording::Starting), Some("The recording of this call is starting"));
        assert_eq!(said(Recording::Starting, Recording::On), Some("This call is being recorded"));
        assert_eq!(said(Recording::Off, Recording::On), Some("This call is being recorded"), "joining a recorded call");
        assert_eq!(said(Recording::On, Recording::Off), Some("The recording of this call stopped"));
        assert_eq!(said(Recording::Starting, Recording::Failed), Some("The recording of this call stopped with an error"));
        assert_eq!(said(Recording::Failed, Recording::Off), None, "a failed one already said it stopped");
        assert_eq!(said(Recording::On, Recording::On), None);
    }

    #[test]
    fn the_controls_float_over_video_unless_the_pages_or_the_strip_are_under_them() {
        assert!(controls_float(true, false, false));
        assert!(!controls_float(false, false, false), "no video: under the stage");
        assert!(!controls_float(true, true, false), "the grid's pages");
        assert!(!controls_float(true, false, true), "the strip under the stage");
    }

    #[test]
    fn the_controls_hide_over_video_unless_something_holds_them() {
        assert!(controls_hide(true, ControlsHeld::default()));
        assert!(!controls_hide(false, ControlsHeld::default()), "no video: they stay");
        for held in [
            ControlsHeld { menu_open: true, ..Default::default() },
            ControlsHeld { keyboard_inside: true, ..Default::default() },
            ControlsHeld { screen_reader: true, ..Default::default() },
            ControlsHeld { saying: true, ..Default::default() },
            ControlsHeld { pointer_on: true, ..Default::default() },
        ] {
            assert!(!controls_hide(true, held), "{held:?}");
        }
    }

    #[test]
    fn the_sheet_shows_when_starting_or_where_consent_is_asked() {
        assert!(shows_sheet(Entry::Start, false));
        assert!(!shows_sheet(Entry::Answer, false));
        assert!(!shows_sheet(Entry::Move, false));
        assert!(shows_sheet(Entry::Answer, true));
        assert!(shows_sheet(Entry::Move, true));
        assert_eq!(join_label(true), "Agree and Join");
        assert_eq!(join_label(false), "Join");
        let choices = JoinChoices::new(true, None, Some("Headset".into()), None);
        assert!(!choices.muted && choices.camera);
        assert!(!JoinChoices::new(false, None, None, None).camera);
    }

    /// Muted at 0, then speech from `start` for `length` ms, ticking every second until `until`; when it showed and
    /// went.
    fn run(notice: &mut MutedNotice, start: u64, length: u64, until: u64) -> Vec<(u64, bool)> {
        let mut changes = Vec::new();
        let mut now = start;
        if let Some(shown) = notice.speech(true, now) {
            changes.push((now, shown));
        }
        while now < until {
            now += 100;
            let change = if now == start + length { notice.speech(false, now) } else if now.is_multiple_of(1000) { notice.tick(now) } else { None };
            if let Some(shown) = change {
                changes.push((now, shown));
            }
        }
        changes
    }

    #[test]
    fn speech_while_muted_shows_after_a_hold_off_and_goes_after() {
        let mut notice = MutedNotice::default();
        assert_eq!(notice.muted(true, 0), None);
        // Talking for six seconds, from ten seconds in: shown two seconds in, gone four after it stopped.
        assert_eq!(run(&mut notice, 10_000, 6_000, 30_000), vec![(12_000, true), (20_000, false)]);
    }

    #[test]
    fn a_cough_does_not_count() {
        let mut notice = MutedNotice::default();
        notice.muted(true, 0);
        // The speaking state of a cough lasts about a second.
        assert_eq!(run(&mut notice, 10_000, 1_100, 20_000), vec![]);
    }

    #[test]
    fn not_at_once_after_muting() {
        let mut notice = MutedNotice::default();
        notice.muted(true, 0);
        // Still talking as Mute is pressed: nothing until three seconds after muting.
        assert_eq!(run(&mut notice, 0, 5_000, 5_000), vec![(3_000, true)]);
    }

    #[test]
    fn not_again_for_a_while() {
        let mut notice = MutedNotice::default();
        notice.muted(true, 0);
        assert_eq!(run(&mut notice, 10_000, 3_000, 20_000), vec![(12_000, true), (17_000, false)]);
        // Gone by itself: not within a minute of going.
        assert_eq!(run(&mut notice, 30_000, 10_000, 45_000), vec![]);
        assert_eq!(run(&mut notice, 80_000, 3_000, 90_000), vec![(82_000, true), (87_000, false)]);
        // Dismissed: not for five minutes.
        assert_eq!(run(&mut notice, 150_000, 3_000, 152_000), vec![(152_000, true)]);
        assert_eq!(notice.dismissed(152_000), Some(false));
        assert_eq!(run(&mut notice, 200_000, 10_000, 215_000), vec![]);
        assert_eq!(run(&mut notice, 460_000, 3_000, 470_000), vec![(462_000, true), (467_000, false)]);
    }

    #[test]
    fn unmuting_hides_it_and_ends_the_hold_off() {
        let mut notice = MutedNotice::default();
        notice.muted(true, 0);
        assert_eq!(run(&mut notice, 10_000, 3_000, 12_000), vec![(12_000, true)]);
        assert_eq!(notice.dismissed(12_500), Some(false));
        assert_eq!(notice.muted(false, 13_000), None);
        notice.muted(true, 20_000);
        assert_eq!(run(&mut notice, 30_000, 3_000, 32_000), vec![(32_000, true)]);
        assert_eq!(notice.muted(false, 32_500), Some(false));
        // Unmuted, speech does nothing.
        assert_eq!(run(&mut notice, 40_000, 5_000, 50_000), vec![]);
    }

    #[test]
    fn hands_are_ordered_by_when_they_went_up() {
        let mut hands = RaisedHands::default();
        assert!(hands.set("carol", true, Some(3_000), 10_000));
        assert!(hands.set("alice", true, Some(1_000), 10_000));
        // Not told: when it was seen.
        assert!(hands.set("bob", true, None, 2_000));
        assert_eq!(hands.order(), ["alice", "bob", "carol"]);
        assert_eq!(hands.position("carol"), Some((3, 3)));
        // Told again (to a newcomer, say) keeps the first time.
        assert!(!hands.set("alice", true, Some(9_000), 10_000));
        assert_eq!(hands.position("alice"), Some((1, 3)));
        // Lowered: the others move up.
        assert!(hands.set("alice", false, None, 10_000));
        assert_eq!(hands.position("bob"), Some((1, 2)));
        assert_eq!(hands.position("alice"), None);
        // Raised again: last.
        assert!(hands.set("alice", true, Some(11_000), 11_000));
        assert_eq!(hands.order(), ["bob", "carol", "alice"]);
        assert_eq!(hand_tooltip(1, 1), "Hand raised");
        assert_eq!(hand_tooltip(2, 3), "Hand 2 of 3");
    }

    #[test]
    fn hands_follow_the_participants() {
        let mut hands = RaisedHands::default();
        assert!(hands.sync([("a", Some(1)), ("b", Some(2))], |_| false, 0));
        assert!(!hands.sync([("a", Some(1)), ("b", Some(2))], |_| false, 0));
        // B lowered, own kept outside the list.
        assert!(hands.set("own", true, Some(5), 5));
        assert!(hands.sync([("a", Some(1))], |key| key == "own", 6));
        assert_eq!(hands.order(), ["a", "own"]);
        assert!(hands.sync([], |key| key == "own", 7));
        assert_eq!(hands.order(), ["own"]);
        assert!(!hands.is_empty());
    }

    #[test]
    fn push_to_talk_unmutes_while_held() {
        let mut talk = PushToTalk::default();
        assert!(talk.press(true));
        // The key repeats while held.
        assert!(!talk.press(false));
        assert!(talk.is_held());
        assert!(talk.release());
        assert!(!talk.release());
        // Not muted: the key does nothing.
        assert!(!talk.press(false));
        assert!(!talk.release());
    }

    #[test]
    fn what_is_shared_is_said() {
        assert_eq!(Shared::Screen.title(), "Sharing Your Screen");
        assert_eq!(Shared::Window(Some("Keynote".into())).title(), "Sharing Keynote");
        assert_eq!(Shared::Window(None).title(), "Sharing a Window");
        assert_eq!(Shared::Window(Some(" ".into())).title(), "Sharing a Window");
    }

    #[test]
    fn a_raised_hand_is_said_once_and_hands_together_share_a_toast() {
        let mut toast = HandToast::new(1_000);
        assert_eq!(toast.update(&[("s1", "Alice", Some(500))], 2_000), None, "up before joining: the first update is taken as it is");
        assert_eq!(toast.update(&[("s1", "Alice", Some(500))], 3_000), None);
        assert_eq!(toast.update(&[("s1", "Alice", Some(500)), ("s2", "Bob", Some(3_500))], 4_000).as_deref(), Some("Bob raised a hand"));
        assert_eq!(
            toast.update(&[("s1", "Alice", Some(500)), ("s2", "Bob", Some(3_500)), ("s3", "Carol", None)], 5_000).as_deref(),
            Some("Bob and Carol raised their hands"),
            "within a few seconds: the toast grows"
        );
        assert_eq!(toast.update(&[("s1", "Alice", Some(500)), ("s3", "Carol", None)], 6_000), None, "a hand lowered says nothing");
        assert_eq!(
            toast.update(&[("s1", "Alice", Some(500)), ("s3", "Carol", None), ("s2", "Bob", Some(30_000))], 30_000).as_deref(),
            Some("Bob raised a hand"),
            "raised again, later: a toast of its own"
        );
    }

    #[test]
    fn a_toast_is_moot_once_every_hand_it_names_is_down() {
        let mut toast = HandToast::new(1_000);
        assert!(!toast.all_lowered(), "no toast yet");
        toast.update(&[], 2_000);
        toast.update(&[("s1", "Alice", None), ("s2", "Bob", None)], 3_000);
        assert!(!toast.all_lowered());
        toast.update(&[("s2", "Bob", None)], 3_500);
        assert!(!toast.all_lowered(), "Bob's hand is still up");
        toast.update(&[("s3", "Carol", Some(500))], 4_000);
        assert!(toast.all_lowered(), "both down; Carol's hand, up before the join, is not in the toast");
        assert_eq!(toast.update(&[("s3", "Carol", Some(500)), ("s1", "Alice", None)], 20_000).as_deref(), Some("Alice raised a hand"));
        assert!(!toast.all_lowered(), "a new toast, its hand up");
    }

    #[test]
    fn a_hand_told_as_raised_before_the_join_is_not_said() {
        let mut toast = HandToast::new(10_000);
        assert_eq!(toast.update(&[], 10_500), None);
        assert_eq!(toast.update(&[("s1", "Alice", Some(9_000))], 11_000), None, "a late participants update of an old hand");
        assert_eq!(toast.update(&[("s1", "Alice", Some(9_000)), ("s2", "Bob", Some(0))], 12_000).as_deref(), Some("Bob raised a hand"));
    }

    #[test]
    fn many_hands_are_counted() {
        let names: Vec<String> = ["Alice", "Bob", "Carol", "Dave"].iter().map(|name| name.to_string()).collect();
        assert_eq!(hands_raised(&names[..3]), "Alice, Bob and Carol raised their hands");
        assert_eq!(hands_raised(&names), "Alice and 3 others raised their hands");
    }

    #[test]
    fn the_reactions_are_the_servers_else_talks_own() {
        let listed = serde_json::json!({"call": {"supported-reactions": ["👍", "", "🎉"]}});
        assert_eq!(reactions(&listed), ["👍", "🎉"]);
        for none in [serde_json::json!({}), serde_json::json!({"call": {"supported-reactions": []}}), serde_json::json!({"call": {"supported-reactions": "👍"}})] {
            assert_eq!(reactions(&none), DEFAULT_REACTIONS, "{none}");
        }
        assert_eq!(reaction_spoken("Bob", "👍"), "Bob reacted with 👍");
    }
}
