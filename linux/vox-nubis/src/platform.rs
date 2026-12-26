//! What the GNOME app gives the core's account driver (`vox_core::driver`): its events, taken to GTK's main loop,
//! and the person's choices about alerts, read from the settings as each alert comes.

use crate::tasks;
use std::sync::Arc;
use vox_core::driver::{AccountDriver, AccountEvent, AccountPlatform};
use vox_core::notifications::Alerting;
use vox_core::sounds::SoundChoice;
use vox_core::talk_api::settings::Unarchive;
use vox_linux::store::Store;

struct Platform {
    events: async_channel::Sender<AccountEvent>,
    store: Store,
}

impl AccountPlatform for Platform {
    fn event(&self, event: AccountEvent) {
        if let Some(line) = vox_core::mcp::log::account_event(&event) {
            log::info!("{line}");
        }
        let _ = self.events.try_send(event);
    }

    fn alerting(&self) -> Alerting {
        let settings = self.store.settings();
        Alerting { show: settings.notifications, message_sound: SoundChoice::parse(&settings.message_sound), call_sound: SoundChoice::parse(&settings.call_sound), focused: false }
    }

    fn unarchive_default_due(&self, key: &str, unarchive: Option<Unarchive>) -> bool {
        self.store.settings().unarchive_default_due(key, unarchive)
    }

    fn unarchive_default_given(&self, key: &str) {
        // Kept on the main loop, where every other change to the settings is made, so none is lost between a read
        // and a write.
        let (store, key) = (self.store.clone(), key.to_string());
        gtk::glib::MainContext::default().invoke(move || {
            let mut settings = store.settings();
            if settings.unarchive_default_given(&key) {
                let _ = store.save_settings(&settings);
            }
        });
    }
}

/// An account's driver in the app's store `app` (one per app run, every account's), on the app's runtime, and its
/// events to take on the main loop.
pub fn driver(app: &Arc<vox_core::store::app::AppStore>, store: Store) -> (AccountDriver, async_channel::Receiver<AccountEvent>) {
    let (events, receiver) = async_channel::unbounded();
    let files = store.files().clone();
    let references = Arc::new(SentCopies(store.outgoing_folder()));
    let platform = Arc::new(Platform { events, store });
    let driver = AccountDriver::in_app(app.clone(), tasks::runtime().handle().clone(), platform, Arc::new(vox_linux::keyring::Keyring), &crate::window::user_agent());
    // The cached list and the messages scheduled here, kept with the account's files (docs/store.md, 6).
    driver.keep_with(files);
    // Where the outbox's files are read from, whether their conversation is open or not.
    driver.read_files_with(references);
    (driver, receiver)
}

/// Linux's outbox files: paths, and a picture made smaller for sending (in `.0`, the outgoing folder) removed once
/// it is sent.
pub struct SentCopies(pub std::path::PathBuf);

impl vox_core::session::FileReferences for SentCopies {
    fn open(&self, reference: &str) -> std::io::Result<std::path::PathBuf> {
        Ok(std::path::PathBuf::from(reference))
    }

    fn sent(&self, reference: &str) {
        let sent_copy = std::path::Path::new(reference);
        if sent_copy.starts_with(&self.0) {
            let _ = std::fs::remove_file(sent_copy);
            if let Some(folder) = sent_copy.parent() {
                let _ = std::fs::remove_dir(folder);
            }
        }
    }
}
