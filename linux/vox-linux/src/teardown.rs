//! Pipelines stopped on threads of their own, and the wait for them as the program ends.
//!
//! Stopping a pipeline can block (PipeWire's source that lost its camera takes half a minute, an encoder stuck on a
//! frame never ends), so nobody waits for it where it is dropped: a closed player, a voice message, a ring, a camera
//! that failed and an encoder that would not end are set to `Null` on a thread of their own. Such a thread may still
//! be inside GStreamer, its plugins and their drivers when the program returns from `main`, and `exit` then runs those
//! libraries' destructors under it, which can abort the program ("double free or corruption"). Each stop holds a
//! [`Stopping`] until it is done, and [`settle`] waits for them, for a bounded time, before the program ends (the
//! window's `main`, and the tests that stop pipelines, by [`SettleAtEnd`]).

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

static STOPPING: Mutex<usize> = Mutex::new(0);
static STOPPED: Condvar = Condvar::new();

fn count() -> MutexGuard<'static, usize> {
    STOPPING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A pipeline being stopped, counted from its making until it is dropped: made where the stop is asked for (so a stop
/// on its way to its thread counts too), dropped once the pipeline is at `Null`.
#[must_use = "the stop counts only while this is held"]
pub struct Stopping(());

impl Stopping {
    pub fn new() -> Self {
        *count() += 1;
        Stopping(())
    }
}

impl Default for Stopping {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Stopping {
    fn drop(&mut self) {
        let mut count = count();
        *count = count.saturating_sub(1);
        if *count == 0 {
            STOPPED.notify_all();
        }
    }
}

/// Runs `stop` on a thread of its own, counted until it returns. What it holds is dropped as it returns, so a pipeline
/// whose last reference it has is gone by then, with what its elements loaded (a VA driver, unloaded as the last
/// decoder goes).
pub fn spawn(stop: impl FnOnce() + Send + 'static) {
    let stopping = Stopping::new();
    let started = std::thread::Builder::new().name("vox-stop".into()).spawn(move || {
        stop();
        drop(stopping);
    });
    if let Err(error) = started {
        eprintln!("vox-nubis: no thread to stop a pipeline on: {error}");
    }
}

/// Waits until every pipeline being stopped is stopped, or `limit` passes: whether they all were.
pub fn settle(limit: Duration) -> bool {
    let deadline = Instant::now() + limit;
    let mut count = count();
    while *count > 0 {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        count = STOPPED.wait_timeout(count, left).unwrap_or_else(PoisonError::into_inner).0;
    }
    true
}

/// For a test that stops pipelines: at its end, its stops are waited for (every stop under way, in fact), so none is
/// left running as the test program exits after its last test.
#[cfg(test)]
pub(crate) struct SettleAtEnd;

#[cfg(test)]
impl Drop for SettleAtEnd {
    fn drop(&mut self) {
        // A stop that blocks for longer (PipeWire's lost camera) is not the tests'.
        settle(Duration::from_secs(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_is_waited_for_and_the_wait_is_bounded() {
        let (go, wait) = std::sync::mpsc::channel::<()>();
        spawn(move || {
            let _ = wait.recv();
        });
        assert!(!settle(Duration::from_millis(50)), "a stop under way is waited for");
        go.send(()).unwrap();
        assert!(settle(Duration::from_secs(5)), "and is done once it returns");
        let held = Stopping::new();
        assert!(!settle(Duration::from_millis(10)));
        drop(held);
        // Other tests' stops may be under way meanwhile: they end in time too.
        assert!(settle(Duration::from_secs(5)));
    }
}
