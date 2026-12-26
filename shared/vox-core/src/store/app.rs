//! The app's store above the accounts (docs/store.md, 2.1): one per app run, whatever the number of accounts. It
//! holds the call manager ([`CallManager`], section 8.4), so one call at a time holds across accounts.
//!
//! **Lock order:** an account's driver state first, then the app store's; never a driver's state while holding the
//! app store's. Neither is held across a request or while an event is told.

use super::calls::CallManager;
use std::sync::{Mutex, MutexGuard, PoisonError};

#[derive(Debug, Default)]
pub struct AppStore {
    calls: Mutex<CallManager>,
}

impl AppStore {
    /// This client's calls: the current one, the one on hold, the leaves.
    pub fn calls(&self) -> MutexGuard<'_, CallManager> {
        self.calls.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
