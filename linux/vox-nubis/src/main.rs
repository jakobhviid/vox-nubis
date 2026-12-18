//! Vox Nubis's window on GNOME (DESIGN.md, "The GNOME interface"): GTK 4 and libadwaita over `vox-core`,
//! `vox-call` and `vox-linux`.

mod breakout_rooms;
mod call_window;
mod certificates;
mod conversation;
mod message;
mod poll_dialog;
mod preferences;
mod settings_dialog;
mod tasks;
mod thread_dialog;
mod util;
mod window;

use adw::prelude::*;
use gtk::{gio, glib};
use vox_core::product;

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(product::APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    app.connect_startup(|app| {
        window::load_css();
        add_icon_folders();
        gtk::Window::set_default_icon_name(product::APP_ID);
        app.set_accels_for_action("window.close", &["<Control>w"]);
        app.set_accels_for_action("app.quit", &["<Control>q"]);
        app.set_accels_for_action("app.preferences", &["<Control>comma"]);
        let quit = gio::SimpleAction::new("quit", None);
        quit.connect_activate(glib::clone!(
            #[weak]
            app,
            move |_, _| app.quit()
        ));
        app.add_action(&quit);
    });
    app.connect_activate(|app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        window::Window::create(app).present();
    });
    app.connect_open(|app, _, _| app.activate());
    app.run()
}

/// The app's own icons (DESIGN.md, "The icon"), where the icon theme has none: in `share/vox-nubis/icons` beside the
/// installed program, or, run from a checkout, in `linux/packaging/icons`.
fn add_icon_folders() {
    let Some(display) = gtk::gdk::Display::default() else { return };
    let installed = std::env::current_exe().ok().and_then(|program| Some(program.parent()?.join("../share/vox-nubis/icons")));
    let checkout = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../packaging/icons");
    let theme = gtk::IconTheme::for_display(&display);
    for folder in installed.into_iter().chain([checkout]).filter(|folder| folder.is_dir()) {
        theme.add_search_path(folder);
    }
}
