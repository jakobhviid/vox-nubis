//! The status heartbeat (SPEC.md, "Status"): telling the server, as Nextcloud's own clients do, that the person is
//! here, so the account does not show as offline to everyone while it uses only Vox Nubis. Pure: the platform says
//! when its window is in use, and [`crate::driver`] sends the beats.
//!
//! **Rules.**
//! - A beat every [`EVERY`], from the start, and one at once when the window is used again more than a minute after
//!   the last.
//! - A beat says "online" while the window was in use within the last [`EVERY`], and "away" otherwise. A status set by
//!   hand (busy, do not disturb, invisible) is the server's to keep.

use std::time::{Duration, Instant};

/// How often the heartbeat goes, and how long the window may go unused before the person counts as away.
pub const EVERY: Duration = Duration::from_secs(300);
/// The window used again this long after the last beat beats at once.
pub const BACK_AFTER: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub struct Heartbeat {
    last_used: Instant,
    last_beat: Instant,
    in_use: bool,
}

impl Heartbeat {
    /// Starting at `now`, which counts as in use.
    pub fn new(now: Instant) -> Self {
        Self { last_used: now, last_beat: now, in_use: false }
    }

    /// A beat goes at `now`: whether it says the person is here ("online") rather than away.
    pub fn beat(&mut self, now: Instant) -> bool {
        if self.in_use {
            self.last_used = now;
        }
        self.last_beat = now;
        now.duration_since(self.last_used) < EVERY
    }

    /// The window came into use or went out of it. True when a beat should go at once (back after a while).
    pub fn in_use(&mut self, in_use: bool, now: Instant) -> bool {
        // In use until now, or from now.
        if self.in_use || in_use {
            self.last_used = now;
        }
        self.in_use = in_use;
        in_use && now.duration_since(self.last_beat) > BACK_AFTER
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn online_while_in_use_and_away_after_five_minutes_unused() {
        let start = Instant::now();
        let mut heartbeat = Heartbeat::new(start);
        assert!(heartbeat.beat(start), "the start counts as in use");
        assert!(!heartbeat.beat(start + EVERY), "unused since the start");
        assert!(heartbeat.in_use(true, start + EVERY + Duration::from_secs(61)), "back after a while: beat at once");
        assert!(heartbeat.beat(start + EVERY + Duration::from_secs(61)));
        assert!(!heartbeat.in_use(true, start + EVERY + Duration::from_secs(90)), "a beat went lately");
        heartbeat.in_use(false, start + EVERY + Duration::from_secs(100));
        assert!(heartbeat.beat(start + EVERY * 2), "used within the last five minutes");
        assert!(!heartbeat.beat(start + EVERY * 3));
    }

    #[test]
    fn a_window_in_use_at_the_beat_counts() {
        let start = Instant::now();
        let mut heartbeat = Heartbeat::new(start);
        heartbeat.in_use(true, start);
        assert!(heartbeat.beat(start + EVERY * 4), "still in use");
    }
}
