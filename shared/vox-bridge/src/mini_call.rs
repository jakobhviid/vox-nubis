//! The call kept in reach while it is out of sight, for the Mac's mini window (docs/mac-design.md, "The mini window"):
//! `vox_core::mini_call`'s rules as Swift calls them. When it shows ([`MiniWindowRule`]), its line ([`mini_line`]),
//! its badges' words, what VoiceOver hears ([`mini_announcement`]), the call's length, and where the panel goes
//! ([`mini_size`], [`mini_nearest_corner`], [`mini_corner_origin`]). Who is on its stage is the call's
//! (`CallSession::mini_stage`).

use std::sync::Mutex;

use vox_core::mini_call::{self, Badges, CallView, Ending, Heard, Home, MiniShows, Phase, Rect, Seen};

use crate::calls::CallEnding;
use crate::timeline::locked;
use crate::settings::MiniCorner;

/// Where the call's window is, as AppKit tells it (`vox_core::mini_call::CallView`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MiniCallView {
    Shown,
    Closed,
    Minimised,
    Hidden,
    Covered,
    OtherSpace,
    StageStrip,
}

impl From<MiniCallView> for CallView {
    fn from(view: MiniCallView) -> Self {
        match view {
            MiniCallView::Shown => CallView::Shown,
            MiniCallView::Closed => CallView::Closed,
            MiniCallView::Minimised => CallView::Minimised,
            MiniCallView::Hidden => CallView::Hidden,
            MiniCallView::Covered => CallView::Covered,
            MiniCallView::OtherSpace => CallView::OtherSpace,
            MiniCallView::StageStrip => CallView::StageStrip,
        }
    }
}

/// What decides whether the mini window shows (`vox_core::mini_call::Seen`). `main_window_conversation`: the call
/// lives in the main window and that shows its conversation (`Some(true)`) or another (`Some(false)`); `None` while the
/// call has a window of its own, as today.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct MiniSeen {
    pub view: MiniCallView,
    pub main_window_conversation: Option<bool>,
    pub sharing: bool,
    pub when_hidden: bool,
}

impl From<MiniSeen> for Seen {
    fn from(seen: MiniSeen) -> Self {
        Seen {
            view: seen.view.into(),
            home: match seen.main_window_conversation {
                None => Home::OwnWindow,
                Some(conversation_shown) => Home::MainWindow { conversation_shown },
            },
            sharing: seen.sharing,
            when_hidden: seen.when_hidden,
        }
    }
}

/// Whether the mini window shows, with the hold for a covered call (`vox_core::mini_call::MiniShows`): each call
/// answers the new visibility when it changed.
#[derive(uniffi::Object)]
pub struct MiniWindowRule {
    shows: Mutex<MiniShows>,
}

impl Default for MiniWindowRule {
    fn default() -> Self {
        Self { shows: Mutex::new(MiniShows::default()) }
    }
}

#[uniffi::export]
impl MiniWindowRule {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// What decides it changed, at `now_ms` (any clock that only goes forward).
    pub fn update(&self, seen: MiniSeen, now_ms: u64) -> Option<bool> {
        locked(&self.shows).update(seen.into(), now_ms)
    }

    /// Time passed while a hold runs ([`MiniWindowRule::is_waiting`]).
    pub fn tick(&self, now_ms: u64) -> Option<bool> {
        locked(&self.shows).tick(now_ms)
    }

    /// The call is over.
    pub fn reset(&self) -> Option<bool> {
        locked(&self.shows).reset()
    }

    pub fn is_waiting(&self) -> bool {
        locked(&self.shows).is_waiting()
    }

    pub fn is_shown(&self) -> bool {
        locked(&self.shows).is_shown()
    }
}

/// Where the call is, for the line (`vox_core::mini_call::Phase`). `ender`: who ended it for everyone, where known
/// (`Account::call_ender`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MiniPhase {
    Joining,
    Connecting,
    InCall,
    Reconnecting,
    Ended { ending: CallEnding, ender: Option<String> },
}

/// The line's words, and whether it is red (this client's share, the end).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MiniLine {
    pub text: String,
    pub alert: bool,
}

/// The mini window's line: one state, the most pressing first (`vox_core::mini_call::line`).
#[uniffi::export]
pub fn mini_line(phase: MiniPhase, shared: Option<String>, stage: Option<String>, conversation: String, explaining: bool) -> MiniLine {
    let phase = match phase {
        MiniPhase::Joining => Phase::Joining,
        MiniPhase::Connecting => Phase::Connecting,
        MiniPhase::InCall => Phase::InCall,
        MiniPhase::Reconnecting => Phase::Reconnecting,
        MiniPhase::Ended { ending, ender } => Phase::Ended(match ending {
            CallEnding::ForEveryone => Ending::ForEveryone(ender),
            CallEnding::Lost => Ending::Lost,
            CallEnding::Ended | CallEnding::Replaced => match ender {
                Some(name) => Ending::ForEveryone(Some(name)),
                None => Ending::Ended,
            },
        }),
    };
    let line = mini_call::line(&phase, shared.as_deref(), stage.as_deref(), &conversation, explaining);
    MiniLine { text: line.text, alert: line.alert }
}

/// What VoiceOver says of the badges together: "Muted, 2 raised hands, Recording, 3 unread messages".
#[uniffi::export]
pub fn mini_badges_label(muted: bool, hands: u32, recording: bool, unread: u32) -> String {
    Badges { muted, hands: hands as usize, recording, unread }.label()
}

/// The muted badge's words.
#[uniffi::export]
pub fn mini_muted_label() -> String {
    mini_call::muted_label().to_string()
}

/// The raised hands badge's words: "3 raised hands".
#[uniffi::export]
pub fn mini_hands_label(count: u32) -> String {
    mini_call::hands_label(count as usize)
}

/// The chat badge's words: "4 unread messages".
#[uniffi::export]
pub fn mini_unread_label(count: u32) -> String {
    mini_call::unread_label(count)
}

/// What VoiceOver hears of the mini window's state (`vox_core::mini_call::Heard`).
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct MiniHeard {
    pub muted: bool,
    pub sharing: Option<String>,
    pub ended: Option<String>,
    pub reconnecting: bool,
}

impl From<MiniHeard> for Heard {
    fn from(heard: MiniHeard) -> Self {
        Heard { muted: heard.muted, sharing: heard.sharing, ended: heard.ended, reconnecting: heard.reconnecting }
    }
}

/// What to announce between two states, if anything.
#[uniffi::export]
pub fn mini_announcement(before: MiniHeard, now: MiniHeard) -> Option<String> {
    mini_call::announcement(&before.into(), &now.into())
}

/// The call's length as a clock: "0:05", "1:02:03".
#[uniffi::export]
pub fn call_length(seconds: u64) -> String {
    mini_call::length(seconds)
}

/// A participant's shared screen's name: "Bob's screen", or "Shared Screen" while who shares it is not known.
#[uniffi::export]
pub fn screen_name(owner: String) -> String {
    mini_call::screen_name(&owner)
}

/// A rectangle in screen coordinates, `y` upward (`vox_core::mini_call::Rect`).
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct MiniRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl From<MiniRect> for Rect {
    fn from(rect: MiniRect) -> Self {
        Rect { x: rect.x, y: rect.y, width: rect.width, height: rect.height }
    }
}

/// A size or a point, in points.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct MiniPair {
    pub first: f64,
    pub second: f64,
}

/// The mini window's size for a width the person dragged to: 16:9, from 240 to 480 points wide; 0 (none kept yet)
/// is the first width, 320.
#[uniffi::export]
pub fn mini_size(width: f64) -> MiniPair {
    let width = if width > 0.0 { width } else { mini_call::FIRST_WIDTH };
    let (width, height) = mini_call::size_for(width);
    MiniPair { first: width, second: height }
}

/// The preview of one's own share in a window (or tile) `width` points wide, for a share `aspect` wide over high
/// (`vox_core::mini_call::own_share_size`).
#[uniffi::export]
pub fn mini_own_share_size(width: f64, aspect: f64) -> MiniPair {
    let (width, height) = mini_call::own_share_size(width, aspect);
    MiniPair { first: width, second: height }
}

/// What VoiceOver calls the preview of one's own share.
#[uniffi::export]
pub fn mini_own_share_label() -> String {
    mini_call::own_share_label().to_string()
}

/// How often the preview of one's own share takes a new picture, in milliseconds.
#[uniffi::export]
pub fn mini_own_share_every_ms() -> u64 {
    mini_call::OWN_SHARE_EVERY_MS
}

/// The corner nearest where the mini window was let go, in the screen's usable area.
#[uniffi::export]
pub fn mini_nearest_corner(frame: MiniRect, area: MiniRect) -> MiniCorner {
    mini_call::nearest_corner(frame.into(), area.into()).into()
}

/// Where the mini window's lower left corner goes in `corner` of the usable area, clear of its edges.
#[uniffi::export]
pub fn mini_corner_origin(corner: MiniCorner, width: f64, height: f64, area: MiniRect) -> MiniPair {
    let (x, y) = mini_call::corner_origin(corner.into(), width, height, area.into());
    MiniPair { first: x, second: y }
}

/// How long the mini window says the call ended before it goes, and how long its controls stay after the pointer,
/// in milliseconds.
#[uniffi::export]
pub fn mini_timings() -> MiniTimings {
    MiniTimings { ended_shown_ms: mini_call::ENDED_SHOWN_MS, controls_hide_ms: mini_call::CONTROLS_HIDE_MS, covered_hold_ms: mini_call::COVERED_HOLD_MS }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct MiniTimings {
    pub ended_shown_ms: u64,
    pub controls_hide_ms: u64,
    pub covered_hold_ms: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_rule_holds_a_covered_call() {
        let rule = MiniWindowRule::new();
        let seen = |view| MiniSeen { view, main_window_conversation: None, sharing: false, when_hidden: true };
        assert_eq!(rule.update(seen(MiniCallView::Covered), 0), None);
        assert!(rule.is_waiting());
        assert_eq!(rule.tick(1_000), Some(true));
        assert_eq!(rule.update(seen(MiniCallView::Shown), 1_100), Some(false));
        assert_eq!(rule.update(seen(MiniCallView::Closed), 1_200), Some(true));
        assert_eq!(rule.reset(), Some(false));
        let off = MiniSeen { when_hidden: false, ..seen(MiniCallView::Minimised) };
        assert_eq!(rule.update(off, 2_000), None);
        assert_eq!(rule.update(MiniSeen { sharing: true, ..off }, 2_100), Some(true));
    }

    #[test]
    fn the_line_and_the_badges() {
        let ended = mini_line(MiniPhase::Ended { ending: CallEnding::ForEveryone, ender: Some("Bob".into()) }, None, None, "Design".into(), false);
        assert_eq!(ended, MiniLine { text: "Bob ended the call".into(), alert: true });
        assert_eq!(mini_line(MiniPhase::Ended { ending: CallEnding::Ended, ender: None }, None, None, "Design".into(), false).text, "Call ended");
        assert_eq!(mini_line(MiniPhase::InCall, None, Some("Bob's screen".into()), "Design".into(), false).text, "Bob's screen");
        assert_eq!(mini_badges_label(true, 1, false, 2), "Muted, 1 raised hand, 2 unread messages");
        assert_eq!(screen_name(String::new()), "Shared Screen");
        assert_eq!(call_length(65), "1:05");
        assert_eq!(mini_size(0.0), MiniPair { first: 320.0, second: 180.0 });
        assert_eq!(mini_size(100.0), MiniPair { first: 240.0, second: 135.0 });
    }

    #[test]
    fn the_panels_place() {
        let area = MiniRect { x: 0.0, y: 70.0, width: 1440.0, height: 805.0 };
        assert_eq!(mini_size(300.0), MiniPair { first: 300.0, second: 169.0 });
        assert_eq!(mini_nearest_corner(MiniRect { x: 10.0, y: 700.0, width: 320.0, height: 180.0 }, area), MiniCorner::TopLeft);
        assert_eq!(mini_corner_origin(MiniCorner::BottomRight, 320.0, 180.0, area), MiniPair { first: 1104.0, second: 86.0 });
    }
}
