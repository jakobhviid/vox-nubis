//! The desktop's search (docs/palette.md, section 8; DESIGN.md, "The desktop's search"): GNOME Shell's search provider,
//! `org.gnome.Shell.SearchProvider2`, on the app's own name on the session bus.
//!
//! - **Answered from what the app holds:** Go To's places and ranking (`vox_core::palette::system`), over the list and
//!   the members it has seen. Nothing is asked of the server for a search.
//! - **Started by the search:** the bus starts the app for the Shell's first search where it is not running (its D-Bus
//!   service file runs `vox-nubis --search-provider`), with the window hidden, as at login. A search asked before the
//!   first list has come waits for it, a few seconds at most ([`FIRST_LIST`]); signed out, it finds nothing.
//! - **Not left running against the settings:** started by a search with Run in Background off, the app quits once
//!   no search has come for [`QUIET`] while none of its windows shows.
//! - **Exported before the name is taken** (`crate::application`), so the Shell's first call, which started the app,
//!   finds the object there.

use crate::window::Window;
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::time::{Duration, SystemTime};
use vox_core::palette::quickpick::Hit;
use vox_core::palette::system::{self, GNOME_ROWS};
use vox_core::palette::Target;
use vox_core::talk_api::conversations::ConversationType;

/// Where the Shell finds the provider: the path in `dev.hviid.VoxNubis.search-provider.ini`.
const GNOME_PATH: &str = "/dev/hviid/VoxNubis/SearchProvider";

const GNOME_INTERFACE: &str = r#"<node>
  <interface name="org.gnome.Shell.SearchProvider2">
    <method name="GetInitialResultSet">
      <arg type="as" name="terms" direction="in"/>
      <arg type="as" name="results" direction="out"/>
    </method>
    <method name="GetSubsearchResultSet">
      <arg type="as" name="previous_results" direction="in"/>
      <arg type="as" name="terms" direction="in"/>
      <arg type="as" name="results" direction="out"/>
    </method>
    <method name="GetResultMetas">
      <arg type="as" name="identifiers" direction="in"/>
      <arg type="aa{sv}" name="metas" direction="out"/>
    </method>
    <method name="ActivateResult">
      <arg type="s" name="identifier" direction="in"/>
      <arg type="as" name="terms" direction="in"/>
      <arg type="u" name="timestamp" direction="in"/>
    </method>
    <method name="LaunchSearch">
      <arg type="as" name="terms" direction="in"/>
      <arg type="u" name="timestamp" direction="in"/>
    </method>
  </interface>
</node>"#;

/// How long a search asked as the app starts waits for the first list before it is answered with what there is.
const FIRST_LIST: Duration = Duration::from_secs(10);
/// Started by a search with Run in Background off: how long after the last search, with no window shown, it quits.
const QUIET: Duration = Duration::from_secs(180);

/// Whether the list is there to search.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Readiness {
    /// Starting, or signing in: a search waits for the first list.
    Starting,
    Listed,
    /// Signed out, or the sign-in page shows: nothing to find.
    SignedOut,
}

/// A search waiting for the first list.
struct Waiting {
    terms: Vec<String>,
    invocation: gio::DBusMethodInvocation,
}

struct State {
    window: Weak<Window>,
    readiness: Readiness,
    waiting: Vec<Waiting>,
    /// Started by a search (`--search-provider`): the quiet time is counted.
    started_for_search: bool,
    quiet: Option<glib::SourceId>,
}

thread_local! {
    static STATE: RefCell<State> = const {
        RefCell::new(State { window: Weak::new(), readiness: Readiness::Starting, waiting: Vec::new(), started_for_search: false, quiet: None })
    };
}

/// Puts the provider's object on the bus (`crate::application`'s `dbus_register`, before the name is taken), its
/// calls answered on the main loop.
pub fn export(connection: &gio::DBusConnection) -> Vec<gio::RegistrationId> {
    let mut registered = Vec::new();
    let Ok(node) = gio::DBusNodeInfo::for_xml(GNOME_INTERFACE) else { return registered };
    let Some(interface) = node.lookup_interface("org.gnome.Shell.SearchProvider2") else { return registered };
    let registration = connection.register_object(GNOME_PATH, &interface).method_call(|_, _, _, _, method, parameters, invocation| gnome_call(method, &parameters, invocation)).build();
    match registration {
        Ok(id) => registered.push(id),
        Err(error) => eprintln!("vox-nubis: the search provider could not be put on the bus: {error}"),
    }
    registered
}

/// The app was started for a search (`--search-provider`): it counts the quiet time.
pub fn started_for_search() {
    STATE.with(|state| state.borrow_mut().started_for_search = true);
    asked();
}

/// The window, once made: what the searches are answered from.
pub fn attach(window: &Rc<Window>) {
    STATE.with(|state| state.borrow_mut().window = Rc::downgrade(window));
}

/// A list came from the server (`Window::list_updated`): searches waiting for it are answered.
pub fn listed() {
    settle(Readiness::Listed);
}

/// Signed out, or the sign-in page shows: searches find nothing, and those waiting are answered so.
pub fn signed_out() {
    settle(Readiness::SignedOut);
}

fn settle(readiness: Readiness) {
    let waiting = STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.readiness = readiness;
        std::mem::take(&mut state.waiting)
    });
    for search in waiting {
        answer(&search.terms, search.invocation);
    }
}

fn window() -> Option<Rc<Window>> {
    STATE.with(|state| state.borrow().window.upgrade())
}

fn gnome_call(method: &str, parameters: &glib::Variant, invocation: gio::DBusMethodInvocation) {
    asked();
    match method {
        "GetInitialResultSet" => {
            let Some((terms,)) = parameters.get::<(Vec<String>,)>() else { return invocation.return_value(None) };
            search(terms, invocation);
        }
        // The rows before were cut to what the Shell shows, so the narrower words are searched over every place.
        "GetSubsearchResultSet" => {
            let Some((_, terms)) = parameters.get::<(Vec<String>, Vec<String>)>() else { return invocation.return_value(None) };
            search(terms, invocation);
        }
        "GetResultMetas" => {
            let Some((ids,)) = parameters.get::<(Vec<String>,)>() else { return invocation.return_value(None) };
            let metas: Vec<glib::VariantDict> = window().map(|window| ids.iter().filter_map(|id| meta(&window, id)).collect()).unwrap_or_default();
            let metas: Vec<glib::Variant> = metas.iter().map(glib::VariantDict::end).collect();
            let array = glib::Variant::array_from_iter_with_type(glib::VariantTy::VARDICT, metas);
            invocation.return_value(Some(&glib::Variant::tuple_from_iter([array])));
        }
        "ActivateResult" => {
            if let (Some((id, terms, _)), Some(window)) = (parameters.get::<(String, Vec<String>, u32)>(), window()) {
                open(&window, &id, &system::key(&terms));
            }
            invocation.return_value(None);
        }
        "LaunchSearch" => {
            if let (Some((terms, _)), Some(window)) = (parameters.get::<(Vec<String>, u32)>(), window()) {
                // Go To in the main window, the words typed.
                window.window.present();
                window.palette.open(&window, &terms.join(" "));
            }
            invocation.return_value(None);
        }
        _ => invocation.return_dbus_error("org.freedesktop.DBus.Error.UnknownMethod", method),
    }
}

/// Answers a search now, or once the first list has come.
fn search(terms: Vec<String>, invocation: gio::DBusMethodInvocation) {
    let starting = STATE.with(|state| state.borrow().readiness == Readiness::Starting);
    if !starting {
        return answer(&terms, invocation);
    }
    let first = STATE.with(|state| {
        let mut state = state.borrow_mut();
        state.waiting.push(Waiting { terms, invocation });
        state.waiting.len() == 1
    });
    if first {
        glib::timeout_add_local_once(FIRST_LIST, || {
            let waiting = STATE.with(|state| std::mem::take(&mut state.borrow_mut().waiting));
            for search in waiting {
                answer(&search.terms, search.invocation);
            }
        });
    }
}

fn answer(terms: &[String], invocation: gio::DBusMethodInvocation) {
    let ids: Vec<String> = window().map(|window| hits(&window, terms).iter().map(|hit| hit.id().to_string()).collect()).unwrap_or_default();
    invocation.return_value(Some(&(ids,).to_variant()));
}

/// The places that match, as many as the Shell shows.
fn hits(window: &Rc<Window>, terms: &[String]) -> Vec<Hit> {
    let Some(places) = window.palette.places(window) else { return Vec::new() };
    let learned = window.palette.learned();
    system::search(&places, &learned, terms, SystemTime::now(), GNOME_ROWS)
}

/// A row's name, second line and picture: the conversation's picture where the list has fetched it, else a person's
/// or the app's icon.
fn meta(window: &Rc<Window>, id: &str) -> Option<glib::VariantDict> {
    let session = window.session()?;
    let account = session.account.key();
    let dict = glib::VariantDict::new(None);
    dict.insert("id", id);
    match system::target(id, &account)? {
        Target::Conversation { token, .. } => {
            let conversation = window.driver.conversation(&token)?;
            dict.insert("name", conversation.display_name.as_str());
            if let Some(description) = system::description(&conversation, &session.account.user_id) {
                dict.insert("description", description.as_str());
            }
            match window.loaded_avatar(&conversation).and_then(|texture| gio::BytesIcon::new(&texture.save_to_png_bytes()).serialize()) {
                Some(icon) => dict.insert_value("icon", &icon),
                None if conversation.kind == ConversationType::OneToOne => dict.insert("gicon", "avatar-default-symbolic"),
                None => dict.insert("gicon", vox_core::product::APP_ID),
            }
        }
        Target::Person { .. } => {
            dict.insert("name", title(window, id)?.as_str());
            dict.insert("gicon", "avatar-default-symbolic");
        }
        _ => return None,
    }
    Some(dict)
}

/// A place's name as Go To shows it.
fn title(window: &Rc<Window>, id: &str) -> Option<String> {
    window.palette.places(window)?.iter().find(|candidate| candidate.id() == id).map(|candidate| candidate.entry.title.clone())
}

/// Opens a result in the main window, learned for the words as a pick in Go To is: a conversation, or an empty
/// composer for someone without a one-to-one.
fn open(window: &Rc<Window>, id: &str, key: &str) {
    let Some(session) = window.session() else { return };
    let Some(target) = system::target(id, &session.account.key()) else { return };
    let name = title(window, id);
    window.window.present();
    match target {
        Target::Conversation { token, .. } => {
            // Opening it counts its use (`Window::open_conversation`); the words are learned here.
            window.palette.learn(id, key);
            window.open_conversation(&token);
        }
        Target::Person { user, .. } => {
            window.palette.learn(id, key);
            window.palette.used(id);
            crate::person_composer::show(window, &user, name.as_deref().unwrap_or(&user));
        }
        _ => {}
    }
}

/// A search came: started for searches with Run in Background off, the app quits after the quiet time with no window
/// shown. One timer, moved with each search.
fn asked() {
    let counting = STATE.with(|state| state.borrow().started_for_search);
    if !counting {
        return;
    }
    let quiet = glib::timeout_add_local_once(QUIET, || {
        STATE.with(|state| state.borrow_mut().quiet = None);
        let Some(app) = gio::Application::default().and_downcast::<gtk::Application>() else { return };
        let shown = app.windows().iter().any(|window| window.is_visible());
        let background = window().is_some_and(|window| window.store.settings().run_in_background);
        if !shown && !background {
            app.quit();
        }
    });
    if let Some(previous) = STATE.with(|state| state.borrow_mut().quiet.replace(quiet)) {
        previous.remove();
    }
}
