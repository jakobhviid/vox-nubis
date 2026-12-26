//! The top bar icon (ARCHITECTURE.md, "Running in the background"), as Verso's tray: a StatusNotifierItem with a
//! `com.canonical.dbusmenu` menu, served on the session bus from the app's own process. Both are D-Bus alone, so
//! nothing here needs the toolkit; the window hands it a `View` and takes its `Command`s. KDE Plasma shows it in its
//! system tray; GNOME shows it where the AppIndicator extension is on (Ubuntu and Bazzite ship it), and nowhere on
//! stock GNOME, where the registration fails quietly and is made again whenever a tray starts.
//!
//! The menu: a ringing call with its Answer and Decline, the call this client is in with Mute (or Unmute), Show Call
//! and Leave Call, so a call out of sight is still in reach (GNOME lets no app keep a window on top), then
//! Open Vox Nubis and, while there are some, New Messages in N Conversations, the account's status as radio items,
//! Preferences… and, at the foot, Quit Vox Nubis, as KDE's own tray items and the apps that use GNOME's AppIndicator
//! end. What counts and which state the icon shows are the store's (`vox_core::store::summary`), the menu's words the
//! core's (`vox_core::background`), as the Mac's menu bar item has them. A tray's activation token, sent before a
//! click, is kept for the window the click shows.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vox_core::background;
use vox_core::store::summary::{self, Badge};
use vox_core::i18n::{fill, tr};

use tokio::sync::mpsc::UnboundedSender;
use zbus::object_server::SignalEmitter;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

use vox_core::product;

const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
/// A menu item's properties, by dbusmenu's names (`label`, `enabled`, `type`, `toggle-type`, `toggle-state`).
type Properties = HashMap<String, OwnedValue>;
/// One item and its children, dbusmenu's `(ia{sv}av)`.
type Layout = (i32, Properties, Vec<OwnedValue>);
/// Icons as pixels, which the item never sends (it names an icon): StatusNotifierItem's `a(iiay)`.
type Pixmaps = Vec<(i32, i32, Vec<u8>)>;

/// The account's statuses, as the account menu at the sidebar's foot has them: the key the window's `status` action
/// takes, and the label (`vox_core::statuses::SETTABLE`).
fn statuses() -> impl Iterator<Item = (&'static str, &'static str)> {
    vox_core::statuses::SETTABLE.iter().map(|(_, key, label)| (*key, *label))
}

/// A call ringing here: its conversation and what the menu says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ringing {
    pub token: String,
    /// "Bob is calling", or "Call in Design review" (`vox_core::calls::Announcement::notification_title`).
    pub title: String,
    /// The words of the call's buttons: Answer and Decline for a person calling, Join and Dismiss for a group's call.
    pub answer: String,
    pub decline: String,
}

/// What the icon and its menu show, as the window last said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    /// Who is signed in; none while signed out, and the menu then has no statuses.
    pub signed_in: Option<String>,
    /// The account's status, a key of `vox_core::statuses::SETTABLE`; empty while it is not known (no item marked).
    pub status: String,
    /// How many conversations have unread messages that alert, a breakout room's in its main conversation
    /// (`vox_core::store::summary::AccountSummary::unread_conversations`).
    pub unread_conversations: usize,
    /// The newest of them, which New Messages in N Conversations opens.
    pub first_unread: Option<String>,
    /// The call ringing, the first if several are.
    pub ringing: Option<Ringing>,
    /// The name of the conversation whose call this client is in.
    pub call: Option<String>,
    /// That call's microphone is muted: the menu offers Unmute rather than Mute.
    pub call_muted: bool,
    /// The icon in colour rather than symbolic (Preferences, Top Bar Icon).
    pub colour: bool,
    /// The icon shows (Preferences, Top Bar Icon); hidden, the item says it is `Passive`.
    pub shown: bool,
    /// Where the icons are when the icon theme has none (`IconThemePath`): the app's own icon folder.
    pub icon_folder: String,
}

impl Default for View {
    fn default() -> Self {
        Self { signed_in: None, status: String::new(), unread_conversations: 0, first_unread: None, ringing: None, call: None, call_muted: false, colour: false, shown: true, icon_folder: String::new() }
    }
}

/// What the menu asks of the window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Show the main window.
    Open,
    /// Show the main window with a conversation open: the newest with unread messages that alert.
    OpenConversation(String),
    Preferences,
    /// Set the account's status, a key of `vox_core::statuses::SETTABLE`.
    Status(String),
    /// Join the ringing call in a conversation, without showing the main window.
    Answer(String),
    /// Stop that call's ringing.
    Decline(String),
    /// Mute or unmute the call's microphone.
    ToggleMute,
    ShowCall,
    LeaveCall,
    Quit,
}

/// One line of the menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    /// A grey line, saying what is.
    Text(String),
    Separator,
    Action(String, Command),
    /// One of a group of radio items, and whether it is the one chosen.
    Radio(String, Command, bool),
}

impl View {
    /// The state the icon shows, the most pressing first: a call ringing, then one this client is in, then unread
    /// messages (`vox_core::store::summary::badge`).
    pub fn state(&self) -> Badge {
        summary::badge(self.ringing.is_some(), self.call.is_some(), self.unread_conversations > 0)
    }

    /// The icon for the state (DESIGN.md, "The icon"): the symbolic cloud, which the top bar colours as its own, or the
    /// blue cloud, each with the state's badge.
    pub fn icon(&self) -> String {
        let id = product::APP_ID;
        let state = match self.state() {
            Badge::Ringing => Some("ringing"),
            Badge::InCall => Some("call"),
            Badge::Unread => Some("unread"),
            Badge::None => None,
        };
        match (self.colour, state) {
            (true, Some(state)) => format!("{id}-tray-{state}"),
            (true, None) => format!("{id}-tray"),
            (false, Some(state)) => format!("{id}-{state}-symbolic"),
            (false, None) => format!("{id}-symbolic"),
        }
    }

    /// What the tooltip says under the app's name.
    pub fn status_line(&self) -> String {
        if let Some(ringing) = &self.ringing {
            return ringing.title.clone();
        }
        if let Some(call) = &self.call {
            // Translators: the top bar icon's tooltip and menu while one is in a call: {name} is the conversation's
            // name.
            return fill(tr("Call: {name}"), &[("name", call)]);
        }
        if self.signed_in.is_none() {
            return tr("Not signed in").into();
        }
        if self.unread_conversations > 0 {
            return background::new_messages_title(self.unread_conversations);
        }
        String::new()
    }

    /// Every line of the menu, in order.
    pub fn lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        if let Some(ringing) = &self.ringing {
            lines.push(Line::Text(ringing.title.clone()));
            lines.push(Line::Action(ringing.answer.clone(), Command::Answer(ringing.token.clone())));
            lines.push(Line::Action(ringing.decline.clone(), Command::Decline(ringing.token.clone())));
            lines.push(Line::Separator);
        }
        if let Some(call) = &self.call {
            // The call window's own title.
            lines.push(Line::Text(fill(tr("Call: {name}"), &[("name", call)])));
            // Translators: items of the top bar icon's menu during a call.
            lines.push(Line::Action(if self.call_muted { tr("Unmute") } else { tr("Mute") }.into(), Command::ToggleMute));
            lines.push(Line::Action(tr("Show Call").into(), Command::ShowCall));
            lines.push(Line::Action(tr("Leave Call").into(), Command::LeaveCall));
            lines.push(Line::Separator);
        }
        match &self.signed_in {
            Some(_) => {
                lines.push(Line::Action(background::open_title(), Command::Open));
                if let Some(token) = self.first_unread.as_ref().filter(|_| self.unread_conversations > 0) {
                    lines.push(Line::Action(background::new_messages_title(self.unread_conversations), Command::OpenConversation(token.clone())));
                }
            }
            None => {
                lines.push(Line::Text(tr("Not signed in").into()));
                lines.push(Line::Action(tr("Sign In…").into(), Command::Open));
            }
        }
        if self.signed_in.is_some() {
            lines.push(Line::Separator);
            for (key, label) in statuses() {
                lines.push(Line::Radio(tr(label).into(), Command::Status(key.into()), self.status == key));
            }
        }
        lines.push(Line::Separator);
        lines.push(Line::Action(tr("Preferences…").into(), Command::Preferences));
        lines.push(Line::Action(background::quit_title(), Command::Quit));
        lines
    }
}

/// A line's id in the menu, the same for the same item whatever else the menu holds: a tray keeps what it knows of an
/// item by its id, so an id that came to mean another item (a grey line where an action was) showed the old one's look.
/// Separators are numbered by their place.
fn item_id(line: &Line, index: usize) -> i32 {
    match line {
        Line::Separator => 100 + index as i32,
        Line::Text(_) if index == 0 => 10,
        Line::Text(_) => 20 + index as i32,
        Line::Action(label, Command::Open) if label.ends_with('…') => 2,
        Line::Action(_, command) | Line::Radio(_, command, _) => match command {
            Command::Open => 1,
            Command::Preferences => 3,
            Command::Quit => 4,
            Command::Answer(_) => 5,
            Command::Decline(_) => 6,
            Command::ShowCall => 7,
            Command::LeaveCall => 8,
            Command::OpenConversation(_) => 9,
            Command::ToggleMute => 11,
            Command::Status(key) => 50 + statuses().position(|(known, _)| known == key).unwrap_or(0) as i32,
        },
    }
}

/// The lines with their ids.
fn with_ids(lines: &[Line]) -> impl Iterator<Item = (i32, &Line)> {
    lines.iter().enumerate().map(|(index, line)| (item_id(line, index), line))
}

/// The menu's layout as dbusmenu wants it: the root (id 0) with one child per line.
fn layout(lines: &[Line]) -> Layout {
    let children = with_ids(lines)
        .filter_map(|(id, line)| {
            let item: Layout = (id, properties(line), Vec::new());
            OwnedValue::try_from(Value::from(item)).ok()
        })
        .collect();
    let mut root = HashMap::new();
    root.insert("children-display".to_owned(), owned("submenu"));
    (0, root, children)
}

/// Every property an item has, each said even where it is dbusmenu's default, so a tray that merges what it is told
/// into what it knew is left nothing stale.
fn properties(line: &Line) -> Properties {
    let (kind, label, enabled, toggle, state) = match line {
        Line::Text(label) => ("standard", label.as_str(), false, "", -1),
        Line::Separator => ("separator", "", true, "", -1),
        Line::Action(label, _) => ("standard", label.as_str(), true, "", -1),
        Line::Radio(label, _, chosen) => ("standard", label.as_str(), true, "radio", i32::from(*chosen)),
    };
    let mut properties = HashMap::new();
    properties.insert("type".to_owned(), owned(kind));
    properties.insert("label".to_owned(), owned(label));
    properties.insert("enabled".to_owned(), OwnedValue::from(enabled));
    properties.insert("visible".to_owned(), OwnedValue::from(true));
    properties.insert("toggle-type".to_owned(), owned(toggle));
    properties.insert("toggle-state".to_owned(), OwnedValue::from(state));
    properties
}

fn owned(text: &str) -> OwnedValue {
    OwnedValue::try_from(Value::from(text)).expect("a string is a value")
}

/// How long an activation token a tray sent is kept for the click it came before: the click's command follows it at
/// once, so an older one belongs to a click that showed nothing.
const TOKEN_KEPT: Duration = Duration::from_secs(5);

/// Whether a tray took the item: unknown until the first registration has its answer.
const TRAY_UNKNOWN: u8 = 0;
const TRAY_SHOWN: u8 = 1;
const TRAY_NONE: u8 = 2;

struct Shared {
    view: Mutex<View>,
    revision: Mutex<u32>,
    commands: UnboundedSender<Command>,
    tray: AtomicU8,
    /// The activation token the tray sent last, and when.
    activation: Mutex<Option<(String, Instant)>>,
}

impl Shared {
    fn view(&self) -> View {
        self.view.lock().expect("tray view lock").clone()
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    fn take_token(&self) -> Option<String> {
        let taken = self.activation.lock().expect("tray token lock").take();
        taken.filter(|(_, when)| when.elapsed() < TOKEN_KEPT).map(|(token, _)| token)
    }
}

/// `org.kde.StatusNotifierItem`: the icon itself.
struct Item {
    shared: Arc<Shared>,
}

/// The item's status: `Passive` while hidden, which GNOME's AppIndicator extension hides and KDE's tray keeps among its
/// hidden items; `NeedsAttention` while a call rings, which trays mark.
fn item_status(view: &View) -> &'static str {
    match (view.shown, view.state()) {
        (false, _) => "Passive",
        (true, Badge::Ringing) => "NeedsAttention",
        (true, _) => "Active",
    }
}

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "Communications"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "vox-nubis"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        product::NAME
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        item_status(&self.shared.view())
    }

    #[zbus(property)]
    fn window_id(&self) -> i32 {
        0
    }

    #[zbus(property)]
    fn icon_name(&self) -> String {
        self.shared.view().icon()
    }

    /// Where the icons are when the desktop's icon theme lacks them: the release tarball and a checkout keep them in a
    /// folder of their own. Empty in a Flatpak, whose exported icons the desktop's theme has.
    #[zbus(property)]
    fn icon_theme_path(&self) -> String {
        self.shared.view().icon_folder
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Pixmaps {
        Vec::new()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> String {
        View { ringing: Some(Ringing { token: String::new(), title: String::new(), answer: String::new(), decline: String::new() }), ..self.shared.view() }.icon()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pixmaps, String, String) {
        let view = self.shared.view();
        (view.icon(), Vec::new(), product::NAME.to_owned(), view.status_line())
    }

    /// A click shows the menu rather than calling `Activate`, as Verso's does.
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        true
    }

    #[zbus(property)]
    fn menu(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    /// A double click, as GNOME's AppIndicator extension sends it (a click shows the menu): the window.
    fn activate(&self, _x: i32, _y: i32) {
        self.shared.send(Command::Open);
    }

    /// An activation token, which a tray sends just before a click (StatusNotifierItem's newer method): GNOME's
    /// AppIndicator extension sends one before each menu item's click and before `Activate`. With it, the window the
    /// click shows may take the focus on Wayland ([`Tray::take_activation_token`]).
    fn provide_xdg_activation_token(&self, token: String) {
        *self.shared.activation.lock().expect("tray token lock") = Some((token, Instant::now()));
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {}

    fn context_menu(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_attention_icon(emitter: &SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_status(emitter: &SignalEmitter<'_>, status: &str) -> zbus::Result<()>;
}

/// `com.canonical.dbusmenu`: the menu, flat, built anew from the view at each change.
struct Menu {
    shared: Arc<Shared>,
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        let folder = self.shared.view().icon_folder;
        if folder.is_empty() {
            Vec::new()
        } else {
            vec![folder]
        }
    }

    fn get_layout(&self, _parent_id: i32, _recursion_depth: i32, _property_names: Vec<String>) -> (u32, Layout) {
        (*self.shared.revision.lock().expect("tray revision lock"), layout(&self.shared.view().lines()))
    }

    fn get_group_properties(&self, ids: Vec<i32>, _property_names: Vec<String>) -> Vec<(i32, Properties)> {
        let lines = self.shared.view().lines();
        let wanted = |id: &i32| ids.is_empty() || ids.contains(id);
        with_ids(&lines).map(|(id, line)| (id, properties(line))).filter(|(id, _)| wanted(id)).collect()
    }

    fn get_property(&self, id: i32, name: &str) -> zbus::fdo::Result<OwnedValue> {
        let lines = self.shared.view().lines();
        let (_, line) = with_ids(&lines).find(|(known, _)| *known == id).ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("no item {id}")))?;
        properties(line).remove(name).ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("no property {name}")))
    }

    fn event(&self, id: i32, event_id: &str, _data: OwnedValue, _timestamp: u32) {
        if event_id != "clicked" {
            return;
        }
        let lines = self.shared.view().lines();
        let found = with_ids(&lines).find(|(known, _)| *known == id).map(|(_, line)| line.clone());
        if let Some(Line::Action(_, command) | Line::Radio(_, command, _)) = found {
            self.shared.send(command);
        }
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        for (id, event_id, data, timestamp) in events {
            self.event(id, &event_id, data, timestamp);
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(signal)]
    async fn layout_updated(emitter: &SignalEmitter<'_>, revision: u32, parent: i32) -> zbus::Result<()>;
}

/// The icon on the session bus, for as long as this lives: dropping it takes the item off the bus, and the tray drops
/// it.
pub struct Tray {
    connection: zbus::Connection,
    shared: Arc<Shared>,
    keeper: tokio::task::JoinHandle<()>,
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.keeper.abort();
    }
}

impl Tray {
    /// Serves the icon on a connection of its own to the session bus and registers it with the desktop's tray, again
    /// whenever a tray starts. Runs on a tokio runtime. None where the session bus cannot be reached.
    pub async fn start(view: View, commands: UnboundedSender<Command>) -> Option<Tray> {
        let connection = zbus::Connection::session().await.ok()?;
        let shared = Arc::new(Shared { view: Mutex::new(view), revision: Mutex::new(1), commands, tray: AtomicU8::new(TRAY_UNKNOWN), activation: Mutex::new(None) });
        let server = connection.object_server();
        if server.at(ITEM_PATH, Item { shared: shared.clone() }).await.is_err() || server.at(MENU_PATH, Menu { shared: shared.clone() }).await.is_err() {
            return None;
        }
        let (kept, registered) = (connection.clone(), shared.clone());
        let keeper = tokio::spawn(async move {
            register(&kept, &registered).await;
            let Ok(bus) = zbus::fdo::DBusProxy::new(&kept).await else { return };
            let Ok(mut owners) = bus.receive_name_owner_changed_with_args(&[(0, WATCHER)]).await else { return };
            use futures_util::StreamExt;
            while let Some(change) = owners.next().await {
                if change.args().is_ok_and(|args| args.new_owner().is_some()) {
                    register(&kept, &registered).await;
                } else {
                    registered.tray.store(TRAY_NONE, Ordering::Relaxed);
                }
            }
        });
        Some(Tray { connection, shared, keeper })
    }

    /// Whether a tray shows the icon: one took it, and it is not hidden. False until the tray has answered.
    pub fn is_shown(&self) -> bool {
        self.shared.view().shown && self.shared.tray.load(Ordering::Relaxed) == TRAY_SHOWN
    }

    /// The activation token the tray sent with the click just made, once: the window that click shows takes the focus
    /// with it. None when the tray sent none, or only long ago.
    pub fn take_activation_token(&self) -> Option<String> {
        self.shared.take_token()
    }

    /// Shows `view`: the icon, its tooltip, its status and the menu follow. Nothing is said when nothing changed.
    pub async fn update(&self, view: View) {
        let revision = {
            let mut current = self.shared.view.lock().expect("tray view lock");
            if *current == view {
                return;
            }
            *current = view.clone();
            let mut revision = self.shared.revision.lock().expect("tray revision lock");
            *revision += 1;
            *revision
        };
        let server = self.connection.object_server();
        if let Ok(menu) = server.interface::<_, Menu>(MENU_PATH).await {
            let _ = Menu::layout_updated(menu.signal_emitter(), revision, 0).await;
        }
        if let Ok(item) = server.interface::<_, Item>(ITEM_PATH).await {
            let emitter = item.signal_emitter();
            let _ = Item::new_icon(emitter).await;
            let _ = Item::new_attention_icon(emitter).await;
            let _ = Item::new_tool_tip(emitter).await;
            let _ = Item::new_status(emitter, item_status(&view)).await;
        }
    }
}

async fn register(connection: &zbus::Connection, shared: &Shared) {
    let outcome = connection.call_method(Some(WATCHER), "/StatusNotifierWatcher", Some(WATCHER), "RegisterStatusNotifierItem", &(ITEM_PATH,)).await;
    shared.tray.store(if outcome.is_ok() { TRAY_SHOWN } else { TRAY_NONE }, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn view() -> View {
        View { signed_in: Some("Alice".into()), status: "online".into(), ..View::default() }
    }

    fn ringing() -> Ringing {
        Ringing { token: "abc".into(), title: "Bob is calling".into(), answer: "Answer".into(), decline: "Decline".into() }
    }

    #[test]
    fn an_activation_token_is_taken_once_and_only_while_fresh() {
        let (commands, _asked) = tokio::sync::mpsc::unbounded_channel();
        let shared = Arc::new(Shared { view: Mutex::new(view()), revision: Mutex::new(1), commands, tray: AtomicU8::new(TRAY_UNKNOWN), activation: Mutex::new(None) });
        let item = Item { shared: shared.clone() };
        assert_eq!(shared.take_token(), None, "none before the tray sends one");
        item.provide_xdg_activation_token("token-1".into());
        assert_eq!(shared.take_token().as_deref(), Some("token-1"));
        assert_eq!(shared.take_token(), None, "a token is used once");
        *shared.activation.lock().unwrap() = Some(("stale".into(), Instant::now() - TOKEN_KEPT));
        assert_eq!(shared.take_token(), None, "an old one belonged to another click");
    }

    #[test]
    fn no_status_is_marked_while_it_is_not_known() {
        let lines = View { signed_in: Some("Alice".into()), ..View::default() }.lines();
        assert!(!lines.iter().any(|line| matches!(line, Line::Radio(_, _, true))), "nothing claimed before the server says");
    }

    #[test]
    fn the_menu_opens_the_window_sets_the_status_and_quits_last() {
        let lines = view().lines();
        assert_eq!(lines[0], Line::Action("Open Vox Nubis".into(), Command::Open), "the window, first");
        assert_eq!(lines[1], Line::Separator);
        assert_eq!(lines[2], Line::Radio("Online".into(), Command::Status("online".into()), true));
        assert_eq!(lines[5], Line::Radio("Do Not Disturb".into(), Command::Status("dnd".into()), false));
        assert_eq!(lines.last(), Some(&Line::Action("Quit Vox Nubis".into(), Command::Quit)), "Quit at the foot");
        let signed_out = View::default().lines();
        assert_eq!(signed_out[0], Line::Text("Not signed in".into()));
        assert!(!signed_out.iter().any(|line| matches!(line, Line::Radio(..))), "no status without an account");
    }

    #[test]
    fn unread_messages_offer_the_newest_in_the_cores_words() {
        let unread = View { unread_conversations: 3, first_unread: Some("design".into()), ..view() };
        let lines = unread.lines();
        assert_eq!(lines[0], Line::Action("Open Vox Nubis".into(), Command::Open));
        assert_eq!(lines[1], Line::Action("New Messages in 3 Conversations".into(), Command::OpenConversation("design".into())));
        assert_eq!(lines[2], Line::Separator);
        assert_eq!(unread.status_line(), "New Messages in 3 Conversations", "the tooltip says the same");
        assert!(!view().lines().iter().any(|line| matches!(line, Line::Action(_, Command::OpenConversation(_)))), "none while all is read");
        let ids: Vec<i32> = with_ids(&lines).map(|(id, _)| id).collect();
        assert_eq!(ids.len(), ids.iter().collect::<std::collections::HashSet<_>>().len(), "every id once");
    }

    #[test]
    fn a_ringing_call_and_the_call_this_client_is_in_come_first() {
        let lines = View { ringing: Some(ringing()), call: Some("Design review".into()), ..view() }.lines();
        assert_eq!(lines[0], Line::Text("Bob is calling".into()));
        assert_eq!(lines[1], Line::Action("Answer".into(), Command::Answer("abc".into())));
        assert_eq!(lines[2], Line::Action("Decline".into(), Command::Decline("abc".into())));
        assert_eq!(lines[3], Line::Separator);
        assert_eq!(lines[4], Line::Text("Call: Design review".into()));
        assert_eq!(lines[5], Line::Action("Mute".into(), Command::ToggleMute));
        assert_eq!(lines[6], Line::Action("Show Call".into(), Command::ShowCall));
        assert_eq!(lines[7], Line::Action("Leave Call".into(), Command::LeaveCall));
        let muted = View { call: Some("Design review".into()), call_muted: true, ..view() }.lines();
        assert_eq!(muted[1], Line::Action("Unmute".into(), Command::ToggleMute));
        let ids: Vec<i32> = with_ids(&lines).map(|(id, _)| id).collect();
        assert_eq!(ids.len(), ids.iter().collect::<std::collections::HashSet<_>>().len(), "every id once");
    }

    #[test]
    fn the_icon_shows_the_most_pressing_state() {
        assert_eq!(view().icon(), "dev.hviid.VoxNubis-symbolic");
        assert_eq!(View { unread_conversations: 1, ..view() }.icon(), "dev.hviid.VoxNubis-unread-symbolic");
        assert_eq!(View { unread_conversations: 1, call: Some("Bob".into()), ..view() }.icon(), "dev.hviid.VoxNubis-call-symbolic");
        assert_eq!(View { unread_conversations: 1, call: Some("Bob".into()), ringing: Some(ringing()), ..view() }.icon(), "dev.hviid.VoxNubis-ringing-symbolic");
        assert_eq!(View { colour: true, ..view() }.icon(), "dev.hviid.VoxNubis-tray");
        assert_eq!(View { colour: true, unread_conversations: 2, ..view() }.icon(), "dev.hviid.VoxNubis-tray-unread");
        assert_eq!(item_status(&View { ringing: Some(ringing()), ..view() }), "NeedsAttention");
        assert_eq!(item_status(&View { ringing: Some(ringing()), shown: false, ..view() }), "Passive", "hidden stays hidden");
        assert_eq!(item_status(&view()), "Active");
    }

    #[test]
    fn the_layout_has_one_child_per_line_and_radio_items_say_their_state() {
        let lines = view().lines();
        let (root, properties_of_root, children) = layout(&lines);
        assert_eq!(root, 0);
        assert!(properties_of_root.contains_key("children-display"));
        assert_eq!(children.len(), lines.len());
        assert_eq!(children[0].value_signature().to_string(), "(ia{sv}av)");
        let ids: Vec<i32> = with_ids(&lines).map(|(id, _)| id).collect();
        assert_eq!(ids.len(), ids.iter().collect::<std::collections::HashSet<_>>().len(), "every id once");
        let ringing_lines = View { ringing: Some(ringing()), ..view() }.lines();
        let open_id = |lines: &[Line]| with_ids(lines).find(|(_, line)| matches!(line, Line::Action(_, Command::Open))).map(|(id, _)| id);
        assert_eq!(open_id(&lines), open_id(&ringing_lines), "an item keeps its id as others come and go");
        let online = properties(&lines[2]);
        assert_eq!(i32::try_from(&online["toggle-state"]).unwrap(), 1);
        assert_eq!(<&str>::try_from(&online["toggle-type"]).unwrap(), "radio");
    }
}
