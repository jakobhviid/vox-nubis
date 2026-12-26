//! The unread count on the app's launcher icon (DESIGN.md, "Running in the background"): Unity's
//! `com.canonical.Unity.LauncherEntry`, which Ubuntu's dock, Dash to Dock and KDE Plasma's task manager read and show
//! on the app's icon in the dock or the task manager. Stock GNOME's dash shows no count. It is D-Bus alone, from the
//! app's own process: a broadcast signal, `Update`, naming the launcher entry and carrying the count, and the same
//! answer to `Query`. A broadcast signal needs no permission in a Flatpak, whose launcher entry has the same id. The
//! count is the store's (`vox_core::store::summary`), the one the top bar icon's menu says.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use zbus::object_server::SignalEmitter;
use zbus::zvariant::OwnedValue;

use vox_core::product;

const PATH: &str = "/dev/hviid/VoxNubis/LauncherEntry";

/// The launcher entry's properties, by Unity's names (`count`, `count-visible`).
type Properties = HashMap<String, OwnedValue>;

/// The launcher entry the count is for, as the docks know it: `application://dev.hviid.VoxNubis.desktop`.
fn app_uri() -> String {
    format!("application://{}.desktop", product::APP_ID)
}

/// What the docks are told for `count` conversations: the count, shown while there are some.
fn properties(count: usize) -> Properties {
    let mut properties = HashMap::new();
    properties.insert("count".to_owned(), OwnedValue::from(i64::try_from(count).unwrap_or(i64::MAX)));
    properties.insert("count-visible".to_owned(), OwnedValue::from(count > 0));
    properties
}

struct Entry {
    count: Arc<Mutex<usize>>,
}

#[zbus::interface(name = "com.canonical.Unity.LauncherEntry")]
impl Entry {
    fn query(&self) -> (String, Properties) {
        (app_uri(), properties(*self.count.lock().expect("launcher count lock")))
    }

    #[zbus(signal)]
    async fn update(emitter: &SignalEmitter<'_>, app_uri: &str, properties: Properties) -> zbus::Result<()>;
}

/// The count on the session bus, for as long as this lives.
pub struct Launcher {
    connection: zbus::Connection,
    count: Arc<Mutex<usize>>,
}

impl Launcher {
    /// Serves the count on a connection of its own to the session bus and says it once. Runs on a tokio runtime. None
    /// where the session bus cannot be reached.
    pub async fn start(count: usize) -> Option<Launcher> {
        let connection = zbus::Connection::session().await.ok()?;
        let count = Arc::new(Mutex::new(count));
        connection.object_server().at(PATH, Entry { count: count.clone() }).await.ok()?;
        let launcher = Launcher { connection, count };
        launcher.say().await;
        Some(launcher)
    }

    /// Shows `count`; nothing is said when it did not change.
    pub async fn update(&self, count: usize) {
        {
            let mut current = self.count.lock().expect("launcher count lock");
            if *current == count {
                return;
            }
            *current = count;
        }
        self.say().await;
    }

    async fn say(&self) {
        let count = *self.count.lock().expect("launcher count lock");
        if let Ok(entry) = self.connection.object_server().interface::<_, Entry>(PATH).await {
            let _ = Entry::update(entry.signal_emitter(), &app_uri(), properties(count)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_docks_are_told_the_count_for_the_apps_launcher_entry() {
        assert_eq!(app_uri(), "application://dev.hviid.VoxNubis.desktop");
        let three = properties(3);
        assert_eq!(i64::try_from(&three["count"]).unwrap(), 3);
        assert!(bool::try_from(&three["count-visible"]).unwrap());
        assert!(!bool::try_from(&properties(0)["count-visible"]).unwrap(), "no count while all is read");
    }
}
