//! The connection as the apps say it (PRINCIPLES.md, 2): whether the network is up, whether the server answers, and
//! when connecting is tried again after it failed at the start. Pure: the platform says when the network comes and
//! goes (GIO's network monitor on Linux, `NWPathMonitor` on the Mac), and [`crate::driver`] says how the server
//! answered.
//!
//! **Rules.**
//! - The banner says "Offline" while the network is down, else why the server does not answer (it cannot be reached,
//!   or it is in maintenance), and goes as soon as the server answers. An error the server answered with is not the
//!   connection's.
//! - Connecting at the start is tried again after 10 seconds, doubling to five minutes; at once when the network comes
//!   back, or on Retry. Each try has its number, so a sooner try ends the one waiting.

use std::time::Duration;
use crate::i18n::{tr, tr_in};

/// Why the banner shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Banner {
    /// The network is down.
    Offline,
    /// The server cannot be reached.
    Unreachable,
    /// The server says it is in maintenance.
    Maintenance,
}

impl Banner {
    /// The banner's words.
    pub fn title(self) -> &'static str {
        match self {
            // Translators: the banner at the top of the window while the computer has no network.
            Banner::Offline => tr_in("network", "Offline"),
            // Translators: the banner at the top of the window while the Nextcloud server does not answer.
            Banner::Unreachable => tr("Cannot reach the server"),
            Banner::Maintenance => tr("The server is in maintenance"),
        }
    }
}

/// The first wait before connecting again, and the longest.
pub const FIRST_RETRY: Duration = Duration::from_secs(10);
pub const LONGEST_RETRY: Duration = Duration::from_secs(300);

#[derive(Clone, Debug, Default)]
pub struct Connection {
    network_down: bool,
    trouble: Option<Banner>,
    failures: u32,
    attempt: u64,
}

impl Connection {
    /// What the banner says, or `None` when it is hidden.
    pub fn banner(&self) -> Option<Banner> {
        if self.network_down {
            Some(Banner::Offline)
        } else {
            self.trouble
        }
    }

    pub fn network_down(&self) -> bool {
        self.network_down
    }

    /// Whether the server's last answer failed for the connection's sake.
    pub fn has_trouble(&self) -> bool {
        self.trouble.is_some()
    }

    /// The network came or went. False when that is what it was already.
    pub fn network_changed(&mut self, available: bool) -> bool {
        std::mem::replace(&mut self.network_down, !available) != !available
    }

    /// The server answered. True when the banner changed.
    pub fn answered(&mut self) -> bool {
        self.trouble.take().is_some()
    }

    /// A request failed with `error`: the banner says so when it is the connection's. True when the banner changed.
    pub fn failed(&mut self, error: &talk_api::Error) -> bool {
        // The server answered, without what is asked (Talk turned off for the account): it is not out of reach.
        if matches!(error, talk_api::Error::NotOffered { .. }) {
            return false;
        }
        let trouble = match error.status() {
            None => Banner::Unreachable,
            Some(503) => Banner::Maintenance,
            Some(_) => return false,
        };
        self.trouble.replace(trouble) != Some(trouble)
    }

    /// Connected: the next failure waits the shortest time again.
    pub fn connected(&mut self) {
        self.failures = 0;
    }

    /// Connecting failed: the try to wait for, and how long.
    pub fn connect_failed(&mut self) -> (u64, Duration) {
        let wait = (FIRST_RETRY.as_secs() << self.failures.min(5)).min(LONGEST_RETRY.as_secs());
        self.failures += 1;
        (self.attempt, Duration::from_secs(wait))
    }

    /// A sooner try begins (the network came back, Retry): the one waiting no longer runs.
    pub fn try_now(&mut self) -> u64 {
        self.attempt += 1;
        self.attempt
    }

    /// The wait for `attempt` is over: whether it still runs (no sooner try began). Running, it is the next try.
    pub fn wait_over(&mut self, attempt: u64) -> bool {
        if self.attempt != attempt {
            return false;
        }
        self.attempt += 1;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_banner_says_offline_first_then_the_servers_trouble() {
        let mut connection = Connection::default();
        assert_eq!(connection.banner(), None);
        assert!(connection.failed(&talk_api::Error::Status { what: "a test", status: 503, message: None }));
        assert_eq!(connection.banner(), Some(Banner::Maintenance));
        assert!(!connection.failed(&talk_api::Error::Status { what: "a test", status: 503, message: None }));
        assert!(!connection.failed(&talk_api::Error::Status { what: "a test", status: 404, message: None }), "an answer is not the connection's");
        assert!(connection.network_changed(false));
        assert!(!connection.network_changed(false));
        assert_eq!(connection.banner().map(Banner::title), Some("Offline"));
        assert!(connection.network_changed(true));
        assert_eq!(connection.banner(), Some(Banner::Maintenance));
        assert!(connection.answered());
        assert!(!connection.answered());
        assert_eq!(connection.banner(), None);
    }

    #[test]
    fn connecting_again_waits_longer_each_time_and_a_sooner_try_ends_the_wait() {
        let mut connection = Connection::default();
        let waits: Vec<u64> = (0..8).map(|_| connection.connect_failed().1.as_secs()).collect();
        assert_eq!(waits, [10, 20, 40, 80, 160, 300, 300, 300]);
        connection.connected();
        let (attempt, wait) = connection.connect_failed();
        assert_eq!(wait, FIRST_RETRY);
        connection.try_now();
        assert!(!connection.wait_over(attempt), "a sooner try ended this wait");
        let (attempt, _) = connection.connect_failed();
        assert!(connection.wait_over(attempt));
        assert!(!connection.wait_over(attempt), "once");
    }
}
