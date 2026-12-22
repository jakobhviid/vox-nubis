//! Vox Nubis's window on GNOME (DESIGN.md, "The GNOME interface"): GTK 4 and libadwaita over `vox-core`,
//! `vox-call` and `vox-linux`.

mod breakout_rooms;
mod call_bar;
mod call_window;
mod certificates;
mod conversation;
mod details;
mod heif;
mod incoming_call;
mod menus;
mod message;
mod new_conversation;
mod people_picker;
mod poll_dialog;
mod preferences;
mod search;
mod shortcuts;
mod shrink;
mod sounds;
mod status_dialog;
mod tasks;
mod thread_dialog;
mod util;
mod video;
mod viewer;
mod window;

use adw::prelude::*;
use gtk::{gio, glib};
use vox_core::product;

fn main() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(product::APP_ID).flags(gio::ApplicationFlags::HANDLES_OPEN).build();
    // Started at login (`vox_linux::autostart`): the window stays hidden until the person opens the app.
    let start_hidden = std::rc::Rc::new(std::cell::Cell::new(false));
    app.add_main_option("background", glib::Char::from(0), glib::OptionFlags::NONE, glib::OptionArg::None, "Start with the window hidden, for notifications and calls", None);
    app.add_main_option("version", glib::Char::from(0), glib::OptionFlags::NONE, glib::OptionArg::None, "Print the version and exit", None);
    app.connect_handle_local_options(glib::clone!(
        #[strong]
        start_hidden,
        move |_, options| {
            // Before the toolkit starts, so it needs no display: a release's check runs it on the tarball.
            if options.contains("version") {
                println!("{} {}", product::NAME, product::VERSION);
                return std::ops::ControlFlow::Break(glib::ExitCode::SUCCESS);
            }
            start_hidden.set(options.contains("background"));
            std::ops::ControlFlow::Continue(())
        }
    ));
    app.connect_startup(|app| {
        // What this machine can do with video, found once while the window starts (`vox_linux::probe`).
        vox_linux::probe::start();
        window::load_css();
        add_icon_folders();
        gtk::Window::set_default_icon_name(product::APP_ID);
        app.set_accels_for_action("window.close", &["<Control>w"]);
        app.set_accels_for_action("app.quit", &["<Control>q"]);
        app.set_accels_for_action("app.preferences", &["<Control>comma"]);
        app.set_accels_for_action("app.search-conversations", &["<Control>k"]);
        app.set_accels_for_action("app.find", &["<Control>f"]);
        app.set_accels_for_action("app.search-all", &["<Control><Shift>f"]);
        for (action, keys) in shortcuts::ACCELERATORS {
            app.set_accels_for_action(action, keys);
        }
        let quit = gio::SimpleAction::new("quit", None);
        quit.connect_activate(glib::clone!(
            #[weak]
            app,
            move |_, _| app.quit()
        ));
        app.add_action(&quit);
    });
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window().or_else(|| app.windows().into_iter().next()) {
            window.present();
            return;
        }
        let window = window::Window::create(app);
        if !start_hidden.replace(false) {
            window.present();
        }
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
