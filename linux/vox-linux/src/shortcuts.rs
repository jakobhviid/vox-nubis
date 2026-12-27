//! A global key to mute and unmute a call from anywhere (DESIGN.md, "Compact View"), through the desktop's
//! GlobalShortcuts portal (`org.freedesktop.portal.GlobalShortcuts`): GNOME 48 and later, KDE Plasma. The app names the
//! shortcut and what it does; the person chooses its key in the system's own dialog, and changes it in the system's
//! settings, never in ours. It is bound while a call runs and let go when it ends. Where the portal is missing (older
//! desktops, some compositors), there is no global key, and nothing else changes. The system's question cancelled
//! ([`ShortcutError::Declined`]) is the app's to remember: GNOME asks again at each bind until a key is chosen, and
//! keeps no answer of its own for a cancel.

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

/// Why there is no global key: the portal is missing or refused, or the person cancelled the system's question.
#[derive(Debug, thiserror::Error)]
pub enum ShortcutError {
    #[error("the GlobalShortcuts portal is not available: {0}")]
    Missing(String),
    #[error("the GlobalShortcuts portal refused: {0}")]
    Refused(String),
    #[error("the system's question for the key was cancelled")]
    Declined,
}

/// The portal's answer to a bind that bound nothing is the person's: GNOME (50) answers its Add Keyboard Shortcuts
/// dialog cancelled with the portal's "other" code (2), not "cancelled" (1), so both are [`ShortcutError::Declined`].
/// Anything before an answer (the request not sent, the bus) is a refusal.
fn refused(error: ashpd::Error) -> ShortcutError {
    match error {
        ashpd::Error::Response(_) => ShortcutError::Declined,
        error => ShortcutError::Refused(error.to_string()),
    }
}

/// Binds the mute shortcut once, outside a call, so the system asks for its key now where none is chosen
/// (Preferences, Calls' Global Mute Key), then lets it go. The chosen key's words, where the system tells them.
pub async fn choose_mute(description: String) -> Result<Option<String>, ShortcutError> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    crate::portal::introduce().await;
    let proxy = GlobalShortcuts::new().await.map_err(|error| ShortcutError::Missing(error.to_string()))?;
    let session = proxy.create_session(Default::default()).await.map_err(|error| ShortcutError::Missing(error.to_string()))?;
    let shortcut = NewShortcut::new(TOGGLE_MUTE, description);
    let answer = match proxy.bind_shortcuts(&session, &[shortcut], None, Default::default()).await {
        Ok(request) => request.response().map_err(refused),
        Err(error) => Err(refused(error)),
    };
    let _ = session.close().await;
    let bound = answer?;
    let key = bound.shortcuts().iter().find(|shortcut| shortcut.id() == TOGGLE_MUTE).map(|shortcut| shortcut.trigger_description().to_string()).filter(|key| !key.is_empty());
    log::info!("the global mute key is chosen: {}", key.as_deref().unwrap_or("none told"));
    Ok(key)
}

/// Binds the mute shortcut (`description`, the words the system's dialog shows), and calls `pressed` each time its key
/// goes down, on the runtime's thread, until the returned [`MuteShortcut`] is dropped. The first time, the system asks
/// the person for a key; after that it keeps theirs. A cancelled question is [`ShortcutError::Declined`].
pub async fn bind_mute(description: String, pressed: impl Fn() + Send + 'static) -> Result<MuteShortcut, ShortcutError> {
    use ashpd::desktop::global_shortcuts::{GlobalShortcuts, NewShortcut};
    crate::portal::introduce().await;
    let proxy = GlobalShortcuts::new().await.map_err(|error| ShortcutError::Missing(error.to_string()))?;
    let session = proxy.create_session(Default::default()).await.map_err(|error| ShortcutError::Missing(error.to_string()))?;
    let shortcut = NewShortcut::new(TOGGLE_MUTE, description);
    let request = proxy.bind_shortcuts(&session, &[shortcut], None, Default::default()).await.map_err(refused)?;
    let bound = request.response().map_err(refused)?;
    let keys: Vec<String> = bound.shortcuts().iter().map(|shortcut| format!("{} ({})", shortcut.id(), shortcut.trigger_description())).collect();
    log::info!("the global mute key is bound: {}", if keys.is_empty() { "none chosen".to_string() } else { keys.join(", ") });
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
