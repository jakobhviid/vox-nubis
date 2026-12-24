//! The app icon chosen in Preferences, Appearance, one for the desktop's light style and one for its dark style
//! (DESIGN.md, "The icon"): the window's own icon, About's and the sign-in page's, by its name among the app's own
//! icons, and the launcher entry's, which the dash, the window switcher and the app grid show
//! (`vox_linux::app_icon`). Both follow libadwaita's style as it turns light or dark while the app runs. The Flatpak
//! offers no choice and shows the tile, by night in the dark style.

use adw::prelude::*;
use std::cell::{Cell, RefCell};
use vox_core::product::AppIcon;
use vox_linux::store::Store;

/// What shows the app icon besides the window's default icon (the sign-in page, an open About), told each new name;
/// false once it is gone, which drops it.
type Follower = Box<dyn Fn(&'static str) -> bool>;

thread_local! {
    /// The drawings chosen, the light style's and the dark style's.
    static CHOSEN: Cell<[AppIcon; 2]> = const { Cell::new([AppIcon::DEFAULT_LIGHT, AppIcon::DEFAULT_DARK]) };
    static FOLLOWERS: RefCell<Vec<Follower>> = const { RefCell::new(Vec::new()) };
}

/// Whether this build offers the choice: not the Flatpak, whose exported launcher entry the sandbox cannot change.
pub fn offered() -> bool {
    !vox_linux::autostart::sandboxed()
}

/// The choices the settings hold, as this build shows them: the defaults in the Flatpak.
fn kept(store: &Store) -> [AppIcon; 2] {
    if offered() {
        let settings = store.settings();
        [settings.app_icon(false), settings.app_icon(true)]
    } else {
        [AppIcon::DEFAULT_LIGHT, AppIcon::DEFAULT_DARK]
    }
}

fn dark() -> bool {
    adw::StyleManager::default().is_dark()
}

/// As the app starts: the window shows the icon chosen for the style, and the launcher entry names it again, as an
/// upgrade puts the install's entry back; both again whenever libadwaita's style turns light or dark, which it does
/// with the desktop's, while the window is hidden too.
pub fn start(store: &Store) {
    CHOSEN.set(kept(store));
    style_changed(store);
    let store = store.clone();
    adw::StyleManager::default().connect_dark_notify(move |_| style_changed(&store));
}

fn style_changed(store: &Store) {
    vox_linux::app_icon::set_dark_style(dark());
    show();
    name_in_entry(store);
}

/// The drawing chosen for the desktop's dark style (`dark`) or its light style.
pub fn chosen(dark: bool) -> AppIcon {
    CHOSEN.get()[usize::from(dark)]
}

/// The icon of the style now, by its name, for an icon or an About window.
pub fn name() -> &'static str {
    chosen(dark()).icon_name()
}

/// Show the icon on `page`, and keep it turned with the style and the choice.
pub fn show_in(page: &adw::StatusPage) {
    page.set_icon_name(Some(shown_or_symbolic(name())));
    let page = page.downgrade();
    follow(move |name| page.upgrade().inspect(|page| page.set_icon_name(Some(shown_or_symbolic(name)))).is_some());
}

/// The icon by its name where the icon theme has it, else the app's symbolic cloud, which the program carries
/// (`vox_linux::app_icon::EMBEDDED_ICONS`): a program run without its install's icons shows the cloud on the
/// sign-in page, not a missing image.
fn shown_or_symbolic(name: &'static str) -> &'static str {
    let found = gtk::gdk::Display::default().is_some_and(|display| gtk::IconTheme::for_display(&display).has_icon(name));
    if found { name } else { "dev.hviid.VoxNubis-symbolic" }
}

/// Show the icon in `about`, and keep it turned with the style and the choice while it is open.
pub fn show_in_about(about: &adw::AboutDialog) {
    about.set_application_icon(name());
    let about = about.downgrade();
    follow(move |name| about.upgrade().inspect(|about| about.set_application_icon(name)).is_some());
}

fn follow(follower: impl Fn(&'static str) -> bool + 'static) {
    FOLLOWERS.with_borrow_mut(|followers| followers.push(Box::new(follower)));
}

/// Keep a new choice for the dark style (`dark`) or the light style, and show it at once where that style is the
/// desktop's.
pub fn choose(store: &Store, dark: bool, icon: AppIcon) -> std::io::Result<()> {
    let mut settings = store.settings();
    if dark {
        settings.app_icon_dark = icon.key().to_owned();
    } else {
        settings.app_icon = icon.key().to_owned();
    }
    store.save_settings(&settings)?;
    let mut chosen = CHOSEN.get();
    chosen[usize::from(dark)] = icon;
    CHOSEN.set(chosen);
    show();
    name_in_entry(store);
    Ok(())
}

fn show() {
    let name = name();
    gtk::Window::set_default_icon_name(name);
    FOLLOWERS.with_borrow_mut(|followers| followers.retain(|follower| follower(name)));
}

/// The launcher entry, off the window's thread, as it reads and writes files.
fn name_in_entry(store: &Store) {
    let store = store.clone();
    std::thread::spawn(move || vox_linux::app_icon::apply(&store));
}
