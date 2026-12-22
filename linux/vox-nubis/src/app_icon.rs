//! The app icon chosen in Preferences, Appearance (DESIGN.md, "The icon"): the window's own icon, About's and the
//! sign-in page's, by its name among the app's own icons, and the launcher entry's, which the dash, the window switcher
//! and the app grid show (`vox_linux::app_icon`). The Flatpak offers no choice and shows the tile.

use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use vox_core::product::AppIcon;
use vox_linux::store::Store;

thread_local! {
    static CHOSEN: Cell<AppIcon> = const { Cell::new(AppIcon::Tile) };
    /// The pages that show the app icon (the sign-in page), turned with the choice.
    static SHOWN_IN: RefCell<Vec<glib::WeakRef<adw::StatusPage>>> = const { RefCell::new(Vec::new()) };
}

/// Whether this build offers the choice: not the Flatpak, whose exported launcher entry the sandbox cannot change.
pub fn offered() -> bool {
    !vox_linux::autostart::sandboxed()
}

/// The choice the settings hold, as this build shows it.
fn kept(store: &Store) -> AppIcon {
    if offered() { AppIcon::parse(&store.settings().app_icon) } else { AppIcon::Tile }
}

/// As the app starts: the window shows the icon chosen, and the launcher entry names it again, as an upgrade puts the
/// install's entry back.
pub fn start(store: &Store) {
    show(kept(store));
    name_in_entry(store, kept(store));
}

/// The icon chosen.
pub fn chosen() -> AppIcon {
    CHOSEN.get()
}

/// The chosen icon's name, for an icon or an About window.
pub fn name() -> &'static str {
    chosen().icon_name()
}

/// Show the chosen icon on `page`, and keep it turned with the choice.
pub fn show_in(page: &adw::StatusPage) {
    page.set_icon_name(Some(name()));
    SHOWN_IN.with_borrow_mut(|pages| pages.push(page.downgrade()));
}

/// Keep a new choice and show it everywhere at once.
pub fn choose(store: &Store, icon: AppIcon) -> std::io::Result<()> {
    let mut settings = store.settings();
    settings.app_icon = icon.key().to_string();
    store.save_settings(&settings)?;
    show(icon);
    name_in_entry(store, icon);
    Ok(())
}

fn show(icon: AppIcon) {
    CHOSEN.set(icon);
    gtk::Window::set_default_icon_name(icon.icon_name());
    SHOWN_IN.with_borrow_mut(|pages| {
        pages.retain(|page| page.upgrade().is_some());
        for page in pages.iter().filter_map(glib::WeakRef::upgrade) {
            page.set_icon_name(Some(icon.icon_name()));
        }
    });
}

/// The launcher entry, off the window's thread, as it reads and writes files.
fn name_in_entry(store: &Store, icon: AppIcon) {
    let store = store.clone();
    std::thread::spawn(move || vox_linux::app_icon::apply(&store, icon));
}
