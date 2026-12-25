//! Restarting as the newer version once an update is installed (SPEC.md, "Updates"; ARCHITECTURE.md, "Restarting for
//! an update"). An update replaces the app's files while the old version runs on, and computers are seldom restarted
//! now, so without this an old version could run for days after its owner thought it updated. Homebrew's cask asks a
//! running Vox Nubis on Linux to restart (`vox-nubis --restart-for-update`); on the Mac, Sparkle's update, downloaded
//! and ready, does.
//!
//! **Rules.**
//! - Asked to restart where no call is going, the app restarts at once.
//! - In a call (the sheet before joining, joining, in it), it waits: a call is never cut by an update. It restarts as
//!   the call ends, however it ends.
//! - It comes back as it was: with its window where its window was shown when it restarted, in the background (as a
//!   login starts it) where it was not. The open conversation opens again as at any start.
//! - Not running, it is not started: nothing asks it then.
//! - Asked again while it waits, it still waits, once.
//!
//! [`UpdateRestart`] is these rules as a pure state machine: the app tells it when it is asked and when a call starts or
//! ends, and it answers when to restart and how.

/// How the app comes back after restarting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Its window shown, as when the person opens it.
    Window,
    /// No window, as a login starts it: notifications and calls as before.
    Background,
}

impl Mode {
    /// The mode for an app whose window is shown or not.
    pub fn of(window_shown: bool) -> Self {
        if window_shown {
            Mode::Window
        } else {
            Mode::Background
        }
    }
}

/// What the app does when asked to restart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// Restart now, coming back in this mode.
    Now(Mode),
    /// A call is going: restart as it ends.
    AfterTheCall,
}

/// Whether a restart waits for the call to end ([`Answer`]).
#[derive(Debug, Default)]
pub struct UpdateRestart {
    waiting: bool,
}

impl UpdateRestart {
    pub fn new() -> Self {
        Self::default()
    }

    /// The app was asked to restart as the newer version.
    pub fn asked(&mut self, in_call: bool, window_shown: bool) -> Answer {
        if in_call {
            self.waiting = true;
            Answer::AfterTheCall
        } else {
            self.waiting = false;
            Answer::Now(Mode::of(window_shown))
        }
    }

    /// A call started or ended: where a restart waits and no call is going now, the mode to restart in.
    pub fn call_changed(&mut self, in_call: bool, window_shown: bool) -> Option<Mode> {
        if !self.waiting || in_call {
            return None;
        }
        self.waiting = false;
        Some(Mode::of(window_shown))
    }

    /// Whether a restart waits for the call to end.
    pub fn is_waiting(&self) -> bool {
        self.waiting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_no_call_it_restarts_at_once_in_the_mode_it_was_in() {
        let mut restart = UpdateRestart::new();
        assert_eq!(restart.asked(false, true), Answer::Now(Mode::Window));
        assert_eq!(restart.asked(false, false), Answer::Now(Mode::Background));
        assert!(!restart.is_waiting());
    }

    #[test]
    fn in_a_call_it_waits_and_restarts_as_the_call_ends() {
        let mut restart = UpdateRestart::new();
        assert_eq!(restart.asked(true, true), Answer::AfterTheCall);
        assert!(restart.is_waiting());
        // The call goes on (a change of its own, such as reconnecting): still waiting.
        assert_eq!(restart.call_changed(true, true), None);
        // The window was closed during the call: it comes back in the background.
        assert_eq!(restart.call_changed(false, false), Some(Mode::Background));
        assert!(!restart.is_waiting());
        // Once only.
        assert_eq!(restart.call_changed(false, false), None);
    }

    #[test]
    fn the_mode_is_the_one_when_it_restarts() {
        let mut restart = UpdateRestart::new();
        assert_eq!(restart.asked(true, false), Answer::AfterTheCall);
        assert_eq!(restart.call_changed(false, true), Some(Mode::Window));
    }

    #[test]
    fn calls_that_come_and_go_without_a_request_restart_nothing() {
        let mut restart = UpdateRestart::new();
        assert_eq!(restart.call_changed(true, true), None);
        assert_eq!(restart.call_changed(false, true), None);
    }

    #[test]
    fn asked_twice_during_a_call_it_restarts_once_after_it() {
        let mut restart = UpdateRestart::new();
        assert_eq!(restart.asked(true, true), Answer::AfterTheCall);
        assert_eq!(restart.asked(true, true), Answer::AfterTheCall);
        assert_eq!(restart.call_changed(false, true), Some(Mode::Window));
        assert_eq!(restart.call_changed(false, true), None);
    }
}
