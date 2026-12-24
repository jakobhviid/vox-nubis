//! What the GNOME app gives the core's account driver (`vox_core::driver`): its events, taken to GTK's main loop,
//! and the person's choices about alerts, read from the settings as each alert comes.

use crate::tasks;
use std::sync::Arc;
use vox_core::driver::{AccountDriver, AccountEvent, AccountPlatform};
use vox_core::notifications::Alerting;
use vox_core::sounds::SoundChoice;
use vox_linux::store::Store;

struct Platform {
    events: async_channel::Sender<AccountEvent>,
    store: Store,
}

impl AccountPlatform for Platform {
    fn event(&self, event: AccountEvent) {
        let _ = self.events.try_send(event);
    }

    fn alerting(&self) -> Alerting {
        let settings = self.store.settings();
        Alerting { show: settings.notifications, message_sound: SoundChoice::parse(&settings.message_sound), call_sound: SoundChoice::parse(&settings.call_sound), focused: false }
    }
}

/// The account's driver on the app's runtime, and its events to take on the main loop.
pub fn driver(store: Store) -> (AccountDriver, async_channel::Receiver<AccountEvent>) {
    let (events, receiver) = async_channel::unbounded();
    let platform = Arc::new(Platform { events, store });
    let driver = AccountDriver::new(tasks::runtime().handle().clone(), platform, Arc::new(vox_linux::keyring::Keyring), &crate::window::user_agent());
    (driver, receiver)
}
