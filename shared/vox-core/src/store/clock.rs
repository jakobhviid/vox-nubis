//! The account's request clock: how two answers about one thing are told apart.
//!
//! Talk gives a conversation no version and the list no ETag (docs/store.md, 1.4), so nothing in two snapshots of a
//! conversation says which is newer. What does is when their requests left: the clock ticks as each request that
//! fetches or changes the account's state leaves (a list, a conversation, an intent), and each answer is taken with
//! the reading its request left at. An intent also reads the clock as its answer is applied, without ticking it
//! ([`crate::store::pending`]): a fetch that left after that reading knows of the change.

/// A reading of the account's request clock. Readings of one account compare; readings of two accounts mean
/// nothing to each other.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Clock(u64);

impl Clock {
    /// The reading before any request left.
    pub const START: Clock = Clock(0);

    /// A request leaves: the clock moves on, and the new reading is the request's.
    pub fn tick(&mut self) -> Clock {
        self.0 += 1;
        *self
    }

    /// The reading now, without a request leaving.
    pub fn now(&self) -> Clock {
        *self
    }

    /// Requests that have left so far.
    pub fn ticks(&self) -> u64 {
        self.0
    }

    /// The reading after `ticks` requests, as a request kept it ([`Clock::ticks`]).
    pub(crate) fn from_ticks(ticks: u64) -> Clock {
        Clock(ticks)
    }
}

impl From<Clock> for u64 {
    fn from(clock: Clock) -> Self {
        clock.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_leaving_moves_the_clock_and_reading_it_does_not() {
        let mut clock = Clock::default();
        assert_eq!(clock.now(), Clock::START);
        let first = clock.tick();
        assert_eq!(clock.now(), first);
        let second = clock.tick();
        assert!(second > first);
        assert_eq!((second.ticks(), u64::from(second)), (2, 2));
        assert_eq!(Clock::from_ticks(2), second);
    }
}
