//! The top bar icon on GNOME (DESIGN.md, "Running in the background"): `vox_linux::tray` serves it on the runtime, and
//! this side hands it what the window shows and does what its menu asks. The launcher icon's unread count
//! (`vox_linux::launcher`) follows the same view. Its settings are a preferences group of their own, Top Bar Icon
//! (`preferences_group`).

use crate::preferences::searchable;
use crate::tasks;
use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use vox_linux::launcher::Launcher;
use vox_linux::tray::{Command, Tray, View};
use vox_core::i18n::tr;
use vox_core::settings_rows::SettingId;

thread_local! {
    /// Where the window's views go: the task on the runtime that keeps the icon up to date.
    static VIEWS: RefCell<Option<tokio::sync::watch::Sender<View>>> = const { RefCell::new(None) };
}

/// The icon, once it is on the bus: asked whether a tray shows it.
static TRAY: Mutex<Option<Arc<Tray>>> = Mutex::new(None);

/// Puts the icon and the launcher's count on the session bus with the window's view, and does what the icon's menu
/// asks while the window lives. Its views are coalesced: both show the latest, and nothing goes over the bus while
/// nothing changes.
pub fn start(window: &Rc<Window>) {
    let (views, mut receiver) = tokio::sync::watch::channel(window.tray_view());
    let (commands, mut asked) = tokio::sync::mpsc::unbounded_channel();
    let mut counts = receiver.clone();
    tasks::runtime().spawn(async move {
        let first = counts.borrow_and_update().unread_conversations;
        let Some(launcher) = Launcher::start(first).await else { return };
        while counts.changed().await.is_ok() {
            let count = counts.borrow_and_update().unread_conversations;
            launcher.update(count).await;
        }
    });
    tasks::runtime().spawn(async move {
        let first = receiver.borrow_and_update().clone();
        let Some(tray) = Tray::start(first, commands).await.map(Arc::new) else { return };
        *TRAY.lock().expect("tray lock") = Some(tray.clone());
        while receiver.changed().await.is_ok() {
            let view = receiver.borrow_and_update().clone();
            tray.update(view).await;
        }
    });
    VIEWS.with(|kept| *kept.borrow_mut() = Some(views));
    let window = Rc::downgrade(window);
    glib::spawn_future_local(async move {
        while let Some(command) = asked.recv().await {
            let Some(window) = window.upgrade() else { break };
            run(&window, command);
        }
    });
}

/// Shows `view` in the icon.
pub fn show(view: View) {
    VIEWS.with(|kept| {
        if let Some(views) = kept.borrow().as_ref() {
            views.send_if_modified(|current| {
                let changed = *current != view;
                *current = view;
                changed
            });
        }
    });
}

/// Whether the top bar shows the icon: a tray took it (on GNOME, the AppIndicator extension), and it is not hidden.
pub fn is_shown() -> bool {
    TRAY.lock().expect("tray lock").as_ref().is_some_and(|tray| tray.is_shown())
}

/// The activation token the tray sent with the click just made, once.
fn take_activation_token() -> Option<String> {
    TRAY.lock().expect("tray lock").as_ref().and_then(|tray| tray.take_activation_token())
}

fn run(window: &Rc<Window>, command: Command) {
    let app = window.window.application();
    // The window a click shows takes the focus with the click's token, which GNOME's AppIndicator extension sends:
    // without one, GNOME says "'…' is ready" rather than raising it. Taken for every click, so none is left over.
    // Answer's goes to the main window where it shows (raised behind the call's), else to the call's window; a new
    // window of the app in front takes the focus by itself.
    let token = take_activation_token();
    if let Some(token) = token.filter(|_| matches!(command, Command::Open | Command::OpenConversation(_) | Command::Preferences | Command::ShowCall | Command::Answer(_))) {
        crate::util::focus_next_with(&token);
    }
    match command {
        Command::Open => window.window.present(),
        Command::OpenConversation(token) => {
            if let Some(app) = app {
                app.activate_action("open-conversation", Some(&token.to_variant()));
            }
        }
        Command::Preferences => {
            // Over the window once the desktop shows it: a window closed into the background is placed only then, and
            // Preferences, opened at once, was centred on nothing, half off the screen.
            if window.window.is_active() {
                crate::preferences::show(window);
                return;
            }
            let handler: Rc<RefCell<Option<glib::SignalHandlerId>>> = Rc::default();
            let id = window.window.connect_is_active_notify(glib::clone!(
                #[weak]
                window,
                #[strong]
                handler,
                move |shown| {
                    if !shown.is_active() {
                        return;
                    }
                    if let Some(id) = handler.borrow_mut().take() {
                        shown.disconnect(id);
                    }
                    crate::preferences::show(&window);
                }
            ));
            *handler.borrow_mut() = Some(id);
            window.window.present();
        }
        Command::Status(key) => {
            if let Some(app) = app {
                app.activate_action("status", Some(&key.to_variant()));
            }
        }
        Command::Answer(token) => window.join_call(&token, false, vox_core::call_basics::Entry::Answer),
        Command::Decline(token) => window.dismiss_call(&token),
        Command::ToggleMute => window.toggle_call_mute(),
        Command::ShowCall => window.show_call(),
        Command::LeaveCall => window.leave_call(),
        Command::Quit => {
            if let Some(app) = app {
                app.quit();
            }
        }
    }
}

/// The settings of the top bar icon: whether it shows, and in colour or in the top bar's own (DESIGN.md, "Running in
/// the background"). A group of its own, for whichever page of Preferences holds it.
pub fn preferences_group(window: &Rc<Window>) -> adw::PreferencesGroup {
    let settings = window.store.settings();
    // Named as each desktop names the place: KDE Plasma's is the system tray, in a panel.
    // The switches' titles are Go To's catalog's (`vox_core::settings_rows`), which names them per desktop too.
    // The group's title is the catalog's too, which Go To shows under Colour.
    let (description, hidden, own_colour) = if crate::util::on_plasma() {
        // Translators: Preferences' group for the app's icon in KDE Plasma's system tray: its description, the line
        // under the switch that shows it, and the line under the Colour switch.
        (tr("A click shows its menu."), tr("Hidden, Vox Nubis still runs; open it from the application launcher"), tr("The blue cloud, rather than the panel's own colour"))
    } else {
        // Translators: Preferences' group for the app's icon in GNOME's top bar: its description, the line under the
        // switch that shows it, and the line under the Colour switch.
        (tr("A click shows its menu. GNOME shows it with the AppIndicator extension."), tr("Hidden, Vox Nubis still runs; open it from the app grid"), tr("The blue cloud, rather than the top bar's own colour"))
    };
    let title = vox_core::settings_rows::TOP_BAR_ICON.title(crate::util::on_plasma());
    let group = adw::PreferencesGroup::builder().title(title).description(description).build();
    let shown = searchable(adw::SwitchRow::builder().subtitle(hidden).active(settings.tray_show).build(), SettingId::ShowInTopBar);
    let colour = searchable(adw::SwitchRow::builder().subtitle(own_colour).active(settings.tray_colour).sensitive(settings.tray_show).build(), SettingId::TopBarIconColour);
    shown.connect_active_notify(glib::clone!(
        #[weak]
        window,
        #[weak]
        colour,
        move |row| {
            let mut settings = window.store.settings();
            settings.tray_show = row.is_active();
            settings.tray_show_chosen = true;
            let _ = window.store.save_settings(&settings);
            colour.set_sensitive(row.is_active());
            window.update_tray();
        }
    ));
    colour.connect_active_notify(glib::clone!(
        #[weak]
        window,
        move |row| {
            let mut settings = window.store.settings();
            settings.tray_colour = row.is_active();
            let _ = window.store.save_settings(&settings);
            window.update_tray();
        }
    ));
    group.add(&shown);
    group.add(&colour);
    group
}
