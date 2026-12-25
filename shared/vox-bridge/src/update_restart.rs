//! Restarting as the newer version once an update is ready, for the Mac's Sparkle delegate (`Updates.swift`):
//! `vox_core::update_restart`'s rules as Swift calls them. At once where no call is going, else as the call ends; back
//! with its window where its window was shown, in the background otherwise.

use std::sync::Mutex;

use vox_core::update_restart::{Answer, Mode, UpdateRestart};

use crate::timeline::locked;

/// How the app comes back after restarting (`vox_core::update_restart::Mode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RestartMode {
    Window,
    Background,
}

impl From<Mode> for RestartMode {
    fn from(mode: Mode) -> Self {
        match mode {
            Mode::Window => RestartMode::Window,
            Mode::Background => RestartMode::Background,
        }
    }
}

/// When to restart for an update ready to install (`vox_core::update_restart::UpdateRestart`).
#[derive(uniffi::Object)]
pub struct UpdateRestartRule {
    rule: Mutex<UpdateRestart>,
}

impl Default for UpdateRestartRule {
    fn default() -> Self {
        Self { rule: Mutex::new(UpdateRestart::new()) }
    }
}

#[uniffi::export]
impl UpdateRestartRule {
    #[uniffi::constructor]
    pub fn new() -> Self {
        Self::default()
    }

    /// An update is ready: the mode to restart in now, or none where it waits for the call to end.
    pub fn asked(&self, in_call: bool, window_shown: bool) -> Option<RestartMode> {
        match locked(&self.rule).asked(in_call, window_shown) {
            Answer::Now(mode) => Some(mode.into()),
            Answer::AfterTheCall => None,
        }
    }

    /// A call started or ended: the mode to restart in now, where a restart waited for it.
    pub fn call_changed(&self, in_call: bool, window_shown: bool) -> Option<RestartMode> {
        locked(&self.rule).call_changed(in_call, window_shown).map(Into::into)
    }

    pub fn is_waiting(&self) -> bool {
        locked(&self.rule).is_waiting()
    }
}
