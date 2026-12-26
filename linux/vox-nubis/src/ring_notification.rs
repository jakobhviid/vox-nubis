//! A ringing call's notification (ARCHITECTURE.md, "Vox Nubis as a Flatpak", notifications). Everywhere it is a
//! `GNotification`, but in a sandbox on KDE Plasma: Plasma's notification portal shows an urgent notification as a
//! normal popup that hides after a few seconds while the call rings on. There it goes straight to Plasma's own server
//! (`org.freedesktop.Notifications`, which the Flatpak may talk to) as critical (urgency 2), which stays until it is
//! answered, as GLib sends it outside a sandbox. Its buttons come back as the server's `ActionInvoked` and run the
//! app's own actions, as the portal's would. Every other notification, and a ringing call on GNOME, stays on GLib.

use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::time::Duration;
use vox_core::product;

const SERVER: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
/// How long `Notify` may take before the ring falls back to GLib, in milliseconds: the server answers at once when
/// it is there.
const NOTIFY_TIMEOUT: i32 = 3000;
/// How long quitting waits for the ids of notifications still being sent, so it can close them.
const QUIT_WAIT: Duration = Duration::from_millis(500);

/// A button of the notification (or a click on it), and the app's action it runs with the conversation's token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Decline,
    AnswerWithVideo,
    Answer,
    /// A waiting call's Hold & Answer.
    HoldAndAnswer,
    Open,
}

impl Action {
    const ALL: [Action; 5] = [Action::Decline, Action::AnswerWithVideo, Action::Answer, Action::HoldAndAnswer, Action::Open];

    /// Its key on the bus. A click on the popup is the spec's `default`.
    fn key(self) -> &'static str {
        match self {
            Action::Decline => "decline",
            Action::AnswerWithVideo => "answer-with-video",
            Action::Answer => "answer",
            Action::HoldAndAnswer => "hold-and-answer",
            Action::Open => "default",
        }
    }

    /// The app's action (`app.` left off).
    pub fn action(self) -> &'static str {
        match self {
            Action::Decline => "dismiss-call",
            Action::AnswerWithVideo => "join-call-video",
            Action::Answer => "join-call",
            Action::HoldAndAnswer => "hold-and-answer",
            Action::Open => "open-conversation",
        }
    }

    fn from_key(key: &str) -> Option<Action> {
        Action::ALL.into_iter().find(|action| action.key() == key)
    }
}

/// What a ringing call's notification says.
pub struct Ringing<'a> {
    pub token: &'a str,
    pub title: &'a str,
    pub body: Option<&'a str>,
    /// The conversation's picture, where the list has fetched it.
    pub picture: Option<&'a gdk::Texture>,
    /// The buttons, in the order shown, with their labels.
    pub buttons: Vec<(&'a str, Action)>,
}

/// A ringing call's notification on the server: asked for, or shown under the server's id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shown {
    /// Sent, with no id back yet; `withdrawn` if the ring stopped meanwhile.
    Asked { withdrawn: bool },
    Id(u32),
}

thread_local! {
    /// The calls' notifications on the server, by the conversation's token.
    static SHOWN: RefCell<HashMap<String, Shown>> = RefCell::new(HashMap::new());
    /// The activation token the server gave with a button, by the notification's id, for the window it opens.
    static ACTIVATION: RefCell<HashMap<u32, String>> = RefCell::new(HashMap::new());
    /// The bus connection the server's signals are watched on, once watched.
    static CONNECTION: RefCell<Option<gio::DBusConnection>> = const { RefCell::new(None) };
    /// The server's signals watched, kept for the app's lifetime.
    static SUBSCRIPTIONS: RefCell<Vec<gio::SignalSubscription>> = const { RefCell::new(Vec::new()) };
    /// The app is quitting: a notification is closed at once, as the main loop will not run again.
    static QUITTING: Cell<bool> = const { Cell::new(false) };
}

/// The notification's id for GLib: `call-` and the token.
fn glib_id(token: &str) -> String {
    format!("call-{token}")
}

/// Whether a ringing call's notification goes straight to the server: in a sandbox on KDE Plasma.
fn direct() -> bool {
    vox_linux::autostart::sandboxed() && crate::util::on_plasma()
}

/// Shows a ringing call's notification: `notification` through GLib, or `ringing` straight to Plasma's server in a
/// sandbox on Plasma, falling back to `notification` should the server not answer.
pub fn send(app: &gtk::Application, ringing: &Ringing, notification: &gio::Notification) {
    let id = glib_id(ringing.token);
    let connection = app.dbus_connection().filter(|_| direct());
    let Some(connection) = connection else {
        app.send_notification(Some(&id), notification);
        return;
    };
    watch(app, &connection);
    let token = ringing.token.to_string();
    let replaces = SHOWN.with(|shown| match shown.borrow().get(&token) {
        Some(Shown::Id(id)) => *id,
        _ => 0,
    });
    SHOWN.with(|shown| shown.borrow_mut().insert(token.clone(), Shown::Asked { withdrawn: false }));
    let parameters = notify_parameters(ringing, replaces);
    let app = app.clone();
    let notification = notification.clone();
    connection.clone().call(Some(SERVER), PATH, SERVER, "Notify", Some(&parameters), Some(glib::VariantTy::new("(u)").expect("a valid type")), gio::DBusCallFlags::NONE, NOTIFY_TIMEOUT, gio::Cancellable::NONE, move |answer| {
        let shown_id = answer.as_ref().ok().and_then(|answer| answer.child_value(0).get::<u32>());
        let Some(new) = shown_id else {
            if let Err(error) = &answer {
                glib::g_warning!("vox-nubis", "a ringing call's notification to {SERVER}: {error}");
            }
            // As GLib would have shown it, unless the ring stopped meanwhile. A later send's notification that is
            // shown already stays, and is not shown twice.
            let before = SHOWN.with(|shown| {
                let mut shown = shown.borrow_mut();
                let before = shown.get(&token).copied();
                if matches!(before, Some(Shown::Asked { .. })) {
                    shown.remove(&token);
                }
                before
            });
            if before == Some(Shown::Asked { withdrawn: false }) {
                app.send_notification(Some(&glib_id(&token)), &notification);
            }
            return;
        };
        let before = SHOWN.with(|shown| shown.borrow().get(&token).copied());
        match before {
            Some(Shown::Asked { withdrawn: false }) => {
                SHOWN.with(|shown| shown.borrow_mut().insert(token, Shown::Id(new)));
            }
            // A later one's answer came first: the newer stays.
            Some(Shown::Id(other)) => {
                if other != new {
                    close(&connection, new);
                }
            }
            Some(Shown::Asked { withdrawn: true }) | None => {
                SHOWN.with(|shown| shown.borrow_mut().remove(&token));
                close(&connection, new);
            }
        }
    });
}

/// Takes a ringing call's notification off the desktop, wherever it was sent.
pub fn withdraw(app: &gtk::Application, token: &str) {
    app.withdraw_notification(&glib_id(token));
    let shown = SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        match shown.get(token).copied() {
            Some(Shown::Asked { .. }) => {
                shown.insert(token.to_string(), Shown::Asked { withdrawn: true });
                None
            }
            Some(Shown::Id(id)) => {
                shown.remove(token);
                Some(id)
            }
            None => None,
        }
    });
    if let (Some(id), Some(connection)) = (shown, CONNECTION.with(|connection| connection.borrow().clone())) {
        close(&connection, id);
    }
}

/// Takes every ringing call's notification sent to the server off the desktop, as the app quits: their buttons would
/// reach nothing. Those whose id has not come back yet are marked withdrawn, and the main loop runs a moment longer
/// (at most [`QUIT_WAIT`]) for the ids, which close them as they come.
pub fn withdraw_all() {
    let Some(connection) = CONNECTION.with(|connection| connection.borrow().clone()) else { return };
    QUITTING.with(|quitting| quitting.set(true));
    let ids: Vec<u32> = SHOWN.with(|shown| {
        let mut shown = shown.borrow_mut();
        let ids = shown.values().filter_map(|shown| if let Shown::Id(id) = shown { Some(*id) } else { None }).collect();
        shown.retain(|_, shown| matches!(shown, Shown::Asked { .. }));
        for asked in shown.values_mut() {
            *asked = Shown::Asked { withdrawn: true };
        }
        ids
    });
    for id in ids {
        close(&connection, id);
    }
    let waiting = || SHOWN.with(|shown| !shown.borrow().is_empty());
    if !waiting() {
        return;
    }
    let context = glib::MainContext::default();
    let timed_out = std::rc::Rc::new(Cell::new(false));
    let timeout = glib::timeout_add_local_once(QUIT_WAIT, glib::clone!(
        #[strong]
        timed_out,
        move || timed_out.set(true)
    ));
    while waiting() && !timed_out.get() {
        context.iteration(true);
    }
    if !timed_out.get() {
        timeout.remove();
    }
}

/// Closes a notification on the server; at once while quitting, else without waiting for the answer.
fn close(connection: &gio::DBusConnection, id: u32) {
    if QUITTING.with(Cell::get) {
        let _ = connection.call_sync(Some(SERVER), PATH, SERVER, "CloseNotification", Some(&(id,).to_variant()), None, gio::DBusCallFlags::NONE, 500, gio::Cancellable::NONE);
        return;
    }
    connection.call(Some(SERVER), PATH, SERVER, "CloseNotification", Some(&(id,).to_variant()), None, gio::DBusCallFlags::NONE, -1, gio::Cancellable::NONE, |_| {});
}

/// `Notify`'s arguments: critical, with the buttons and a click, the picture as image data, under the app's desktop
/// entry. The body is escaped, as Plasma reads markup in it.
fn notify_parameters(ringing: &Ringing, replaces: u32) -> glib::Variant {
    let mut actions: Vec<String> = Vec::new();
    for (label, action) in &ringing.buttons {
        actions.push(action.key().to_string());
        actions.push((*label).to_string());
    }
    actions.push(Action::Open.key().to_string());
    actions.push(String::new());
    let mut hints: HashMap<String, glib::Variant> = HashMap::new();
    hints.insert("urgency".into(), 2u8.to_variant());
    hints.insert("desktop-entry".into(), product::APP_ID.to_variant());
    if let Some(texture) = ringing.picture {
        hints.insert("image-data".into(), image_data(texture));
    }
    let body = ringing.body.map(|body| glib::markup_escape_text(body).to_string()).unwrap_or_default();
    let app_name = glib::application_name().map(|name| name.to_string()).unwrap_or_else(|| product::NAME.to_string());
    (app_name, replaces, product::APP_ID, ringing.title, body, actions, hints, -1i32).to_variant()
}

/// A picture as the spec's `image-data`: width, height, row stride, alpha, bits per sample, channels, and RGBA bytes.
fn image_data(texture: &gdk::Texture) -> glib::Variant {
    let mut downloader = gdk::TextureDownloader::new(texture);
    downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
    let (bytes, stride) = downloader.download_bytes();
    let stride = i32::try_from(stride).unwrap_or(0);
    glib::Variant::tuple_from_iter([
        texture.width().to_variant(),
        texture.height().to_variant(),
        stride.to_variant(),
        true.to_variant(),
        8i32.to_variant(),
        4i32.to_variant(),
        glib::Variant::array_from_fixed_array(&bytes),
    ])
}

/// Watches the server's signals, once: a button runs its action, the activation token before it goes with it, and a
/// notification closed is forgotten.
fn watch(app: &gtk::Application, connection: &gio::DBusConnection) {
    if CONNECTION.with(|watched| watched.borrow().is_some()) {
        return;
    }
    CONNECTION.with(|watched| *watched.borrow_mut() = Some(connection.clone()));
    let activation_token = connection.subscribe_to_signal(Some(SERVER), Some(SERVER), Some("ActivationToken"), Some(PATH), None, gio::DBusSignalFlags::NONE, |signal| {
        if let Some((id, token)) = signal.parameters.get::<(u32, String)>() {
            ACTIVATION.with(|activation| activation.borrow_mut().insert(id, token));
        }
    });
    let weak = app.downgrade();
    let action_invoked = connection.subscribe_to_signal(Some(SERVER), Some(SERVER), Some("ActionInvoked"), Some(PATH), None, gio::DBusSignalFlags::NONE, move |signal| {
        let Some((id, key)) = signal.parameters.get::<(u32, String)>() else { return };
        let activation = ACTIVATION.with(|activation| activation.borrow_mut().remove(&id));
        let Some(token) = token_of(id) else { return };
        let (Some(action), Some(app)) = (Action::from_key(&key), weak.upgrade()) else { return };
        activate(&app, signal.connection, action, &token, activation);
    });
    let closed = connection.subscribe_to_signal(Some(SERVER), Some(SERVER), Some("NotificationClosed"), Some(PATH), None, gio::DBusSignalFlags::NONE, |signal| {
        let Some((id, _reason)) = signal.parameters.get::<(u32, u32)>() else { return };
        ACTIVATION.with(|activation| activation.borrow_mut().remove(&id));
        SHOWN.with(|shown| shown.borrow_mut().retain(|_, shown| *shown != Shown::Id(id)));
    });
    SUBSCRIPTIONS.with(|subscriptions| subscriptions.borrow_mut().extend([activation_token, action_invoked, closed]));
}

/// The conversation whose notification has the server's `id`.
fn token_of(id: u32) -> Option<String> {
    SHOWN.with(|shown| shown.borrow().iter().find(|(_, shown)| **shown == Shown::Id(id)).map(|(token, _)| token.clone()))
}

/// Runs a button's action. With the server's activation token it goes through the app's own `ActivateAction` on the
/// bus, as the portal's would, so GTK hands the token to the window it opens and Wayland lets it come forward.
fn activate(app: &gtk::Application, connection: &gio::DBusConnection, action: Action, token: &str, activation: Option<String>) {
    let target = token.to_variant();
    let (Some(activation), Some(path)) = (activation, app.dbus_object_path()) else {
        app.activate_action(action.action(), Some(&target));
        return;
    };
    let mut platform_data: HashMap<String, glib::Variant> = HashMap::new();
    platform_data.insert("activation-token".into(), activation.to_variant());
    let parameters = (action.action(), vec![target.clone()], platform_data).to_variant();
    let app = app.clone();
    connection.call(Some(product::APP_ID), &path, "org.freedesktop.Application", "ActivateAction", Some(&parameters), None, gio::DBusCallFlags::NONE, -1, gio::Cancellable::NONE, move |answer| {
        if answer.is_err() {
            app.activate_action(action.action(), Some(&target));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_buttons_key_comes_back_as_its_action() {
        for action in Action::ALL {
            assert_eq!(Action::from_key(action.key()), Some(action));
        }
        assert_eq!(Action::from_key("default"), Some(Action::Open), "a click on the popup");
        assert_eq!(Action::from_key("inline-reply"), None);
    }
}
