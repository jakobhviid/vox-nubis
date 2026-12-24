//! A global key to mute and unmute a call from anywhere (DESIGN.md, "Compact View"), through the desktop's
//! GlobalShortcuts portal (`org.freedesktop.portal.GlobalShortcuts`): GNOME 48 and later, KDE Plasma. The app names the
//! shortcut and what it does; the person chooses its key in the system's own dialog, and changes it in the system's
//! settings, never in ours. It is bound while a call runs and let go when it ends. Where the portal is missing (older
//! desktops, some compositors), there is no global key, and nothing else changes.

use futures_util::StreamExt;
use tokio::sync::oneshot;

/// The shortcut's id, the same every time, so the desktop keeps the key the person chose for it.
pub const TOGGLE_MUTE: &str = "toggle-mute";

/// The bound shortcut while a call runs: dropping it closes the portal's session, which lets the key go.
pub struct MuteShortcut {
    stop: Option<oneshot::Sender<()>>,
}

impl Drop for MuteShortcut {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

/// Why there is no global key: the portal is missing or refused.
#[derive(Debug, thiserror::Error)]
pub enum ShortcutError {
    #[error("the GlobalShortcuts portal is not available: {0}")]
    Missing(String),
    #[error("the GlobalShortcuts portal refused: {0}")]
    Refused(String),
}

/// Binds the mute shortcut (`description`, the words the system's dialog shows), and calls `pressed` each time its key
/// goes down, on the runtime's thread, until the returned [`MuteShortcut`] is dropped. The first time, the system asks
/// the person for a key; after that it keeps theirs.
pub async fn bind_mute(description: String, pressed: impl Fn() + Send + 'static) -> Result<MuteShortcut, ShortcutError> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    crate::portal::introduce().await;
    let proxy = GlobalShortcuts::new().await.map_err(|error| ShortcutError::Missing(error.to_string()))?;
    let session = proxy.create_session(Default::default()).await.map_err(|error| ShortcutError::Missing(error.to_string()))?;
    let shortcut = NewShortcut::new(TOGGLE_MUTE, description);
    let request = proxy.bind_shortcuts(&session, &[shortcut], None, Default::default()).await.map_err(|error| ShortcutError::Refused(error.to_string()))?;
    let bound = request.response().map_err(|error| ShortcutError::Refused(error.to_string()))?;
    let keys: Vec<String> = bound.shortcuts().iter().map(|shortcut| format!("{} ({})", shortcut.id(), shortcut.trigger_description())).collect();
    eprintln!("vox-nubis: the global mute key is bound: {}", if keys.is_empty() { "none chosen".to_string() } else { keys.join(", ") });
    let activated = proxy.receive_activated().await.map_err(|error| ShortcutError::Refused(error.to_string()))?;
    let (stop, stopped) = oneshot::channel::<()>();
    tokio::spawn(async move {
        let mut activated = std::pin::pin!(activated);
        let mut stopped = stopped;
        loop {
            tokio::select! {
                _ = &mut stopped => break,
                next = activated.next() => match next {
                    Some(event) if event.shortcut_id() == TOGGLE_MUTE => pressed(),
                    Some(_) => {}
                    None => break,
                },
            }
        }
        let _ = session.close().await;
        drop(proxy);
    });
    Ok(MuteShortcut { stop: Some(stop) })
}
