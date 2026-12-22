//! Who the app is to the desktop's portals. A program outside a sandbox has no app ID the portal can read, unless the
//! desktop started it in a scope named for the app (GNOME's launcher does; a terminal and the lab do not). Then GNOME's
//! screen share dialog says "An app" wants to share the screen. The portal's host registry
//! (`org.freedesktop.host.portal.Registry`, xdg-desktop-portal 1.19 and later) takes the ID from the program itself;
//! it has to come before the first portal call on the connection, so every portal call here waits for it first. In a
//! Flatpak, and where the portal is older, it does nothing.

use tokio::sync::OnceCell;
use vox_core::product::APP_ID;

static INTRODUCED: OnceCell<()> = OnceCell::const_new();

/// Tells the portal the app's ID, once, before any other portal call. A failure is ignored: the portal then asks as
/// it did, for "An app".
pub async fn introduce() {
    INTRODUCED
        .get_or_init(|| async {
            let Ok(app_id) = ashpd::AppID::try_from(APP_ID) else { return };
            if let Err(error) = ashpd::register_host_app(app_id).await {
                eprintln!("vox-nubis: the portal does not know the app's name: {error}");
            }
        })
        .await;
}
