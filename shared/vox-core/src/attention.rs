//! Whether the person is looking at an open conversation, for the session's state Talk reads (`session-state`), the
//! same rule in both apps, Talk web's: active while the conversation shows in a window with the focus; inactive at
//! once when it no longer shows (minimised, hidden, closed into the background), and a minute after its window lost
//! the focus while it still shows ([`UNFOCUSED_INACTIVE`]). Pure: the conversation's driver feeds it each change and
//! asks it when to look again.
//!
//! It matters beyond this device: Talk makes no notification of a message (a mention excepted) for an account with an
//! active session in the conversation on any device, so a window left open behind others would silence the person's
//! phone too.

use std::time::{Duration, Instant};

/// How long a conversation that shows stays active after its window lost the focus: Talk web's minute.
pub const UNFOCUSED_INACTIVE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attention {
    shown: bool,
    focused: bool,
    /// Since when it shows without the focus.
    unfocused_since: Option<Instant>,
}

impl Attention {
    /// As the conversation opens: shown or not, its window with the focus or not.
    pub fn new(shown: bool, focused: bool, now: Instant) -> Self {
        let mut attention = Self { shown: false, focused: false, unfocused_since: None };
        attention.set(shown, focused, now);
        attention
    }

    /// The conversation shows or not, and its window has the focus or not, from `now`. Whether anything changed.
    pub fn set(&mut self, shown: bool, focused: bool, now: Instant) -> bool {
        let focused = shown && focused;
        let unfocused_since = match (shown, focused) {
            (true, false) => Some(self.unfocused_since.filter(|_| self.shown && !self.focused).unwrap_or(now)),
            _ => None,
        };
        let changed = (shown, focused) != (self.shown, self.focused);
        *self = Self { shown, focused, unfocused_since };
        changed
    }

    /// Whether the person counts as looking at `now`.
    pub fn active(&self, now: Instant) -> bool {
        self.focused || self.unfocused_since.is_some_and(|since| now.saturating_duration_since(since) < UNFOCUSED_INACTIVE)
    }

    /// When it turns inactive if nothing changes: while it shows without the focus and still counts as looking.
    pub fn turns_inactive_at(&self, now: Instant) -> Option<Instant> {
        self.unfocused_since.map(|since| since + UNFOCUSED_INACTIVE).filter(|at| *at > now)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_without_the_focus_turns_inactive_after_a_minute() {
        let start = Instant::now();
        let mut attention = Attention::new(true, true, start);
        assert!(attention.active(start) && attention.turns_inactive_at(start).is_none());
        // Another window takes the focus: still looking for a minute, then not.
        assert!(attention.set(true, false, start + Duration::from_secs(5)));
        assert!(attention.active(start + Duration::from_secs(64)));
        assert_eq!(attention.turns_inactive_at(start + Duration::from_secs(10)), Some(start + Duration::from_secs(65)));
        assert!(!attention.active(start + Duration::from_secs(65)));
        assert_eq!(attention.turns_inactive_at(start + Duration::from_secs(65)), None, "nothing more to wait for");
        // Told again without the focus, the minute does not start over.
        assert!(!attention.set(true, false, start + Duration::from_secs(30)));
        assert!(!attention.active(start + Duration::from_secs(66)));
        // The focus back: active at once.
        assert!(attention.set(true, true, start + Duration::from_secs(100)));
        assert!(attention.active(start + Duration::from_secs(100)));
    }

    #[test]
    fn a_conversation_that_does_not_show_is_inactive_at_once() {
        let start = Instant::now();
        let mut attention = Attention::new(true, true, start);
        assert!(attention.set(false, true, start), "minimised, the focus with it or not");
        assert!(!attention.active(start) && attention.turns_inactive_at(start).is_none());
        // Shown again without the focus (a window brought up behind another): its minute starts then.
        attention.set(true, false, start + Duration::from_secs(10));
        assert!(attention.active(start + Duration::from_secs(69)) && !attention.active(start + Duration::from_secs(70)));
        assert!(!Attention::new(false, false, start).active(start), "opened hidden");
    }
}
