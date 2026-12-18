//! Vox Nubis's window on GNOME (DESIGN.md, "The GNOME interface"): GTK 4 and libadwaita over `vox-core`,
//! `vox-call` and `vox-linux`.

mod call_window;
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
