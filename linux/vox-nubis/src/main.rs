//! Vox Nubis's window on GNOME (DESIGN.md, "The GNOME interface"): GTK 4 and libadwaita over `vox-core`,
//! `vox-call` and `vox-linux`.

mod agents_page;
mod app_icon;
mod application;
mod areas;
mod breakout_rooms;
mod call_bar;
mod call_window;
mod certificates;
mod clipboard;
mod compact;
mod conversation;
mod details;
mod forward_dialog;
mod heif;
mod incoming_call;
mod menus;
mod message;
mod new_conversation;
mod palette;
mod people_picker;
mod person_composer;
mod mcp;
mod platform;
mod player;
mod poll_dialog;
mod prejoin;
mod recorder;
mod preferences;
mod restart;
mod ring_notification;
mod scheduled_dialog;
mod search_provider;
mod send_later_dialog;
mod share_window;
mod shortcuts;
mod shrink;
mod sounds;
mod spelling;
mod status_dialog;
mod tasks;
mod threads_panel;
mod time_picker;
mod trailing;
mod tray;
mod util;
mod video;
mod viewer;
mod window;

use adw::prelude::*;
use gtk::{gio, glib};
use vox_core::product;

fn main() -> glib::ExitCode {
    // The stdio server an AI agent starts (`mcp::pump`): it passes lines to the running window's socket, and is no
    // application of its own, so it never takes the app's name on the bus.
    if std::env::args().skip(1).any(|argument| argument == "--mcp") {
        return mcp::pump();
    }
    // Every line of ours through the log facade, kept for an AI agent's get_log and written to the standard error.
    mcp::install_log();
    // The person's language for every text, before the first is looked up (ARCHITECTURE.md, "Translations").
    vox_linux::i18n::install();
    // The name desktops show for the app where they do not look it up by its ID: GLib's freedesktop.org notification
    // backend sends it (KDE Plasma's notifications headed "vox-nubis" without it).
    glib::set_application_name(product::NAME);
    let app = application::Application::new(product::APP_ID, gio::ApplicationFlags::HANDLES_OPEN);
    // Started at login (`vox_linux::autostart`), or by the desktop's search (`search_provider`): the window stays hidden
    // until the person opens the app.
    let start_hidden = std::rc::Rc::new(std::cell::Cell::new(false));
    app.add_main_option("background", glib::Char::from(0), glib::OptionFlags::NONE, glib::OptionArg::None, "Start with the window hidden, for notifications and calls", None);
    app.add_main_option("search-provider", glib::Char::from(0), glib::OptionFlags::NONE, glib::OptionArg::None, "Start with the window hidden, for the desktop's search", None);
    app.add_main_option("version", glib::Char::from(0), glib::OptionFlags::NONE, glib::OptionArg::None, "Print the version and exit", None);
    app.add_main_option("restart-for-update", glib::Char::from(0), glib::OptionFlags::NONE, glib::OptionArg::None, "Ask a running Vox Nubis to restart as this version, after its call where one is going, and exit", None);
    app.add_main_option("replacing", glib::Char::from(0), glib::OptionFlags::HIDDEN, glib::OptionArg::Int, "Wait for the version this one replaces to end", Some("PID"));
    // Started by the Flatpak portal after an update (`restart`): a newer version keeps taking it.
    app.add_main_option("replacing-app", glib::Char::from(0), glib::OptionFlags::HIDDEN, glib::OptionArg::None, "Wait for the running Vox Nubis, by its name on the bus, to end", None);
    // Taken before the application starts (`mcp::pump`); listed for --help.
    app.add_main_option("mcp", glib::Char::from(0), glib::OptionFlags::NONE, glib::OptionArg::None, "Be the stdio MCP server an AI agent starts, passing its lines to the running Vox Nubis", None);
    app.connect_handle_local_options(glib::clone!(
        #[strong]
        start_hidden,
        move |_, options| {
            // Before the toolkit starts, so it needs no display: a release's check runs it on the tarball.
            if options.contains("version") {
                println!("{} {}", product::NAME, product::version_line());
                return std::ops::ControlFlow::Break(glib::ExitCode::SUCCESS);
            }
            // From Homebrew's postflight, after an update (`restart`): no display needed either.
            if options.contains("restart-for-update") {
                return std::ops::ControlFlow::Break(restart::ask_running(&program()));
            }
            if let Ok(Some(pid)) = options.lookup::<i32>("replacing") {
                restart::wait_for(pid);
            }
            if options.contains("replacing-app") {
                restart::wait_for_app();
            }
            start_hidden.set(options.contains("background") || options.contains("search-provider"));
            if options.contains("search-provider") {
                search_provider::started_for_search();
            }
            std::ops::ControlFlow::Continue(())
        }
    ));
    app.connect_startup(|app| {
        // What this machine can do with video, found once while the window starts (`vox_linux::probe`).
        vox_linux::probe::start();
        window::load_css();
        add_icon_folders();
        app_icon::start(&vox_linux::store::Store::new());
        // Files fetched to open elsewhere or to drag out (a video opened with another app, say) are kept to a limit.
        let dragged = vox_linux::store::Store::new().dragged_folder();
        std::thread::spawn(move || vox_core::playing::trim_fetched(&dragged, vox_core::playing::FETCHED_LIMIT, vox_core::playing::FETCHED_DAYS));
        app.set_accels_for_action("window.close", &["<Control>w"]);
        app.set_accels_for_action("app.quit", &["<Control>q"]);
        // Go To's commands' keys come from its table (`vox_core::palette::commands`), the rest from `shortcuts`.
        for (action, keys) in shortcuts::accelerators() {
            app.set_accels_for_action(action, &keys);
        }
        let quit = gio::SimpleAction::new("quit", None);
        quit.connect_activate(glib::clone!(
            #[weak]
            app,
            move |_, _| app.quit()
        ));
        app.add_action(&quit);
        restart::install(app.upcast_ref());
        restart::watch_flatpak_updates(app.upcast_ref());
        quit_on_signals(app.upcast_ref());
    });
    app.connect_activate(move |app| {
        // The main window, even when a call's window was the last in front, or the main one was closed into the
        // background.
        let windows = app.windows();
        if let Some(window) = windows.iter().find(|window| window.is::<adw::ApplicationWindow>()).or(windows.first()) {
            window.present();
            return;
        }
        let window = window::Window::create(app.upcast_ref());
        if !start_hidden.replace(false) {
            window.present();
        }
    });
    app.connect_open(|app, _, _| app.activate());
    let code = app.run();
    mcp::shut_down();
    // A player closed or a camera that failed just before may still be stopping on a thread of its own
    // (`vox_linux::teardown`): `exit` would run GStreamer's and its drivers' destructors under it, which can abort.
    // It is waited for, briefly; one still stopping then (a camera that went away takes half a minute) is left behind
    // by ending without those destructors.
    if !vox_linux::teardown::settle(std::time::Duration::from_secs(2)) {
        use std::io::Write;
        let _ = std::io::stdout().flush();
        let _ = std::io::stderr().flush();
        // SAFETY: `_exit` ends the process at once; nothing after it runs, and the files' contents are written.
        unsafe { libc::_exit(i32::from(code)) };
    }
    code
}

/// The program as it was started: the launcher's own path where the launcher ran it (`VOX_NUBIS_PROGRAM`, Homebrew's
/// `bin/vox-nubis`, which an update points at the new version), else this binary's.
fn program() -> String {
    std::env::var("VOX_NUBIS_PROGRAM")
        .ok()
        .filter(|program| program.starts_with('/'))
        .or_else(|| std::env::current_exe().ok().map(|path| path.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "vox-nubis".into())
}

/// Stopped by the system (SIGTERM, as a session's end or a service manager sends it), from a terminal (SIGINT) or by a
/// closed terminal (SIGHUP), the app quits as its Quit does: a call is left within a moment (`window::QUIT_DEADLINE`),
/// rather than its session staying in the call for the others. The signals are heard on the runtime and handed to the
/// main loop.
fn quit_on_signals(app: &adw::Application) {
    let (stop, stopped) = async_channel::bounded::<()>(1);
    tasks::runtime().spawn(async move {
        use tokio::signal::unix::{signal, SignalKind};
        let (Ok(mut terminate), Ok(mut interrupt), Ok(mut hang_up)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt()), signal(SignalKind::hangup())) else { return };
        loop {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = interrupt.recv() => {}
                _ = hang_up.recv() => {}
            }
            if stop.send(()).await.is_err() {
                return;
            }
        }
    });
    let app = app.downgrade();
    glib::spawn_future_local(async move {
        while stopped.recv().await.is_ok() {
            if let Some(app) = app.upgrade() {
                app.quit();
            }
        }
    });
}

/// The app's own icons (DESIGN.md, "The icon" and "Symbolic icons"), where the icon theme has none: those the program
/// carries, written to its cache folder, then `share/vox-nubis/icons` beside the
/// installed program, or, run from a checkout, in `linux/packaging/icons` (`vox_linux::app_icon::icon_folders`).
fn add_icon_folders() {
    let Some(display) = gtk::gdk::Display::default() else { return };
    let theme = gtk::IconTheme::for_display(&display);
    // The interface's own, from the program itself: there even where the install's folder is not found.
    let carried = gtk::glib::user_cache_dir().join("vox-nubis").join("icons");
    if let Ok(folder) = vox_linux::app_icon::write_embedded_icons(&carried) {
        theme.add_search_path(folder);
    }
    for folder in vox_linux::app_icon::icon_folders() {
        theme.add_search_path(folder);
    }
}

/// Where the desktop finds the top bar icon's icons, which its icon theme lacks (`crate::tray`): the app's own icon
/// folder, as files (the desktop reads an item's folder for files, not as an icon theme). None in a Flatpak, whose
/// icons the desktop's theme has from the Flatpak's exports, and whose own paths it cannot read.
pub fn tray_icon_folder() -> Option<String> {
    if vox_linux::autostart::sandboxed() {
        return None;
    }
    let folder = vox_linux::app_icon::icon_folders().into_iter().find(|folder| folder.join("dev.hviid.VoxNubis-ringing-symbolic.svg").is_file())?;
    Some(folder.canonicalize().ok()?.to_string_lossy().into_owned())
}
