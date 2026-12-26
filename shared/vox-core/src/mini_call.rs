//! The call kept in reach while it is out of sight (DESIGN.md, "Compact View"; docs/mac-design.md, "The mini
//! window"), as pure rules both apps share. The same need is met with each platform's own means: the Mac floats a
//! small panel over everything, and GNOME, which lets no app float or place a window, has the call window's Compact
//! View, the top bar icon's menu and a global mute key.
//!
//! - **When the mini window shows** ([`wanted`], [`MiniShows`]): from where the call's own view is (closed,
//!   minimised, hidden, covered, on another Space), whether this client shares, whether the main window shows the
//!   call's conversation (should the call ever live there, ROADMAP.md, M4, "Where a call lives"), and the person's
//!   setting. A closed call window always leaves it, and so does sharing, so a call is never on unseen and a share
//!   never runs without its Stop in reach. Covered or on another Space counts after [`COVERED_HOLD_MS`], so a window
//!   passing over the call does not make it blink.
//! - **Who is on its stage** ([`ActiveSpeaker`], used by `call_layout::LayoutState::mini_stage`): a shared screen,
//!   else the pinned person, else the active speaker, who takes the stage after [`SPEECH_TO_SWITCH_MS`] of speech and
//!   holds it at least [`STAGE_HOLD_MS`], else the first of the others (their picture where their camera is off).
//! - **Its line** ([`line`]): one state, the most pressing first: the call ended (and who ended it), reconnecting,
//!   what this client shares, joining, "Still in the call" the first time, then the stage's name.
//! - **Its badges** ([`Badges`]): muted, the raised hands' count, recording, and the call's chat unread.
//! - **What a screen reader hears** ([`announcement`]): muting, sharing and the end, as they change.
//! - **One's own share, previewed** ([`own_share_size`], [`OWN_SHARE_EVERY_MS`], [`own_share_label`]): while this
//!   client shares, a small picture of what the others see in the upper right corner (the badges have the upper left,
//!   the controls the foot), so a wrong window or a private one shared is seen at once. A few pictures a second, as
//!   it is a check, not a second stage, and none while the small window does not show.
//! - **Where the Mac's panel goes** ([`Corner`], [`Place`]): the nearest corner on release, clear of the Dock and the
//!   menu bar, 16:9 from [`MIN_WIDTH`] to [`MAX_WIDTH`] points.
//!
//! The apps feed these what happened, with the time in milliseconds of a clock of their own, and show what they say.

use crate::i18n::{fill, tr, tr_n};
use crate::talk_api::chat::Message;

/// Covered by other windows, or on another Space, for this long (milliseconds) before the mini window shows: a window
/// dragged over the call, or Mission Control's animation, does not make it blink.
pub const COVERED_HOLD_MS: u64 = 1_000;
/// After the call ends without this client leaving, the mini window says so for this long, then goes.
pub const ENDED_SHOWN_MS: u64 = 3_000;
/// Speaking this long (milliseconds, of the call's speaking state) takes the stage from whoever has it.
pub const SPEECH_TO_SWITCH_MS: u64 = 1_500;
/// Whoever takes the stage keeps it at least this long, so two people talking over each other do not make it flicker.
pub const STAGE_HOLD_MS: u64 = 3_000;
/// The controls hide this long after the pointer last moved over the mini window or the compact view, and over video
/// in the call window (`call_basics::controls_hide`).
pub const CONTROLS_HIDE_MS: u64 = 3_000;

/// Where the call's own view is, as the platform tells it: the call window today, or the main window should the call
/// live there (M4's option 2; [`Home`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CallView {
    /// On screen, at least partly.
    Shown,
    /// Closed, while the call goes on (the Mac's ⌘W keeps the call).
    Closed,
    /// In the Dock or minimised.
    Minimised,
    /// The app hidden (⌘H), or the window ordered out.
    Hidden,
    /// Fully covered by other windows.
    Covered,
    /// On a Space that is not shown, or in another app's full screen.
    OtherSpace,
    /// A thumbnail in Stage Manager's strip, which shows the call already.
    StageStrip,
}

/// Where the call lives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Home {
    /// A window of its own (both apps today).
    OwnWindow,
    /// In the main window, in the conversation's place (M4's option 2): shown only while that window shows the
    /// call's conversation.
    MainWindow { conversation_shown: bool },
}

/// What decides whether the mini window shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub view: CallView,
    pub home: Home,
    /// This client shares its screen or a window.
    pub sharing: bool,
    /// The Mac's Show When the Call Is Hidden (on by default): off, a minimised, hidden, covered or far call does not
    /// leave it. A closed window, another conversation in the main window and sharing always do.
    pub when_hidden: bool,
}

/// Whether the mini window shows now, the moment's answer without [`COVERED_HOLD_MS`] ([`MiniShows`] adds it).
pub fn wanted(seen: Seen) -> bool {
    match seen.view {
        CallView::Shown => matches!(seen.home, Home::MainWindow { conversation_shown: false }),
        CallView::Closed => true,
        CallView::StageStrip => false,
        CallView::Minimised | CallView::Hidden | CallView::Covered | CallView::OtherSpace => seen.sharing || seen.when_hidden,
    }
}

/// Whether the mini window shows, with the hold for a covered or far call: told each change of what decides it, and
/// the time now and then while a hold runs (`tick`); each answers the new visibility when it changed. Back on screen,
/// the call's view takes over at once.
#[derive(Clone, Debug, Default)]
pub struct MiniShows {
    shown: bool,
    /// Since when it has been wanted while covered or far, waiting out the hold.
    waiting_since: Option<u64>,
    seen: Option<Seen>,
}

impl MiniShows {
    pub fn is_shown(&self) -> bool {
        self.shown
    }

    /// What decides it changed (or was told again).
    pub fn update(&mut self, seen: Seen, now_ms: u64) -> Option<bool> {
        let held = matches!(seen.view, CallView::Covered | CallView::OtherSpace);
        let was_held = self.seen.is_some_and(|before| matches!(before.view, CallView::Covered | CallView::OtherSpace));
        self.seen = Some(seen);
        if !wanted(seen) {
            self.waiting_since = None;
            return self.set(false);
        }
        if !held || self.shown {
            self.waiting_since = None;
            return self.set(true);
        }
        if !was_held || self.waiting_since.is_none() {
            self.waiting_since = Some(now_ms);
        }
        self.tick(now_ms)
    }

    /// Time passed: a hold that ran out shows it.
    pub fn tick(&mut self, now_ms: u64) -> Option<bool> {
        let since = self.waiting_since?;
        if now_ms.saturating_sub(since) >= COVERED_HOLD_MS {
            self.waiting_since = None;
            return self.set(true);
        }
        None
    }

    /// The call is over: it goes, and nothing is waited for.
    pub fn reset(&mut self) -> Option<bool> {
        self.waiting_since = None;
        self.seen = None;
        self.set(false)
    }

    /// Whether a hold is running, so the app ticks.
    pub fn is_waiting(&self) -> bool {
        self.waiting_since.is_some()
    }

    fn set(&mut self, shown: bool) -> Option<bool> {
        (self.shown != shown).then(|| {
            self.shown = shown;
            shown
        })
    }
}

/// The active speaker, for a stage of one tile (the mini window, the compact view): someone who speaks for
/// [`SPEECH_TO_SWITCH_MS`] takes the stage, and whoever has it keeps it at least [`STAGE_HOLD_MS`]; when nobody
/// speaks the last speaker stays. Told who speaks now each time the tiles change, or a second passes.
#[derive(Clone, Debug, Default)]
pub struct ActiveSpeaker {
    /// Who has the stage, and since when.
    current: Option<(String, u64)>,
    /// Those speaking now, each since when (their current stretch).
    speaking: Vec<(String, u64)>,
}

impl ActiveSpeaker {
    /// Who has the stage, given who speaks now (`speaking`, keys) and who is still in the call (`present`).
    pub fn update<'a>(&mut self, speaking: impl IntoIterator<Item = &'a str>, present: impl Fn(&str) -> bool, now_ms: u64) -> Option<&str> {
        let speaking: Vec<&str> = speaking.into_iter().collect();
        self.speaking.retain(|(key, _)| speaking.contains(&key.as_str()));
        for key in speaking {
            if !self.speaking.iter().any(|(known, _)| known == key) {
                self.speaking.push((key.to_string(), now_ms));
            }
        }
        if self.current.as_ref().is_some_and(|(key, _)| !present(key)) {
            self.current = None;
        }
        let held = self.current.as_ref().is_none_or(|(_, since)| now_ms.saturating_sub(*since) >= STAGE_HOLD_MS);
        if held {
            let current = self.current.clone();
            // While the one on the stage still speaks, only someone who started after they took it can take it, so two
            // people talking over each other do not swap every few seconds. Of those spoken long enough, the newest.
            let current_speaks = current.as_ref().is_some_and(|(key, _)| self.speaking.iter().any(|(speaking, _)| speaking == key));
            let next = self
                .speaking
                .iter()
                .filter(|(key, since)| {
                    let other = current.as_ref().is_none_or(|(current, _)| current != key);
                    let later = !current_speaks || current.as_ref().is_some_and(|(_, taken)| since >= taken);
                    other && later && present(key) && now_ms.saturating_sub(*since) >= SPEECH_TO_SWITCH_MS
                })
                .max_by_key(|(_, since)| *since)
                .map(|(key, _)| key.clone());
            if let Some(next) = next {
                self.current = Some((next, now_ms));
            }
        }
        self.current.as_ref().map(|(key, _)| key.as_str())
    }

    pub fn current(&self) -> Option<&str> {
        self.current.as_ref().map(|(key, _)| key.as_str())
    }
}

/// A participant's shared screen, by its sharer's name: "Bob's screen", or "Shared Screen" while the name is not known
/// (a guest without one, or names not fetched yet), never "'s screen".
pub fn screen_name(owner: &str) -> String {
    let owner = owner.trim();
    if owner.is_empty() {
        // Translators: a participant's shared screen in a call, while who shares it is not known.
        tr("Shared Screen").to_string()
    } else {
        // Translators: a participant's shared screen in a call. {name} is theirs.
        fill(tr("{name}'s screen"), &[("name", &owner)])
    }
}

/// The call's length as a clock: "0:05", "12:30", "1:02:03".
pub fn length(seconds: u64) -> String {
    if seconds >= 3600 {
        format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60)
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}

/// How the call ended without this client leaving, for the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    /// Someone ended it for everyone, by name where the conversation's newest message tells it ([`ender`]).
    ForEveryone(Option<String>),
    /// The connection to it was lost.
    Lost,
    /// It ended (the last other left, the server ended it).
    Ended,
}

impl Ending {
    /// From `vox_call`'s reason (`CallEvent::Ended`), as `calls::ended_words` reads it, and who ended it where known.
    pub fn from_reason(reason: &str, ender: Option<String>) -> Self {
        if reason == "ended for everyone" || ender.is_some() {
            Ending::ForEveryone(ender)
        } else if reason.starts_with("signaling") {
            Ending::Lost
        } else {
            Ending::Ended
        }
    }
}

/// Who ended the call for everyone, from the conversation's newest message: Talk writes `call_ended_everyone` with
/// the moderator as its actor.
pub fn ender(last_message: Option<&Message>) -> Option<String> {
    let message = last_message?;
    (message.system_message == "call_ended_everyone" && !message.actor_display_name.trim().is_empty()).then(|| message.actor_display_name.trim().to_string())
}

/// Where the call is, for the line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Joining,
    /// Joined, the first connection not up yet.
    Connecting,
    InCall,
    /// The HPB's connection is being taken up again.
    Reconnecting,
    Ended(Ending),
}

/// The mini window's and the compact view's line: its words, and whether it is said in red (this client's share, the
/// end), so one's own state shows at a glance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub alert: bool,
}

/// The line: one state, the most pressing first. `shared`: what this client shares, in `call_basics::Shared::title`'s
/// words; `stage`: the stage's name ("Bob", "Bob's screen"), none while nobody else is in the call (the conversation's
/// name, `conversation`, then); `explaining`: the first time the mini window shows in a call.
pub fn line(phase: &Phase, shared: Option<&str>, stage: Option<&str>, conversation: &str, explaining: bool) -> Line {
    let say = |text: &str, alert: bool| Line { text: text.to_string(), alert };
    match phase {
        Phase::Ended(Ending::ForEveryone(Some(name))) => {
            // Translators: the small call window's line after a moderator ended the call. {name} is theirs.
            Line { text: fill(tr("{name} ended the call"), &[("name", name)]), alert: true }
        }
        // Translators: the small call window's line after the call ended without one leaving it.
        Phase::Ended(Ending::ForEveryone(None) | Ending::Ended) => say(tr("Call ended"), true),
        // Translators: the small call window's line after the connection to the call was lost.
        Phase::Ended(Ending::Lost) => say(tr("Connection lost"), true),
        // Translators: the small call window's line while the connection to the call is taken up again.
        Phase::Reconnecting => say(tr("Reconnecting…"), false),
        _ if shared.is_some() => say(shared.unwrap_or_default(), true),
        // Translators: the small call window's line while joining a call.
        Phase::Joining => say(tr("Joining…"), false),
        // Translators: the small call window's line the first time it shows in a call, saying the call goes on.
        _ if explaining => say(tr("Still in the call"), false),
        // Translators: the small call window's line while a call's first connection comes up.
        Phase::Connecting if stage.is_none() => say(tr("Connecting…"), false),
        _ => say(stage.filter(|name| !name.trim().is_empty()).unwrap_or(conversation), false),
    }
}

/// The mini window's and the compact view's badges, beside the line: always shown while true, whether or not the
/// controls are.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Badges {
    pub muted: bool,
    /// How many hands are raised, one's own included.
    pub hands: usize,
    pub recording: bool,
    /// The call's conversation's unread messages, where the call's chat is not in view.
    pub unread: u32,
}

impl Badges {
    /// What a screen reader says for them together: "Muted, 2 raised hands, Recording, 3 unread messages"; empty when
    /// none shows.
    pub fn label(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if self.muted {
            parts.push(muted_label().to_string());
        }
        if self.hands > 0 {
            parts.push(hands_label(self.hands));
        }
        if self.recording {
            // Translators: a badge on the small call window while the call is recorded.
            parts.push(tr("Recording").to_string());
        }
        if self.unread > 0 {
            parts.push(unread_label(self.unread));
        }
        parts.join(", ")
    }
}

/// The muted badge's words.
pub fn muted_label() -> &'static str {
    // Translators: a badge on the small call window while one's own microphone is off.
    tr("Muted")
}

/// The raised hands badge's words: "1 raised hand", "3 raised hands".
pub fn hands_label(count: usize) -> String {
    // Translators: a badge on the small call window. {count} is how many hands are raised in the call.
    fill(tr_n("{count} raised hand", "{count} raised hands", count as u64), &[("count", &count)])
}

/// The unread badge's words: "1 unread message", "4 unread messages".
pub fn unread_label(count: u32) -> String {
    // Translators: the chat badge on the small call window. {count} is how many messages of the call's
    // conversation are unread; a click opens the chat.
    fill(tr_n("{count} unread message", "{count} unread messages", u64::from(count)), &[("count", &count)])
}

/// What a screen reader hears of the mini window and the compact view as they change: muted or not, a share starting
/// or ending, the call ending, reconnecting. `None` when nothing it says changed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Heard {
    pub muted: bool,
    pub sharing: Option<String>,
    pub ended: Option<String>,
    pub reconnecting: bool,
}

/// What to announce between two states, the most pressing first.
pub fn announcement(before: &Heard, now: &Heard) -> Option<String> {
    if now.ended.is_some() && now.ended != before.ended {
        return now.ended.clone();
    }
    if now.reconnecting && !before.reconnecting {
        return Some(tr("Reconnecting…").to_string());
    }
    if now.sharing != before.sharing {
        return match &now.sharing {
            Some(shared) => Some(shared.clone()),
            // Translators: said by a screen reader when one's own screen share ended.
            None => Some(tr("Stopped sharing").to_string()),
        };
    }
    if now.muted != before.muted {
        // Translators: said by a screen reader when one's own microphone turned on in a call.
        return Some(if now.muted { muted_label() } else { tr("Microphone on") }.to_string());
    }
    None
}

/// How often one's own share's preview takes a new picture (five a second): enough to see what is shared and that it
/// moves, at a fraction of a stage's cost.
pub const OWN_SHARE_EVERY_MS: u64 = 200;

/// The preview of one's own share in a small window `window_width` wide: a quarter of it and more (72 to 160 points or
/// pixels), in the share's own shape (`aspect`, width over height), no taller than wide.
pub fn own_share_size(window_width: f64, aspect: f64) -> (f64, f64) {
    let width = if window_width.is_finite() { (window_width * 0.3).clamp(72.0, 160.0).round() } else { 96.0 };
    let aspect = if aspect.is_finite() && aspect > 0.0 { aspect.max(1.0) } else { 16.0 / 9.0 };
    (width, (width / aspect).round())
}

/// What a screen reader calls the preview of one's own share.
pub fn own_share_label() -> &'static str {
    // Translators: what a screen reader calls the small picture of one's own shared screen in a call's small window.
    tr("Your shared screen, as the others see it")
}

/// The narrowest and widest the Mac's mini window is (points), always 16:9, and its width at first.
pub const MIN_WIDTH: f64 = 240.0;
pub const MAX_WIDTH: f64 = 480.0;
pub const FIRST_WIDTH: f64 = 320.0;
/// How far the mini window keeps from the usable area's edges (the Dock, the menu bar, the screen's sides).
pub const EDGE_MARGIN: f64 = 16.0;

/// A width the person dragged to, kept within [`MIN_WIDTH`] and [`MAX_WIDTH`], and the 16:9 height for it.
pub fn size_for(width: f64) -> (f64, f64) {
    let width = if width.is_finite() { width.clamp(MIN_WIDTH, MAX_WIDTH) } else { FIRST_WIDTH };
    (width, (width * 9.0 / 16.0).round())
}

/// A corner of the screen's usable area.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

impl Corner {
    pub fn key(self) -> &'static str {
        match self {
            Corner::TopLeft => "top-left",
            Corner::TopRight => "top-right",
            Corner::BottomLeft => "bottom-left",
            Corner::BottomRight => "bottom-right",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight].into_iter().find(|corner| corner.key() == key)
    }
}

/// A rectangle in the Mac's screen coordinates: `x` and `y` its lower left corner, `y` growing upward.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    fn centre(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// The corner nearest a window let go at `frame`, in the usable area `area` (the screen without the Dock and the menu
/// bar).
pub fn nearest_corner(frame: Rect, area: Rect) -> Corner {
    let (x, y) = frame.centre();
    let (middle_x, middle_y) = area.centre();
    match (y >= middle_y, x >= middle_x) {
        (true, false) => Corner::TopLeft,
        (true, true) => Corner::TopRight,
        (false, false) => Corner::BottomLeft,
        (false, true) => Corner::BottomRight,
    }
}

/// Where a window of `width` by `height` goes in `corner` of `area`, [`EDGE_MARGIN`] clear of its edges: its lower
/// left corner.
pub fn corner_origin(corner: Corner, width: f64, height: f64, area: Rect) -> (f64, f64) {
    let left = area.x + EDGE_MARGIN;
    let right = area.x + area.width - width - EDGE_MARGIN;
    let bottom = area.y + EDGE_MARGIN;
    let top = area.y + area.height - height - EDGE_MARGIN;
    match corner {
        Corner::TopLeft => (left, top),
        Corner::TopRight => (right, top),
        Corner::BottomLeft => (left, bottom),
        Corner::BottomRight => (right, bottom),
    }
}

/// Where the Mac's mini window was left, kept across launches: its corner, width, and the display it was on (by the
/// display's name, as `NSScreen.localizedName` says it; empty for the screen with the pointer).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub corner: Corner,
    pub width: f64,
    pub display: String,
}

impl Place {
    /// From the settings' keys (`Settings::mini_window_corner`, `_width`, `_display`); a missing or unknown one takes
    /// its default: the bottom right, [`FIRST_WIDTH`], the screen with the pointer.
    pub fn from_settings(corner: &str, width: i32, display: &str) -> Self {
        let width = if width > 0 { size_for(f64::from(width)).0 } else { FIRST_WIDTH };
        Place { corner: Corner::parse(corner).unwrap_or_default(), width, display: display.to_string() }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn one_s_own_share_is_previewed_small_in_its_shape() {
        use super::own_share_size;
        // Linux's Compact View, and the Mac's mini window at first, at its narrowest and widest.
        assert_eq!(own_share_size(384.0, 16.0 / 9.0), (115.0, 65.0));
        assert_eq!(own_share_size(320.0, 16.0 / 9.0), (96.0, 54.0));
        assert_eq!(own_share_size(240.0, 4.0 / 3.0), (72.0, 54.0));
        assert_eq!(own_share_size(1200.0, 16.0 / 9.0), (160.0, 90.0));
        // A tall window shared is no taller than the preview is wide.
        assert_eq!(own_share_size(320.0, 0.5), (96.0, 96.0));
        assert_eq!(own_share_size(f64::NAN, f64::NAN), (96.0, 54.0));
    }

    use super::*;

    fn seen(view: CallView) -> Seen {
        Seen { view, home: Home::OwnWindow, sharing: false, when_hidden: true }
    }

    #[test]
    fn it_shows_when_the_call_is_out_of_sight() {
        assert!(!wanted(seen(CallView::Shown)));
        for view in [CallView::Closed, CallView::Minimised, CallView::Hidden, CallView::Covered, CallView::OtherSpace] {
            assert!(wanted(seen(view)), "{view:?}");
        }
        assert!(!wanted(seen(CallView::StageStrip)), "Stage Manager's strip shows the call already");
    }

    #[test]
    fn the_setting_leaves_a_hidden_call_alone_but_never_a_closed_one_or_a_share() {
        let off = |view| Seen { when_hidden: false, ..seen(view) };
        assert!(wanted(off(CallView::Closed)));
        for view in [CallView::Minimised, CallView::Hidden, CallView::Covered, CallView::OtherSpace] {
            assert!(!wanted(off(view)), "{view:?}");
            assert!(wanted(Seen { sharing: true, ..off(view) }), "sharing keeps Stop in reach: {view:?}");
        }
    }

    #[test]
    fn a_call_in_the_main_window_shows_it_while_another_conversation_is_open() {
        let home = |conversation_shown| Seen { home: Home::MainWindow { conversation_shown }, ..seen(CallView::Shown) };
        assert!(!wanted(home(true)));
        assert!(wanted(home(false)));
        assert!(wanted(Seen { view: CallView::Minimised, ..home(true) }));
    }

    #[test]
    fn covered_counts_after_a_second_and_back_on_screen_at_once() {
        let mut shows = MiniShows::default();
        assert_eq!(shows.update(seen(CallView::Shown), 0), None);
        assert_eq!(shows.update(seen(CallView::Covered), 1_000), None);
        assert!(shows.is_waiting());
        assert_eq!(shows.tick(1_500), None);
        // Told again while covered: the hold keeps its start.
        assert_eq!(shows.update(seen(CallView::Covered), 1_800), None);
        assert_eq!(shows.tick(2_000), Some(true));
        assert_eq!(shows.update(seen(CallView::Shown), 2_100), Some(false));
        // Uncovered within the second: nothing.
        assert_eq!(shows.update(seen(CallView::OtherSpace), 3_000), None);
        assert_eq!(shows.update(seen(CallView::Shown), 3_500), None);
        assert_eq!(shows.tick(5_000), None);
        // Minimised and closed: at once.
        assert_eq!(shows.update(seen(CallView::Minimised), 6_000), Some(true));
        assert_eq!(shows.update(seen(CallView::Covered), 6_100), None, "already shown: it stays");
        assert_eq!(shows.update(seen(CallView::Closed), 6_200), None);
        assert_eq!(shows.reset(), Some(false));
        assert!(!shows.is_shown());
    }

    #[test]
    fn the_active_speaker_waits_for_real_speech_and_holds_the_stage() {
        let mut active = ActiveSpeaker::default();
        let present = |_: &str| true;
        assert_eq!(active.update([], present, 0), None);
        // Bob speaks: on the stage after a second and a half, not for a cough.
        assert_eq!(active.update(["bob"], present, 1_000), None);
        assert_eq!(active.update(["bob"], present, 2_000), None);
        assert_eq!(active.update(["bob"], present, 2_500), Some("bob"));
        // Carol starts as Bob goes on: she takes it once she has spoken long enough and Bob has held it 3 s.
        assert_eq!(active.update(["bob", "carol"], present, 3_000), Some("bob"));
        assert_eq!(active.update(["bob", "carol"], present, 4_600), Some("bob"), "held for three seconds");
        assert_eq!(active.update(["bob", "carol"], present, 5_500), Some("carol"));
        // Both go on talking: Bob, who started before Carol took it, does not take it back.
        assert_eq!(active.update(["bob", "carol"], present, 9_000), Some("carol"));
        // A word from Bob does not take it back; silence keeps Carol.
        assert_eq!(active.update(["carol"], present, 9_100), Some("carol"));
        assert_eq!(active.update(["bob"], present, 9_200), Some("carol"));
        assert_eq!(active.update([], present, 9_800), Some("carol"));
        // Bob speaks again while Carol is quiet: his.
        assert_eq!(active.update(["bob"], present, 12_000), Some("carol"));
        assert_eq!(active.update(["bob"], present, 13_600), Some("bob"));
        assert_eq!(active.update([], present, 14_000), Some("bob"));
        assert_eq!(active.update(["carol"], present, 15_000), Some("bob"));
        assert_eq!(active.update(["carol"], present, 16_600), Some("carol"));
        assert_eq!(active.update([], present, 20_000), Some("carol"));
        // Carol leaves: nobody until someone speaks.
        assert_eq!(active.update([], |key| key != "carol", 21_000), None);
        assert_eq!(active.current(), None);
    }

    #[test]
    fn a_screen_never_says_its_owner_is_missing() {
        assert_eq!(screen_name("Bob"), "Bob's screen");
        assert_eq!(screen_name(""), "Shared Screen");
        assert_eq!(screen_name("  "), "Shared Screen");
    }

    #[test]
    fn the_length_is_a_clock() {
        assert_eq!(length(5), "0:05");
        assert_eq!(length(750), "12:30");
        assert_eq!(length(3_723), "1:02:03");
    }

    #[test]
    fn the_line_says_the_most_pressing_state() {
        let call = |phase: Phase, shared: Option<&str>, stage: Option<&str>, explaining| line(&phase, shared, stage, "Design review", explaining).text;
        assert_eq!(call(Phase::InCall, None, Some("Bob"), false), "Bob");
        assert_eq!(call(Phase::InCall, None, Some("Bob's screen"), false), "Bob's screen");
        assert_eq!(call(Phase::InCall, None, None, false), "Design review");
        assert_eq!(call(Phase::InCall, None, Some("Bob"), true), "Still in the call");
        assert_eq!(call(Phase::InCall, Some("Sharing Your Screen"), Some("Bob"), true), "Sharing Your Screen");
        assert!(line(&Phase::InCall, Some("Sharing Your Screen"), None, "", false).alert);
        assert_eq!(call(Phase::Reconnecting, Some("Sharing Your Screen"), Some("Bob"), false), "Reconnecting…");
        assert_eq!(call(Phase::Joining, None, None, true), "Joining…");
        assert_eq!(call(Phase::Connecting, None, None, false), "Connecting…");
        assert_eq!(call(Phase::Ended(Ending::Ended), Some("Sharing Your Screen"), Some("Bob"), false), "Call ended");
        assert_eq!(call(Phase::Ended(Ending::ForEveryone(Some("Bob".into()))), None, None, false), "Bob ended the call");
        assert_eq!(call(Phase::Ended(Ending::ForEveryone(None)), None, None, false), "Call ended");
        assert_eq!(call(Phase::Ended(Ending::Lost), None, None, false), "Connection lost");
        assert!(line(&Phase::Ended(Ending::Ended), None, None, "", false).alert);
    }

    #[test]
    fn an_ending_reads_the_reason_and_who_ended_it() {
        assert_eq!(Ending::from_reason("ended for everyone", None), Ending::ForEveryone(None));
        assert_eq!(Ending::from_reason("the session was lost", Some("Bob".into())), Ending::ForEveryone(Some("Bob".into())));
        assert_eq!(Ending::from_reason("signaling: closed", None), Ending::Lost);
        assert_eq!(Ending::from_reason("the session was lost", None), Ending::Ended);
        let message = |system: &str, actor: &str| -> Message {
            serde_json::from_value(serde_json::json!({"id": 1, "token": "t", "actorType": "users", "actorId": "bob", "actorDisplayName": actor, "timestamp": 1, "message": "", "messageParameters": [], "systemMessage": system, "messageType": "system"})).unwrap()
        };
        assert_eq!(ender(Some(&message("call_ended_everyone", "Bob"))), Some("Bob".into()));
        assert_eq!(ender(Some(&message("call_ended", "Bob"))), None);
        assert_eq!(ender(Some(&message("call_ended_everyone", " "))), None);
        assert_eq!(ender(None), None);
    }

    #[test]
    fn badges_are_said_together() {
        assert_eq!(Badges::default().label(), "");
        assert_eq!(Badges { muted: true, hands: 2, recording: true, unread: 3 }.label(), "Muted, 2 raised hands, Recording, 3 unread messages");
        assert_eq!(Badges { hands: 1, ..Default::default() }.label(), "1 raised hand");
        assert_eq!(unread_label(1), "1 unread message");
    }

    #[test]
    fn a_screen_reader_hears_what_changed() {
        let quiet = Heard::default();
        assert_eq!(announcement(&quiet, &quiet), None);
        assert_eq!(announcement(&quiet, &Heard { muted: true, ..quiet.clone() }).as_deref(), Some("Muted"));
        assert_eq!(announcement(&Heard { muted: true, ..quiet.clone() }, &quiet).as_deref(), Some("Microphone on"));
        let sharing = Heard { sharing: Some("Sharing Your Screen".into()), ..quiet.clone() };
        assert_eq!(announcement(&quiet, &sharing).as_deref(), Some("Sharing Your Screen"));
        assert_eq!(announcement(&sharing, &quiet).as_deref(), Some("Stopped sharing"));
        let ended = Heard { ended: Some("Call ended".into()), sharing: None, muted: true, reconnecting: false };
        assert_eq!(announcement(&sharing, &ended).as_deref(), Some("Call ended"));
        assert_eq!(announcement(&quiet, &Heard { reconnecting: true, ..quiet.clone() }).as_deref(), Some("Reconnecting…"));
    }

    #[test]
    fn the_panel_goes_to_the_nearest_corner_clear_of_the_edges() {
        // A 1440 by 900 screen whose usable area leaves the Dock (70) and the menu bar (25).
        let area = Rect { x: 0.0, y: 70.0, width: 1440.0, height: 805.0 };
        let (width, height) = size_for(320.0);
        assert_eq!((width, height), (320.0, 180.0));
        let at = |x: f64, y: f64| Rect { x, y, width, height };
        assert_eq!(nearest_corner(at(100.0, 600.0), area), Corner::TopLeft);
        assert_eq!(nearest_corner(at(1000.0, 600.0), area), Corner::TopRight);
        assert_eq!(nearest_corner(at(100.0, 100.0), area), Corner::BottomLeft);
        assert_eq!(nearest_corner(at(1000.0, 100.0), area), Corner::BottomRight);
        assert_eq!(corner_origin(Corner::BottomRight, width, height, area), (1440.0 - 320.0 - 16.0, 86.0));
        assert_eq!(corner_origin(Corner::TopLeft, width, height, area), (16.0, 875.0 - 180.0 - 16.0));
        // Another display, to the left and higher.
        let left = Rect { x: -1920.0, y: 200.0, width: 1920.0, height: 1080.0 };
        assert_eq!(corner_origin(Corner::BottomLeft, width, height, left), (-1904.0, 216.0));
    }

    #[test]
    fn the_panel_keeps_its_shape_and_its_place() {
        assert_eq!(size_for(100.0), (240.0, 135.0));
        assert_eq!(size_for(1000.0), (480.0, 270.0));
        assert_eq!(size_for(f64::NAN), (320.0, 180.0));
        assert_eq!(Place::from_settings("", 0, ""), Place { corner: Corner::BottomRight, width: 320.0, display: String::new() });
        assert_eq!(Place::from_settings("top-left", 400, "Studio Display"), Place { corner: Corner::TopLeft, width: 400.0, display: "Studio Display".into() });
        assert_eq!(Place::from_settings("middle", 9_000, "").width, 480.0);
        for corner in [Corner::TopLeft, Corner::TopRight, Corner::BottomLeft, Corner::BottomRight] {
            assert_eq!(Corner::parse(corner.key()), Some(corner));
        }
    }
}
