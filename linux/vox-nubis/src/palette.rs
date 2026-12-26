//! Go To on GNOME (docs/palette.md; DESIGN.md, "Go To"): Ctrl+K, the sidebar's search button, or typing in the list.
//! One flat list of places, people, commands and Preferences' rows, ranked by the shared engine (`vox_core::palette`).
//!
//! - **The window** is an `AdwDialog` of a fixed size, built once and kept, so it opens at once: a search entry in a
//!   flat header, and a `GtkListView` over a `gio::ListStore` below. The focus stays in the entry; the arrows and Page
//!   Up and Page Down move the selection. Narrow, libadwaita shows it as a bottom sheet.
//! - **What it searches** is gathered as it opens (the places folded again only when the list or the members seen
//!   changed), and the clock is taken then, so the order holds still while it is open: the list changing behind it
//!   (a new message reordering conversations) applies at the next opening.
//! - **The server's people** are asked once typing rests for 250 ms, from two letters, and added below the local
//!   rows, above "Search messages for", so nothing above them moves; an answer to an older text is dropped.
//! - **Message mode** (Ctrl+Shift+K, or the list's last row, "Search messages for") is the same window with a
//!   "Messages" chip before the entry: the messages the open timeline holds at once, then the server's below once
//!   typing rests, a page at a time as the selection nears the end. Backspace in the empty entry goes back.
//! - **Orca** hears the selected row as one line (its title, kind, why, unread count and key) while the focus stays in
//!   the entry: the row is the entry's active descendant, and is announced.
//!
//! What it learns is kept per device in the app's data folder (`vox_core::palette::STORE_FILE`), written a few seconds
//! after a change and when the app quits, never on a timer of its own.

use crate::areas::Area;
use crate::tasks;
use crate::window::Window;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, Ref, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use vox_core::conversations::ConversationList;
use vox_core::i18n::{fill, tr, tr_n};
use vox_core::palette::commands::{self, Context, ConversationContext, Platform};
use vox_core::palette::messages::{self, Found, FoundAction};
use vox_core::palette::quickpick::{byte_ranges, Candidate, FileStore, Hit, Kind, Query, Ranker, Results, Store};
use vox_core::palette::sources::{self, Members, RowAction};
use vox_core::palette::{conversation_id, Target};
use vox_core::settings_rows::{self, SettingId};
use vox_core::store::{AccountKey, ConversationKey};
use vox_core::talk_api::conversations::{Conversation, ConversationType};
use vox_core::talk_api::participants::{Participant, ParticipantSource};
use vox_core::talk_api::search::MessageSearch;

/// How long after a change what was learned is written: picks come in bursts, a file write per pick is not needed.
const SAVE_AFTER: Duration = Duration::from_secs(3);
/// The places shown before anything is typed.
const INITIAL_ROWS: usize = 8;
/// The pause in typing before the server is asked for people.
const SERVER_PAUSE: Duration = Duration::from_millis(250);
/// How many of the server's people are asked for.
const SERVER_PEOPLE: u32 = 10;
/// Page Up and Page Down move the selection this many rows.
const PAGE: i64 = 8;
/// How long after opening the first row is said: a screen reader announces the window and the entry first.
const OPENING_PAUSE: Duration = Duration::from_millis(300);
/// Conversations with Anna asks the members of this many groups not seen yet, the most recently active.
const MEMBERS_ASKED: usize = 30;
/// In message mode, the server's next page is asked for when the selection is this near the last row.
const NEAR_THE_END: u32 = 4;

pub struct Palette {
    learned: RefCell<FileStore>,
    members: RefCell<Members>,
    /// Changes with every member list remembered: the places are folded again at the next opening.
    members_version: Cell<u64>,
    save_pending: Cell<bool>,
    ui: RefCell<Option<Rc<Ui>>>,
    /// The places as last folded, with what they were folded from.
    places: RefCell<Option<FoldedPlaces>>,
}

struct FoldedPlaces {
    /// Each account's list, in the accounts' order.
    lists: Vec<Arc<ConversationList>>,
    members: u64,
    /// The accounts and their labels, in the same order.
    accounts: Vec<(String, String)>,
    candidates: Rc<Vec<Candidate>>,
    users: Rc<HashSet<String>>,
    owners: Rc<HashMap<String, String>>,
}

impl Palette {
    pub fn new(path: std::path::PathBuf) -> Rc<Self> {
        Rc::new(Palette {
            learned: RefCell::new(FileStore::open(path)),
            members: RefCell::new(Members::default()),
            members_version: Cell::new(0),
            save_pending: Cell::new(false),
            ui: RefCell::new(None),
            places: RefCell::new(None),
        })
    }

    /// What was learned, to rank by.
    pub fn learned(&self) -> Ref<'_, Store> {
        Ref::map(self.learned.borrow(), FileStore::store)
    }

    /// A conversation's participants as just fetched, on `account`: its members, for two names finding it.
    pub fn remember_members(&self, account: &str, token: &str, participants: &[Participant], own_user: &str) {
        self.members.borrow_mut().remember(account, token, participants, own_user);
        self.members_version.set(self.members_version.get() + 1);
    }

    /// `id` was used: a place opened from anywhere, a command run.
    pub fn used(self: &Rc<Self>, id: &str) {
        self.change(|store| store.used(id, SystemTime::now()));
    }

    /// `id` was picked in Go To for the typed text's key (`Query::key`): used, and learned for the text.
    fn picked(self: &Rc<Self>, id: &str, key: &str) {
        self.change(|store| store.picked(id, key, SystemTime::now()));
    }

    /// `id` was picked for the text's key, its use counted where it opens: in Go To, and in the desktop's search
    /// (`crate::search_provider`).
    pub fn learn(self: &Rc<Self>, id: &str, key: &str) {
        self.change(|store| store.learn(id, key, SystemTime::now()));
    }

    /// Ctrl+Delete on a row of the empty list: what was learned about it goes.
    fn forget(self: &Rc<Self>, id: &str) {
        self.change(|store| store.forget(id));
    }

    /// Forget in Preferences, Privacy: everything learned goes, written at once.
    pub fn forget_all(self: &Rc<Self>) {
        self.change(Store::forget_all);
        self.save_now();
    }

    /// An account signed out: its places go, the rest of what was learned stays.
    pub fn forget_account(self: &Rc<Self>, account: &str) {
        self.members.borrow_mut().clear();
        self.places.borrow_mut().take();
        self.change(|store| store.retain(|id| !vox_core::palette::belongs_to(id, account)));
        self.save_now();
    }

    fn change(self: &Rc<Self>, change: impl FnOnce(&mut Store)) {
        self.learned.borrow_mut().change(change);
        if self.save_pending.replace(true) {
            return;
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(SAVE_AFTER, move || {
            if let Some(this) = weak.upgrade() {
                this.save_now();
            }
        });
    }

    /// Writes what changed now (quitting, Forget).
    pub fn save_now(&self) {
        self.save_pending.set(false);
        if let Err(error) = self.learned.borrow_mut().save() {
            log::warn!("what Go To learned could not be written: {error}");
        }
    }

    /// Ctrl+K: opens Go To, or closes it when it shows.
    pub fn toggle(self: &Rc<Self>, window: &Rc<Window>) {
        if let Some(ui) = self.showing() {
            ui.close();
            return;
        }
        self.open(window, "");
    }

    /// The conversation list changed (`Window::render_list`): while Go To shows, its rows' unread counts follow at
    /// once (the open conversation read, a message come), the rows holding still.
    pub fn list_changed(&self, account: &AccountKey, list: &ConversationList) {
        if let Some(ui) = self.showing() {
            ui.counts_changed(account, list);
        }
    }

    /// Go To's window, while it shows and is not closing.
    fn showing(&self) -> Option<Rc<Ui>> {
        self.ui.borrow().clone().filter(|ui| ui.dialog.parent().is_some() && !ui.closing.get())
    }

    /// Opens Go To with `text` typed (the letter typed in the list, or nothing).
    pub fn open(self: &Rc<Self>, window: &Rc<Window>, text: &str) {
        self.show(window, text, Mode::Main);
    }

    /// Ctrl+Shift+K (and Ctrl+Shift+F): message mode, with `term` (the text selected in the timeline) or nothing.
    /// Showing already, it goes to message mode with the text typed, or closes from message mode, as Ctrl+K does.
    pub fn open_messages(self: &Rc<Self>, window: &Rc<Window>, term: Option<String>) {
        if let Some(ui) = self.showing() {
            match ui.mode.get() {
                Mode::Messages => {
                    ui.close();
                }
                Mode::Main => ui.to_messages(term.unwrap_or_else(|| ui.entry.text().trim().to_string())),
            }
            return;
        }
        self.show(window, term.as_deref().unwrap_or(""), Mode::Messages);
    }

    fn show(self: &Rc<Self>, window: &Rc<Window>, text: &str, mode: Mode) {
        // Before the first connection too: the cached list and messages are searched (docs/store.md, 6.5).
        if window.kept_account().is_none() {
            return;
        }
        let existing = self.ui.borrow().clone();
        let ui = existing.unwrap_or_else(|| {
            let ui = Ui::build(self, window);
            *self.ui.borrow_mut() = Some(ui.clone());
            ui
        });
        // Still closing (its animation runs): shown again once it has closed, so nothing asked for meanwhile is lost
        // with the closing window.
        if ui.closing.get() {
            *ui.reopen.borrow_mut() = Some((text.to_string(), mode));
            return;
        }
        *ui.opened.borrow_mut() = Some(self.gather(window));
        if ui.dialog.parent().is_none() {
            // Over the window it was asked from: the call's, when that one is in front, as on the Mac.
            let call = window.call_window_in_front();
            ui.over_call.set(call.is_some());
            match call {
                Some(call) => ui.dialog.present(Some(&call)),
                None => ui.dialog.present(Some(&window.window)),
            }
        }
        ui.last_text.borrow_mut().take();
        ui.loaded.borrow_mut().take();
        ui.aside.borrow_mut().take();
        *ui.filter.borrow_mut() = Filter::None;
        ui.set_mode(mode);
        // The first row is said once Orca has followed the focus into the entry: said at once, the focus change
        // would cut it off.
        ui.opening.set(true);
        ui.entry.set_text(text);
        ui.entry.grab_focus();
        ui.entry.set_position(-1);
        ui.refresh();
        let weak = Rc::downgrade(&ui);
        glib::timeout_add_local_once(OPENING_PAUSE, move || {
            if let Some(ui) = weak.upgrade() {
                ui.opening.set(false);
                // The first time, the entry took the focus before its accessible was there, and Orca was not told:
                // it is given the focus again, the caret kept at the end.
                if ui.first_opening.replace(false) && ui.dialog.focus().is_some_and(|focus| focus.is_ancestor(&ui.entry)) {
                    ui.dialog.set_focus(None::<&gtk::Widget>);
                    ui.entry.grab_focus();
                    ui.entry.set_position(-1);
                }
                // Nothing to choose yet (message mode's "Type two letters"): its note is said.
                if ui.selection.selected() == gtk::INVALID_LIST_POSITION {
                    ui.select_first();
                } else {
                    ui.selection_moved();
                }
            }
        });
    }

    /// What Go To searches as it opens: the places (folded again only when the list or the members changed), the
    /// commands that apply now, and the clock.
    fn gather(&self, window: &Rc<Window>) -> Opened {
        let kept = window.kept_account().expect("an account is kept");
        let account = kept.key();
        self.fold_places(window);
        let (places, users, owners) = {
            let folded = self.places.borrow();
            let folded = folded.as_ref().expect("folded above");
            (folded.candidates.clone(), folded.users.clone(), folded.owners.clone())
        };
        let context = context(window);
        // What waits (the lobby) shows with why under its title; choosing it says why (`run`).
        let commands: Vec<Candidate> = commands::offered(&commands::registry(Platform::Linux), &context).into_iter().map(Candidate::new).collect();
        let held = commands.iter().map(Candidate::id).filter(|id| commands::held(id.trim_start_matches("cmd:"), &context).is_some()).map(str::to_string).collect();
        // Preferences' rows that show now (`preferences::shows`), folded at each opening: a few dozen.
        let settings = sources::settings(settings_rows::rows_on(Platform::Linux), crate::util::on_plasma(), |id| crate::preferences::shows(window, id));
        let settings: Vec<Candidate> = settings.into_iter().map(Candidate::new).collect();
        // Every account's conversations, by their id (`ConversationKey::id`): two accounts in one conversation are two.
        let mut conversations = HashMap::new();
        let mut unread = HashMap::new();
        for (account, _, list) in places_of(window) {
            for conversation in list.all() {
                let id = ConversationKey { account: AccountKey::from_kept(account.key()), token: conversation.token.clone() }.id();
                unread.insert(id.clone(), vox_core::sidebar::row_unread(&list, conversation));
                conversations.insert(id, conversation.clone());
            }
        }
        let open = window.open_id();
        Opened { account, places, users, owners, commands, held, settings, conversations, unread, open, now: SystemTime::now() }
    }
}

impl Palette {
    /// Folds the places again where a list, the members, the accounts or their labels changed since they were last
    /// folded. With more than one account, each account's places carry its label on their second line, before the
    /// user id that tells same names apart.
    fn fold_places(&self, window: &Rc<Window>) {
        let accounts = places_of(window);
        let lists: Vec<Arc<ConversationList>> = accounts.iter().map(|(_, _, list)| list.clone()).collect();
        let named: Vec<(String, String)> = accounts.iter().map(|(account, label, _)| (account.key(), label.clone())).collect();
        let fresh = self.places.borrow().as_ref().is_some_and(|places| {
            places.lists.len() == lists.len() && places.lists.iter().zip(&lists).all(|(held, now)| Arc::ptr_eq(held, now)) && places.members == self.members_version.get() && places.accounts == named
        });
        if fresh {
            return;
        }
        let (mut candidates, mut users, mut owners) = (Vec::new(), HashSet::new(), HashMap::new());
        for (account, label, list) in &accounts {
            let places = sources::places(&account.key(), list.all(), &account.user_id, &self.members.borrow());
            candidates.extend(places.entries.into_iter().map(|mut entry| {
                if !label.is_empty() {
                    entry.detail = Some(match entry.detail.take() {
                        Some(detail) => vox_core::accounts::label_and_time(label, &detail),
                        None => label.clone(),
                    });
                }
                Candidate::new(entry)
            }));
            users.extend(places.users);
            owners.extend(places.owners);
        }
        *self.places.borrow_mut() = Some(FoldedPlaces {
            lists,
            members: self.members_version.get(),
            accounts: named,
            candidates: Rc::new(candidates),
            users: Rc::new(users),
            owners: Rc::new(owners),
        });
    }

    /// The places as Go To searches them, for the desktop's search (`crate::search_provider`): none while signed out.
    pub fn places(&self, window: &Rc<Window>) -> Option<Rc<Vec<Candidate>>> {
        window.session()?;
        self.fold_places(window);
        self.places.borrow().as_ref().map(|places| places.candidates.clone())
    }
}

/// The accounts whose places Go To shows, with their labels and lists: the first account's even before it has
/// connected (its kept account), the others once signed in.
fn places_of(window: &Rc<Window>) -> Vec<(vox_core::account::Account, String, Arc<ConversationList>)> {
    window
        .drivers()
        .into_iter()
        .enumerate()
        .filter_map(|(index, driver)| {
            let account = driver.session().map(|session| session.account).or_else(|| (index == 0).then(|| window.kept_account()).flatten())?;
            let label = driver.account_key().map(|key| window.label_of(&key).text).unwrap_or_default();
            // A federated pair is one place, its shown copy (`store::pairs`).
            let list = driver.account_key().and_then(|key| window.app.shown_list(&key)).unwrap_or_else(|| driver.list());
            Some((account, label, list))
        })
        .collect()
}

/// What Go To searches while it is open.
struct Opened {
    account: String,
    places: Rc<Vec<Candidate>>,
    users: Rc<HashSet<String>>,
    /// The user of each row that is one person's, by entry id.
    owners: Rc<HashMap<String, String>>,
    commands: Vec<Candidate>,
    /// The commands that wait (the lobby), by entry id: dim, with why as their line.
    held: HashSet<String>,
    settings: Vec<Candidate>,
    /// Every account's conversations, by `ConversationKey::id`.
    conversations: HashMap<String, Conversation>,
    /// Each conversation's badge as its row in the list shows it, its breakout rooms' among it, by the same id.
    unread: HashMap<String, vox_core::sidebar::RowUnread>,
    /// The open conversation's id, left out of what shows before anything is typed.
    open: Option<String>,
    now: SystemTime,
}

impl Opened {
    fn conversation(&self, id: &str) -> Option<&Conversation> {
        self.conversations.get(&key_id(id)?)
    }

    /// Account `account`'s conversation `token`.
    fn of(&self, account: &str, token: &str) -> Option<&Conversation> {
        self.conversations.get(&ConversationKey { account: AccountKey::from_kept(account), token: token.to_string() }.id())
    }

    /// The first account's conversation `token`.
    fn first(&self, token: &str) -> Option<&Conversation> {
        self.of(&self.account, token)
    }

    /// Account `account`'s conversations.
    fn all_of<'a>(&'a self, account: &'a str) -> impl Iterator<Item = &'a Conversation> {
        self.conversations.iter().filter(move |(id, _)| ConversationKey::from_id(id).is_some_and(|key| key.account.as_str() == account)).map(|(_, conversation)| conversation)
    }

    /// The badge of the conversation entry `id`, as its row shows it.
    fn unread(&self, id: &str) -> vox_core::sidebar::RowUnread {
        key_id(id).and_then(|key| self.unread.get(&key).copied()).unwrap_or_default()
    }
}

/// The `ConversationKey::id` of a conversation's entry id in Go To (`conversation_id`).
fn key_id(id: &str) -> Option<String> {
    match Target::parse(id)? {
        Target::Conversation { account, token } => Some(ConversationKey { account: AccountKey::from_kept(account), token }.id()),
        _ => None,
    }
}

/// What opens the conversation entry `id` in the window (`Window::open_conversation`).
fn opened_as(id: &str, token: &str) -> String {
    key_id(id).unwrap_or_else(|| token.to_string())
}

/// A row of the list.
#[derive(Clone, Debug)]
enum Row {
    Hit { hit: Hit, why: Option<String> },
    /// "Searching the server…", while a request is out.
    Searching,
    /// "Search messages for “budget”", the last row whenever text is typed.
    SearchMessages(String),
    /// A message found, in message mode.
    Message(Found),
    /// What message mode says instead of results: type more, none found, not connected.
    Note(String),
    /// The name over a row's actions, or over the conversations with someone, with its picture.
    Heading(String, Subject),
    /// One of a row's actions (→ or Tab).
    Action(RowAction, Subject),
    /// One of a message found's actions (→ or Tab).
    MessageAction(FoundAction, Found),
}

/// What a row's actions act on: the row's id and title, its conversation, and its person.
#[derive(Clone, Debug)]
struct Subject {
    id: String,
    title: String,
    token: Option<String>,
    user: Option<String>,
}

/// A list shown in place of the results (a row's actions, the conversations with someone): ←, Shift+Tab or Escape go
/// back to the results as they were, the same row selected.
struct Aside {
    rows: Vec<glib::BoxedAnyObject>,
    selected: u32,
}

/// Message mode narrowed to one conversation or one author (Search Messages Here, Messages from Anna), shown as a
/// chip before the field and removed with Backspace at its start.
#[derive(Clone, Debug, Default)]
enum Filter {
    #[default]
    None,
    In { token: String, name: String },
    From { user: String, name: String },
}

impl Filter {
    fn chip(&self) -> Option<String> {
        match self {
            Filter::None => None,
            // Translators: the chip before Go To's field when its message search is narrowed to one conversation.
            Filter::In { name, .. } => Some(fill(tr("In: {name}"), &[("name", name)])),
            // Translators: the chip before Go To's field when its message search is narrowed to one person's messages.
            Filter::From { name, .. } => Some(fill(tr("From: {name}"), &[("name", name)])),
        }
    }
}

impl Row {
    fn selectable(&self) -> bool {
        !matches!(self, Row::Searching | Row::Note(_) | Row::Heading(..))
    }

    /// Whether it is a result, not a row at the end (the server being asked, a note, "Search messages for").
    fn is_result(&self) -> bool {
        matches!(self, Row::Hit { .. } | Row::Message(_))
    }
}

/// What the list finds: places, people, commands and settings, or messages.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Main,
    Messages,
}

/// The messages held in memory, by conversation token.
type Loaded = Vec<(String, Vec<vox_core::talk_api::chat::Message>)>;

/// The server's pages of messages for the text typed.
#[derive(Default)]
struct Paging {
    /// Each account's server's place in its results, once its first page was asked for (SPEC.md, "More than one
    /// account": message mode searches every account).
    pages: Vec<AccountPage>,
    /// A page is being asked for.
    asking: bool,
    /// The messages shown, local and the server's: each once.
    shown: HashSet<(String, i64)>,
}

/// One account's place in message mode's results from its server.
#[derive(Clone, Debug)]
struct AccountPage {
    account: AccountKey,
    cursor: Option<String>,
    has_more: bool,
}

impl Paging {
    /// Whether a server has more to give: none asked yet, or one with a next page.
    fn has_more(&self) -> bool {
        self.pages.is_empty() || self.pages.iter().any(|page| page.has_more)
    }
}

/// A row in the list's model, with the widget it is drawn in while it is bound (the entry's active descendant).
struct Item {
    row: Row,
    widget: RefCell<glib::WeakRef<gtk::Widget>>,
}

fn object(row: Row) -> glib::BoxedAnyObject {
    glib::BoxedAnyObject::new(Item { row, widget: RefCell::new(glib::WeakRef::new()) })
}

struct Ui {
    palette: Weak<Palette>,
    window: Weak<Window>,
    dialog: adw::Dialog,
    entry: gtk::SearchEntry,
    list: gtk::ListView,
    model: gio::ListStore,
    selection: gtk::SingleSelection,
    opened: RefCell<Option<Opened>>,
    /// The rows shown, as ranked for the text, late ones added.
    results: RefCell<Results>,
    /// The text the rows are for: the same text again does not rank again.
    last_text: RefCell<Option<String>>,
    /// The text's number: an answer for an older one is dropped.
    generation: Cell<u64>,
    server_wait: RefCell<Option<glib::SourceId>>,
    /// Just opened: the selected row is said a moment later (`Palette::open`).
    opening: Cell<bool>,
    /// Not opened yet since it was built.
    first_opening: Cell<bool>,
    mode: Cell<Mode>,
    /// "Messages", before the entry in message mode.
    chip: gtk::Label,
    /// The messages the open timeline held when message mode began.
    loaded: RefCell<Option<Loaded>>,
    paging: RefCell<Paging>,
    /// The results to go back to, while a row's actions show.
    aside: RefCell<Option<Aside>>,
    filter: RefCell<Filter>,
    /// The filter's chip, after "Messages".
    filter_chip: gtk::Label,
    /// The selected row is not said (the actions are said with their heading).
    quiet: Cell<bool>,
    /// The person whose conversations show, while their groups' members are asked for.
    aside_for: RefCell<Option<String>>,
    /// Closing: its animation runs, and it does not count as showing ([`Palette::showing`]).
    closing: Cell<bool>,
    /// What to show once it has closed: asked for while it was closing.
    reopen: RefCell<Option<(String, Mode)>>,
    /// Shown over the call's window (Ctrl+K pressed there): a place picked opens in the main window, brought forward.
    over_call: Cell<bool>,
}

/// The row widget's parts, kept on it for binding.
struct RowParts {
    avatar: adw::Avatar,
    /// The presence dot on the avatar: a one-to-one's other person's, or a person's as last told.
    dot: gtk::Box,
    icon: gtk::Image,
    title: gtk::Label,
    detail: gtk::Label,
    badge: gtk::Label,
    archived: gtk::Image,
    kind: gtk::Label,
    shortcut: gtk::Label,
    /// A message's excerpt, its words in bold, two lines at most.
    excerpt: gtk::Label,
}

impl Ui {
    fn build(palette: &Rc<Palette>, window: &Rc<Window>) -> Rc<Self> {
        // Translators: the title of Go To, the window that finds conversations, people and commands (Ctrl+K).
        let dialog = adw::Dialog::builder().title(tr("Go To")).content_width(560).content_height(480).build();
        // Translators: the placeholder of Go To's search field; ">" shows the commands alone.
        let placeholder = tr("Go to a conversation, person, command or setting");
        let entry = gtk::SearchEntry::builder().placeholder_text(placeholder).search_delay(0).hexpand(true).build();
        entry.update_property(&[gtk::accessible::Property::Label(placeholder)]);
        // Translators: the chip before Go To's search field in message mode (Ctrl+Shift+K): it searches messages.
        let chip = gtk::Label::builder().label(tr("Messages")).css_classes(["go-to-chip"]).valign(gtk::Align::Center).visible(false).build();
        let filter_chip = gtk::Label::builder().css_classes(["go-to-chip"]).valign(gtk::Align::Center).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(18).visible(false).build();
        let field = gtk::Box::builder().spacing(6).hexpand(true).build();
        field.append(&chip);
        field.append(&filter_chip);
        field.append(&entry);
        let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).title_widget(&field).css_classes(["flat"]).build();
        let model = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::builder().model(&model).autoselect(false).can_unselect(true).build();
        let factory = gtk::SignalListItemFactory::new();
        let list = gtk::ListView::builder().model(&selection).factory(&factory).css_classes(["navigation-sidebar", "go-to"]).build();
        // Translators: what a screen reader says for Go To's list of results.
        list.update_property(&[gtk::accessible::Property::Label(tr("Results"))]);
        let scroller = gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&scroller));
        dialog.set_child(Some(&view));
        let ui = Rc::new(Ui {
            palette: Rc::downgrade(palette),
            window: Rc::downgrade(window),
            dialog,
            entry,
            list,
            model,
            selection,
            opened: RefCell::new(None),
            results: RefCell::new(Results::default()),
            last_text: RefCell::new(None),
            generation: Cell::new(0),
            server_wait: RefCell::new(None),
            opening: Cell::new(false),
            first_opening: Cell::new(true),
            mode: Cell::new(Mode::Main),
            chip,
            loaded: RefCell::new(None),
            paging: RefCell::new(Paging::default()),
            aside: RefCell::new(None),
            filter: RefCell::new(Filter::None),
            filter_chip,
            quiet: Cell::new(false),
            aside_for: RefCell::new(None),
            closing: Cell::new(false),
            reopen: RefCell::new(None),
            over_call: Cell::new(false),
        });
        // Escape and every other way of closing it come to `close`, which marks it closing.
        ui.dialog.set_can_close(false);
        ui.connect(&factory);
        ui
    }

    fn connect(self: &Rc<Self>, factory: &gtk::SignalListItemFactory) {
        // A click does the row's thing. Not the list's single-click mode: it selects the row under a pointer that
        // rests over the window whenever the rows change, taking the selection from the keys.
        factory.connect_setup(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, item| {
                let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
                let widget = row_widget();
                let click = gtk::GestureClick::new();
                click.connect_released(glib::clone!(
                    #[weak]
                    this,
                    #[weak]
                    item,
                    move |_, _, _, _| this.activate(item.position())
                ));
                widget.add_controller(click);
                item.set_child(Some(&widget));
            }
        ));
        factory.connect_bind(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, item| {
                let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
                this.bind(item);
            }
        ));
        factory.connect_unbind(|_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            if let Some(object) = item.item().and_downcast::<glib::BoxedAnyObject>() {
                object.borrow::<Item>().widget.replace(glib::WeakRef::new());
            }
        });
        self.entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.refresh()
        ));
        self.entry.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.activate(this.selection.selected())
        ));
        self.entry.connect_stop_search(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.close();
            }
        ));
        self.list.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, position| this.activate(position)
        ));
        self.selection.connect_selected_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.selection_moved();
                this.more_when_near_the_end();
            }
        ));
        // The arrows move the selection while the focus stays in the entry.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| this.key(key, modifiers)
        ));
        self.entry.add_controller(keys);
        self.dialog.connect_close_attempt(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.close()
        ));
        self.dialog.connect_closed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.closing.set(false);
                if let Some((text, mode)) = this.reopen.borrow_mut().take() {
                    if let (Some(palette), Some(window)) = (this.palette.upgrade(), this.window.upgrade()) {
                        glib::idle_add_local_once(move || palette.show(&window, &text, mode));
                    }
                }
                if let Some(wait) = this.server_wait.borrow_mut().take() {
                    wait.remove();
                }
                this.generation.set(this.generation.get() + 1);
                // What it covered shows again: the open conversation reads what is on screen now.
                if let Some(view) = this.window.upgrade().and_then(|window| window.open_view()) {
                    view.look_again();
                }
            }
        ));
    }

    /// Brings the main window forward when Go To showed over the call's window: what was picked opens there.
    fn to_main(&self, window: &Window) {
        if self.over_call.get() {
            window.window.present();
        }
    }

    /// Closes Go To: the only way it closes, so it counts as closing from the first frame of its animation.
    fn close(&self) {
        if self.dialog.parent().is_none() || self.closing.replace(true) {
            return;
        }
        self.dialog.force_close();
    }

    fn key(self: &Rc<Self>, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let control = modifiers.contains(gdk::ModifierType::CONTROL_MASK);
        if control && matches!(key, gdk::Key::Delete | gdk::Key::KP_Delete) {
            return self.forget_selected();
        }
        if modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
            return self.own_key(key, modifiers);
        }
        let shift = modifiers.contains(gdk::ModifierType::SHIFT_MASK);
        let aside = self.aside.borrow().is_some();
        match key {
            // Back from a row's actions, the results as they were.
            gdk::Key::Escape | gdk::Key::Left | gdk::Key::KP_Left | gdk::Key::ISO_Left_Tab if aside => {
                self.leave_aside();
                return glib::Propagation::Stop;
            }
            gdk::Key::Tab | gdk::Key::ISO_Left_Tab if shift => return glib::Propagation::Stop,
            // Tab, or → with the caret at the end and nothing selected: the selected row's actions.
            gdk::Key::Tab | gdk::Key::KP_Tab => {
                if !aside {
                    self.show_actions();
                }
                return glib::Propagation::Stop;
            }
            gdk::Key::Right | gdk::Key::KP_Right if !aside && self.caret_at_end() => {
                if self.show_actions() {
                    return glib::Propagation::Stop;
                }
            }
            // Backspace at the field's start takes the filter's chip away.
            gdk::Key::BackSpace if self.mode.get() == Mode::Messages && !matches!(*self.filter.borrow(), Filter::None) && self.entry.position() == 0 && self.entry.selection_bounds().is_none() => {
                *self.filter.borrow_mut() = Filter::None;
                self.set_mode(Mode::Messages);
                self.refresh();
                return glib::Propagation::Stop;
            }
            _ => {}
        }
        // Backspace in the empty entry leaves message mode for the main list.
        if key == gdk::Key::BackSpace && self.mode.get() == Mode::Messages && self.entry.text().is_empty() {
            self.set_mode(Mode::Main);
            self.refresh();
            return glib::Propagation::Stop;
        }
        let by = match key {
            gdk::Key::Down | gdk::Key::KP_Down => 1,
            gdk::Key::Up | gdk::Key::KP_Up => -1,
            gdk::Key::Page_Down | gdk::Key::KP_Page_Down => PAGE,
            gdk::Key::Page_Up | gdk::Key::KP_Page_Up => -PAGE,
            _ => return glib::Propagation::Proceed,
        };
        self.move_selection(by);
        glib::Propagation::Stop
    }

    fn caret_at_end(&self) -> bool {
        self.entry.selection_bounds().is_none() && self.entry.position() == self.entry.text().chars().count() as i32
    }

    /// Ctrl+Delete on a row of the empty list: it goes from there, and what was learned about it goes too. A plain
    /// Backspace never forgets.
    fn forget_selected(self: &Rc<Self>) -> glib::Propagation {
        if self.mode.get() != Mode::Main || !self.entry.text().is_empty() || self.aside.borrow().is_some() {
            return glib::Propagation::Proceed;
        }
        let position = self.selection.selected();
        let Some(Row::Hit { hit, .. }) = self.row(position) else { return glib::Propagation::Proceed };
        let Some(palette) = self.palette.upgrade() else { return glib::Propagation::Stop };
        palette.forget(&hit.entry.id);
        self.model.remove(position);
        // Translators: said in Go To after Ctrl+Delete took a row out of the list shown before typing.
        let said = fill(tr("“{name}” removed from the list"), &[("name", &hit.entry.title)]);
        self.entry.announce(&said, gtk::AccessibleAnnouncementPriority::Medium);
        let count = self.model.n_items();
        if count > 0 {
            self.quiet.set(true);
            self.select(position.min(count - 1));
            self.quiet.set(false);
        }
        glib::Propagation::Stop
    }

    /// The selected row's actions in place of the results, its name over them; `false` where it has none.
    fn show_actions(self: &Rc<Self>) -> bool {
        let selected = self.selection.selected();
        if let Some(Row::Message(found)) = self.row(selected) {
            return self.show_message_actions(found);
        }
        let Some(Row::Hit { hit, .. }) = self.row(selected) else { return false };
        let (subject, actions) = {
            let opened = self.opened.borrow();
            let Some(opened) = opened.as_ref() else { return false };
            let conversation = opened.conversation(&hit.entry.id);
            let person = match Target::parse(&hit.entry.id) {
                Some(Target::Person { user, .. }) => Some(user),
                _ => conversation.filter(|conversation| conversation.kind == ConversationType::OneToOne).map(|conversation| conversation.name.clone()),
            };
            let subject = Subject { id: hit.entry.id.clone(), title: hit.entry.title.clone(), token: conversation.map(|conversation| conversation.token.clone()), user: person.clone() };
            (subject, sources::row_actions(conversation, person.is_some()))
        };
        if actions.is_empty() {
            return false;
        }
        let count = actions.len();
        // Translators: what a screen reader hears when Go To shows a row's actions (→ or Tab). {name} is the row's.
        let said = fill(tr_n("Actions for {name}, {count} action", "Actions for {name}, {count} actions", count as u64), &[("name", &subject.title), ("count", &count)]);
        let mut rows = vec![Row::Heading(subject.title.clone(), subject.clone())];
        rows.extend(actions.into_iter().map(|action| Row::Action(action, subject.clone())));
        self.show_aside(rows, &said);
        true
    }

    /// A message found's actions in place of the results (`messages::actions`): Show in Conversation, and Reply
    /// Privately where the message menu offers it. Its author and excerpt over them.
    fn show_message_actions(self: &Rc<Self>, found: Found) -> bool {
        let Some(window) = self.window.upgrade() else { return false };
        // Its own account's: the token names it (`ConversationKey::id` for another account's).
        let Some(driver) = window.key_of(&found.token).and_then(|key| window.entry(&key.account)).map(|entry| entry.driver) else { return false };
        let Some(session) = driver.session() else { return false };
        let actions = {
            let here = driver.conversation(ConversationKey::token_of(&found.token)).map(|conversation| vox_core::allowed::Here::of(&conversation, &session.capabilities(&conversation)));
            messages::actions(&found, here.as_ref(), &session.account.user_id)
        };
        let title = vox_core::drafts::reply_label(&found.author, &found.excerpt);
        // The heading's avatar is the author's, by their name, not the conversation's.
        let subject = Subject { id: String::new(), title: found.author.clone(), token: None, user: None };
        let count = actions.len();
        let said = fill(tr_n("Actions for {name}, {count} action", "Actions for {name}, {count} actions", count as u64), &[("name", &title), ("count", &count)]);
        let mut rows = vec![Row::Heading(title, subject)];
        rows.extend(actions.into_iter().map(|action| Row::MessageAction(action, found.clone())));
        self.show_aside(rows, &said);
        true
    }

    /// Shows `rows` in place of the results (kept to go back to), the first that can be chosen selected, and says
    /// `said` with it.
    fn show_aside(&self, rows: Vec<Row>, said: &str) {
        if self.aside.borrow().is_none() {
            let kept: Vec<glib::BoxedAnyObject> = (0..self.model.n_items()).filter_map(|position| self.model.item(position).and_downcast::<glib::BoxedAnyObject>()).collect();
            *self.aside.borrow_mut() = Some(Aside { rows: kept, selected: self.selection.selected() });
        }
        let objects: Vec<glib::BoxedAnyObject> = rows.into_iter().map(object).collect();
        self.quiet.set(true);
        self.set_rows(&objects);
        self.select_first();
        self.quiet.set(false);
        let first = self.row(self.selection.selected()).map(|row| self.spoken(&row));
        let said = [Some(said.to_string()), first].into_iter().flatten().collect::<Vec<_>>().join(", ");
        self.entry.announce(&said, gtk::AccessibleAnnouncementPriority::Medium);
    }

    /// Back from a row's actions to the results, the same row selected.
    fn leave_aside(&self) {
        self.aside_for.borrow_mut().take();
        let Some(aside) = self.aside.borrow_mut().take() else { return };
        self.set_rows(&aside.rows);
        if aside.selected != gtk::INVALID_LIST_POSITION && aside.selected < self.model.n_items() {
            self.select(aside.selected);
        } else {
            self.select_first();
        }
    }

    /// The conversations someone is in with the account they were found on (the row's), by frecency, in place of the
    /// results (Conversations with Anna): those whose members the app has seen at once, then the most recently active
    /// groups it has not seen are asked for their members (`MEMBERS_ASKED`), and those holding the person are added
    /// below.
    fn show_conversations_with(self: &Rc<Self>, subject: &Subject) {
        let Some(user) = subject.user.clone() else { return };
        let Some(palette) = self.palette.upgrade() else { return };
        let (rows, unseen, account) = {
            let opened = self.opened.borrow();
            let Some(opened) = opened.as_ref() else { return };
            let account = match Target::parse(&subject.id) {
                Some(Target::Person { account, .. } | Target::Conversation { account, .. }) => account,
                _ => opened.account.clone(),
            };
            let members = palette.members.borrow();
            let learned = palette.learned();
            let mut found: Vec<(f64, i64, Hit)> = sources::conversations_with(&account, &user, opened.all_of(&account), &members)
                .into_iter()
                .map(|conversation| (learned.frecency(&conversation_id(&account, &conversation.token), opened.now), conversation.last_activity, conversation_hit(&account, conversation)))
                .collect();
            found.sort_by(|left, right| right.0.total_cmp(&left.0).then(right.1.cmp(&left.1)));
            let unseen: Vec<String> = sources::members_unseen(&account, opened.all_of(&account), &members, MEMBERS_ASKED).into_iter().map(|conversation| conversation.token.clone()).collect();
            let mut rows = vec![Row::Heading(conversations_with_title(&subject.title), subject.clone())];
            rows.extend(found.into_iter().map(|(_, _, hit)| Row::Hit { hit, why: None }));
            if unseen.is_empty() && rows.len() == 1 {
                rows.push(Row::Note(none_with(&subject.title)));
            }
            if !unseen.is_empty() {
                rows.push(Row::Searching);
            }
            (rows, unseen, account)
        };
        let count = rows.iter().filter(|row| row.selectable()).count();
        // Translators: what a screen reader hears when Go To lists the conversations with someone.
        let said = fill(tr_n("{count} conversation", "{count} conversations", count as u64), &[("count", &count)]);
        self.show_aside(rows, &format!("{}, {said}", conversations_with_title(&subject.title)));
        if !unseen.is_empty() {
            *self.aside_for.borrow_mut() = Some(user.clone());
            self.ask_members(&account, user, subject.title.clone(), unseen);
        }
    }


    /// Asks for the members of the groups not seen yet, each group on its own; each answer holding `user` is added as
    /// it comes, below the rows already there, while the list of the conversations with them shows.
    ///
    /// Added at the end, never above a row shown: a row moving under the selection or the pointer would be worse than
    /// an order that is the answers'. The groups are asked most recently active first, so the answers come mostly in
    /// that order. "Searching the server…" stays until the last answer, and how many were added is said once then,
    /// not at each answer.
    fn ask_members(self: &Rc<Self>, account: &str, user: String, name: String, tokens: Vec<String>) {
        let Some(window) = self.window.upgrade() else { return };
        let Some(session) = window.entry(&AccountKey::from_kept(account)).and_then(|entry| entry.driver.session()) else { return };
        let own = Rc::new(session.account.user_id.clone());
        let account = Rc::new(session.account.key());
        let waiting = Rc::new(Cell::new(tokens.len()));
        let added = Rc::new(Cell::new(0usize));
        let (user, name) = (Rc::new(user), Rc::new(name));
        for token in tokens {
            let client = session.client.clone();
            let asked = token.clone();
            let (own, account, waiting, added, user, name) = (own.clone(), account.clone(), waiting.clone(), added.clone(), user.clone(), name.clone());
            tasks::run(
                async move { client.participants(&asked, false).await },
                glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |answer| {
                        waiting.set(waiting.get() - 1);
                        let Some(palette) = this.palette.upgrade() else { return };
                        let Ok(participants) = answer else {
                            this.members_answered(&user, &name, waiting.get(), added.get());
                            return;
                        };
                        palette.remember_members(&account, &token, &participants, &own);
                        let showing = this.aside.borrow().is_some() && this.aside_for.borrow().as_deref() == Some(user.as_str());
                        let holds = participants.iter().any(|participant| participant.actor_type == "users" && participant.actor_id == *user);
                        let hit = {
                            let opened = this.opened.borrow();
                            opened.as_ref().and_then(|opened| opened.of(&account, &token)).map(|conversation| conversation_hit(&account, conversation))
                        };
                        if let (true, true, Some(hit)) = (showing, holds, hit) {
                            this.insert_before_tail(vec![Row::Hit { hit, why: None }]);
                            added.set(added.get() + 1);
                            if this.selection.selected() == gtk::INVALID_LIST_POSITION {
                                this.select_first();
                            }
                        }
                        this.members_answered(&user, &name, waiting.get(), added.get());
                    }
                ),
            );
        }
    }

    /// One group's members came (or did not): once the last has, "Searching the server…" goes and what was added is
    /// said, or that none was found, while the list of the conversations with `user` still shows.
    fn members_answered(&self, user: &str, name: &str, waiting: usize, added: usize) {
        if waiting > 0 || self.aside.borrow().is_none() || self.aside_for.borrow().as_deref() != Some(user) {
            return;
        }
        self.remove_searching();
        if added == 0 {
            if !self.has_results() {
                self.model.append(&object(Row::Note(none_with(name))));
                self.select_first();
            }
            return;
        }
        // Translators: what a screen reader hears when people found on the server are added to Go To's list.
        let said = fill(tr_n("{count} more result", "{count} more results", added as u64), &[("count", &added)]);
        self.entry.announce(&said, gtk::AccessibleAnnouncementPriority::Low);
    }

    /// Go To's own keys while it shows, which the window's shortcuts do not reach from the dialog: Ctrl+K closes the
    /// main list and goes back to it from message mode; Ctrl+Shift+K (or Ctrl+Shift+F) goes to message mode with the
    /// text typed, and closes message mode.
    fn own_key(self: &Rc<Self>, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        let Some(app) = self.window.upgrade().and_then(|window| window.window.application()) else { return glib::Propagation::Proceed };
        let pressed = (key.to_lower(), modifiers & gtk::accelerator_get_default_mod_mask());
        let is = |action: &str| {
            app.accels_for_action(action).iter().filter_map(gtk::accelerator_parse).any(|(accel_key, accel_modifiers)| (accel_key.to_lower(), accel_modifiers) == pressed)
        };
        let text = self.entry.text().trim().to_string();
        match self.mode.get() {
            Mode::Main if is("app.go-to") => {
                self.close();
            }
            Mode::Main if is("app.search-messages") || is("app.search-all") => self.to_messages(text),
            Mode::Messages if is("app.search-messages") || is("app.search-all") => {
                self.close();
            }
            Mode::Messages if is("app.go-to") => {
                self.set_mode(Mode::Main);
                self.refresh();
            }
            _ => return glib::Propagation::Proceed,
        };
        glib::Propagation::Stop
    }

    /// Moves the selection by `by` rows, past rows that cannot be chosen, and keeps it in sight.
    fn move_selection(&self, by: i64) {
        let count = i64::from(self.model.n_items());
        if count == 0 {
            return;
        }
        let current = self.selection.selected();
        let current = if current == gtk::INVALID_LIST_POSITION { -1 } else { i64::from(current) };
        let step = by.signum();
        let mut target = (current + by).clamp(0, count - 1);
        while !self.row(target as u32).is_some_and(|row| row.selectable()) {
            target += step;
            if target < 0 || target >= count {
                return;
            }
        }
        self.select(target as u32);
    }

    /// Selects the first row that can be chosen, and says it once; with none, nothing is selected and the list's note
    /// is said.
    fn select_first(&self) {
        let before = self.selection.selected();
        match (0..self.model.n_items()).find(|position| self.row(*position).is_some_and(|row| row.selectable())) {
            Some(position) => self.select(position),
            None => {
                self.selection.set_selected(gtk::INVALID_LIST_POSITION);
                let note = (0..self.model.n_items()).find_map(|position| match self.row(position) {
                    Some(Row::Note(note)) => Some(note),
                    _ => None,
                });
                if let (Some(note), false) = (note, self.opening.get()) {
                    self.entry.announce(&note, gtk::AccessibleAnnouncementPriority::Medium);
                }
            }
        }
        // A selection that moved was said as it moved (`connect_selected_notify`); the same place again holds a new
        // row (typing), which is said here. Both would say the first result twice as message mode opened on a text.
        if self.selection.selected() == before {
            self.selection_moved();
        }
    }

    fn select(&self, position: u32) {
        self.selection.set_selected(position);
        self.list.scroll_to(position, gtk::ListScrollFlags::NONE, None);
    }

    fn row(&self, position: u32) -> Option<Row> {
        self.model.item(position).and_downcast::<glib::BoxedAnyObject>().map(|object| object.borrow::<Item>().row.clone())
    }

    /// Ranks again for the entry's text, unless it is the text shown.
    fn refresh(self: &Rc<Self>) {
        let text = self.entry.text().to_string();
        if self.last_text.borrow().as_deref() == Some(text.as_str()) {
            return;
        }
        *self.last_text.borrow_mut() = Some(text.clone());
        // Typing goes back from a row's actions to the results for the new text.
        self.aside.borrow_mut().take();
        self.generation.set(self.generation.get() + 1);
        if let Some(wait) = self.server_wait.borrow_mut().take() {
            wait.remove();
        }
        if self.mode.get() == Mode::Messages {
            self.refresh_messages(&text);
            return;
        }
        let Some(palette) = self.palette.upgrade() else { return };
        let query = Query::parse(&text);
        let rows = {
            let opened = self.opened.borrow();
            let Some(opened) = opened.as_ref() else { return };
            let learned = palette.learned();
            let ranker = Ranker::new(&learned, opened.now);
            let hits = if query.is_empty() {
                ranker.initial(&initial_order(opened), INITIAL_ROWS)
            } else if query.commands_only {
                ranker.rank(&query, &opened.commands)
            } else {
                let mut candidates: Vec<Candidate> = Vec::with_capacity(opened.places.len() + opened.commands.len() + opened.settings.len());
                candidates.extend(opened.places.iter().cloned());
                candidates.extend(opened.commands.iter().cloned());
                candidates.extend(opened.settings.iter().cloned());
                ranker.rank(&query, &candidates)
            };
            let mut rows: Vec<Row> = hits.iter().map(|hit| Row::Hit { why: sources::why_line(hit), hit: hit.clone() }).collect();
            *self.results.borrow_mut() = Results::new(hits, self.generation.get());
            if !query.is_empty() && !query.commands_only {
                // A quiet line over "Search messages for" where nothing matches the name, so the list does not
                // look as if the search had not run; people found on the server later take its place.
                if rows.is_empty() {
                    rows.push(Row::Note(no_match().to_string()));
                }
                rows.push(Row::SearchMessages(text.trim().to_string()));
            }
            rows
        };
        let objects: Vec<glib::BoxedAnyObject> = rows.into_iter().map(object).collect();
        self.set_rows(&objects);
        self.select_first();
        if !query.commands_only && query.pattern.key().chars().filter(|character| !character.is_whitespace()).count() >= 2 {
            self.wait_for_server(text);
        }
    }

    /// Asks the server for people once typing rests.
    fn wait_for_server(self: &Rc<Self>, text: String) {
        let generation = self.generation.get();
        let weak = Rc::downgrade(self);
        let wait = glib::timeout_add_local_once(SERVER_PAUSE, move || {
            let Some(this) = weak.upgrade() else { return };
            this.server_wait.borrow_mut().take();
            if this.generation.get() == generation {
                this.ask_server(text, generation);
            }
        });
        *self.server_wait.borrow_mut() = Some(wait);
    }

    /// Asks every connected account's server for people (SPEC.md, "More than one account"), together; each account's
    /// are its own, its label before their line where there are two or more.
    fn ask_server(self: &Rc<Self>, text: String, generation: u64) {
        let Some(window) = self.window.upgrade() else { return };
        let several = window.entries().len() > 1;
        let asked: Vec<(String, String, vox_core::talk_api::Client)> = window
            .drivers()
            .iter()
            .filter_map(|driver| {
                let session = driver.session()?;
                let label = if several { window.label_of(&AccountKey::of(&session.account)).text } else { String::new() };
                Some((session.account.key(), label, session.client))
            })
            .collect();
        if asked.is_empty() {
            return;
        }
        self.insert_before_tail(vec![Row::Searching]);
        let term = text.trim().to_string();
        let searches = async move {
            // Each server asked at once, the answers in the accounts' order.
            let asking: Vec<_> = asked
                .into_iter()
                .map(|(account, label, client)| {
                    let term = term.clone();
                    tokio::spawn(async move { (account, label, client.people_search(&term, "", &[ParticipantSource::Users], SERVER_PEOPLE).await.unwrap_or_default()) })
                })
                .collect();
            let mut answers = Vec::new();
            for asked in asking {
                if let Ok(answer) = asked.await {
                    answers.push(answer);
                }
            }
            answers
        };
        tasks::run(searches, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |answers| {
                if this.generation.get() != generation {
                    return;
                }
                this.remove_searching();
                let mut late: Vec<Hit> = Vec::new();
                for (account, label, result) in answers {
                    let found: Vec<vox_core::people::Person> = result.into_iter().filter_map(vox_core::people::Person::from_suggestion).collect();
                    if let Some(palette) = this.palette.upgrade() {
                        palette.members.borrow_mut().found(&account, &found);
                    }
                    let opened = this.opened.borrow();
                    let Some(opened) = opened.as_ref() else { return };
                    let pattern = Query::parse(&text).pattern;
                    late.extend(sources::server_people(&account, &found, &opened.users).into_iter().map(|mut entry| {
                        if !label.is_empty() {
                            entry.detail = Some(match entry.detail.take() {
                                Some(detail) => vox_core::accounts::label_and_time(&label, &detail),
                                None => label.clone(),
                            });
                        }
                        let candidate = Candidate::new(entry);
                        let matched = pattern.matches(&candidate);
                        Hit { entry: candidate.entry.clone(), matched, learned: false }
                    }));
                }
                let added = this.results.borrow_mut().append(late);
                if added.is_empty() {
                    return;
                }
                let count = added.len();
                this.tell_apart(&added);
                this.insert_before_tail(added.into_iter().map(|hit| Row::Hit { why: None, hit }).collect());
                this.remove_note(no_match());
                // Translators: what a screen reader hears when people found on the server are added to Go To's list.
                let said = fill(tr_n("{count} more result", "{count} more results", count as u64), &[("count", &count)]);
                this.entry.announce(&said, gtk::AccessibleAnnouncementPriority::Low);
            }
        ));
    }

    /// The rows shown that the server's people share a name with show their user id from now on, as the server's
    /// do, so the two are told apart at once (`sources::told_apart`).
    fn tell_apart(&self, late: &[Hit]) {
        let rows: Vec<(u32, Hit, Option<String>)> = (0..self.model.n_items())
            .filter_map(|position| match self.row(position) {
                Some(Row::Hit { hit, why }) => Some((position, hit, why)),
                _ => None,
            })
            .collect();
        let told = {
            let opened = self.opened.borrow();
            let Some(opened) = opened.as_ref() else { return };
            let shown: Vec<&vox_core::palette::quickpick::Entry> = rows.iter().map(|(_, hit, _)| hit.entry.as_ref()).collect();
            let late: Vec<vox_core::palette::quickpick::Entry> = late.iter().map(|hit| hit.entry.as_ref().clone()).collect();
            sources::told_apart(&shown, &late, &opened.owners)
        };
        for (id, user) in told {
            let Some((position, hit, why)) = rows.iter().find(|(_, hit, _)| hit.entry.id == id) else { continue };
            let mut entry = hit.entry.as_ref().clone();
            entry.detail = Some(user);
            let hit = Hit { entry: Arc::new(entry), ..hit.clone() };
            self.replace_row(*position, Row::Hit { hit, why: why.clone() });
        }
    }

    /// The list changed while Go To shows: the conversations whose unread count or archive changed are taken as they
    /// are now, and their rows drawn again in place.
    fn counts_changed(&self, account: &AccountKey, list: &ConversationList) {
        let changed: HashSet<String> = {
            let mut opened = self.opened.borrow_mut();
            let Some(opened) = opened.as_mut() else { return };
            let mut changed = HashSet::new();
            for (id, held) in opened.conversations.iter_mut() {
                let Some(key) = ConversationKey::from_id(id).filter(|key| key.account == *account) else { continue };
                let Some(now) = list.get(&key.token) else { continue };
                let unread = vox_core::sidebar::row_unread(list, now);
                if now.is_archived != held.is_archived || opened.unread.get(id) != Some(&unread) {
                    *held = now.clone();
                    opened.unread.insert(id.clone(), unread);
                    changed.insert(id.clone());
                }
            }
            changed
        };
        if changed.is_empty() {
            return;
        }
        for position in 0..self.model.n_items() {
            let Some(row @ Row::Hit { .. }) = self.row(position) else { continue };
            let Row::Hit { hit, .. } = &row else { continue };
            if let Some(id) = key_id(&hit.entry.id) {
                if changed.contains(&id) {
                    self.replace_row(position, row);
                }
            }
        }
    }

    /// Puts `objects` in place of every row. The entry's active descendant is let go first: the list view binds the
    /// widget it named to one of the new rows, whose new name a screen reader would say on top of what Go To says
    /// ("Type two letters to search" twice as message mode opened).
    fn set_rows(&self, objects: &[glib::BoxedAnyObject]) {
        self.entry.reset_relation(gtk::AccessibleRelation::ActiveDescendant);
        self.model.splice(0, self.model.n_items(), objects);
    }

    /// Puts `row` in place of the row at `position`, drawn again, and selected again where it was, quietly: the list
    /// view keeps a row's widget as it was bound while its item stays the same, so the item is a new one.
    fn replace_row(&self, position: u32, row: Row) {
        let selected = self.selection.selected() == position;
        self.model.splice(position, 1, &[object(row)]);
        if selected {
            self.quiet.set(true);
            self.selection.set_selected(position);
            self.quiet.set(false);
        }
    }

    /// Shows the mode: the chip, the placeholder and what a screen reader calls the entry.
    fn set_mode(&self, mode: Mode) {
        self.mode.set(mode);
        self.last_text.borrow_mut().take();
        self.chip.set_visible(mode == Mode::Messages);
        if mode == Mode::Main {
            *self.filter.borrow_mut() = Filter::None;
        }
        let filter = self.filter.borrow().chip();
        self.filter_chip.set_visible(mode == Mode::Messages && filter.is_some());
        self.filter_chip.set_label(filter.as_deref().unwrap_or(""));
        let placeholder = match mode {
            // Translators: the placeholder of Go To's search field; ">" shows the commands alone.
            Mode::Main => tr("Go to a conversation, person, command or setting"),
            // Translators: the placeholder of Go To's search field in message mode (Ctrl+Shift+K).
            Mode::Messages => tr("Search messages"),
        };
        self.entry.set_placeholder_text(Some(placeholder));
        self.entry.update_property(&[gtk::accessible::Property::Label(placeholder)]);
    }

    /// From the main list to message mode, with `term` typed ("Search messages for", Ctrl+Shift+K).
    fn to_messages(self: &Rc<Self>, term: String) {
        self.aside.borrow_mut().take();
        self.set_mode(Mode::Messages);
        let said = match self.filter.borrow().chip() {
            Some(chip) => format!("{}, {chip}", tr("Search messages")),
            None => tr("Search messages").to_string(),
        };
        self.entry.announce(&said, gtk::AccessibleAnnouncementPriority::Medium);
        // The same text would not change the entry, and so not search: it searches here.
        if self.entry.text() == term {
            self.refresh();
        } else {
            self.entry.set_text(&term);
        }
        self.entry.set_position(-1);
    }

    /// Message mode's rows for the text: the loaded messages that hold it at once, and the server asked once typing
    /// rests; or what to do first, or that only the loaded ones are searched while not connected.
    fn refresh_messages(self: &Rc<Self>, text: &str) {
        *self.paging.borrow_mut() = Paging::default();
        let Some(window) = self.window.upgrade() else { return };
        let mut rows: Vec<Row> = Vec::new();
        let enough = messages::enough(text);
        if enough {
            if self.loaded.borrow().is_none() {
                *self.loaded.borrow_mut() = Some(loaded_messages(&window));
            }
            let loaded = self.loaded.borrow();
            let mut paging = self.paging.borrow_mut();
            let filter = self.filter.borrow();
            let (only_in, author) = match &*filter {
                Filter::None => (None, None),
                Filter::In { token, .. } => (Some(token.as_str()), None),
                Filter::From { user, .. } => (None, Some(user.as_str())),
            };
            for (token, held) in loaded.iter().flatten().filter(|(token, _)| only_in.is_none_or(|only| only == token)) {
                for found in messages::local(text, token, held.iter(), author) {
                    paging.shown.insert(found.key());
                    rows.push(Row::Message(found));
                }
            }
            // Then the cached messages of every conversation of every account, from each account's offline index
            // (docs/store.md, 6.5): never a sensitive conversation's, nor one no longer in the list. Another account's
            // are named by `ConversationKey::id`, as its rows are.
            let first = window.account_key();
            let filtered = only_in.and_then(|only| window.key_of(only));
            for driver in window.drivers() {
                let Some(key) = driver.account_key() else { continue };
                if filtered.as_ref().is_some_and(|only| only.account != key) {
                    continue;
                }
                let list = driver.list();
                let cached = window.store.files().search_cached(key.as_str(), text, messages::LOCAL_LIMIT * 4);
                let hidden = |token: &str| list.get(token).is_none_or(|conversation| conversation.is_sensitive);
                let only = filtered.as_ref().map(|only| only.token.as_str());
                for mut found in messages::cached(text, cached, only, author, hidden, &paging.shown) {
                    if first.as_deref() != Some(key.as_str()) {
                        found.token = key.conversation(&found.token).id();
                    }
                    paging.shown.insert(found.key());
                    rows.push(Row::Message(found));
                }
            }
        }
        let connected = window.driver().banner().is_none();
        if !enough {
            // Translators: Go To's message mode before two letters are typed.
            rows.push(Row::Note(tr("Type two letters to search").to_string()));
        } else if !connected {
            // Translators: Go To's message mode while the server cannot be reached: the messages the app has loaded
            // are searched, the server's are not.
            rows.push(Row::Note(tr("Not connected: only messages already loaded are searched").to_string()));
        }
        let objects: Vec<glib::BoxedAnyObject> = rows.into_iter().map(object).collect();
        self.set_rows(&objects);
        self.select_first();
        // Said after the first result: that the server's are missing matters as much.
        if enough && !connected && !self.opening.get() && self.has_results() {
            if let Some(Row::Note(note)) = self.row(self.model.n_items() - 1) {
                self.entry.announce(&note, gtk::AccessibleAnnouncementPriority::Low);
            }
        }
        if enough && connected {
            let generation = self.generation.get();
            let text = text.to_string();
            let weak = Rc::downgrade(self);
            let wait = glib::timeout_add_local_once(SERVER_PAUSE, move || {
                let Some(this) = weak.upgrade() else { return };
                this.server_wait.borrow_mut().take();
                if this.generation.get() == generation {
                    this.ask_messages(text, generation);
                }
            });
            *self.server_wait.borrow_mut() = Some(wait);
        }
    }

    /// Asks the server for a page of messages, the next one when there was one; its new ones are added below.
    /// Asks every account's server for a page of messages (the one `In` names alone), the next one of each that had
    /// one; the new ones are added below, each account's named as its rows are.
    fn ask_messages(self: &Rc<Self>, text: String, generation: u64) {
        let Some(window) = self.window.upgrade() else { return };
        let (only_in, author) = match &*self.filter.borrow() {
            Filter::None => (None, None),
            Filter::In { token, .. } => (window.key_of(token), None),
            Filter::From { user, .. } => (None, Some(user.clone())),
        };
        let asked: Vec<(AccountKey, vox_core::talk_api::Client, Option<String>)> = {
            let mut paging = self.paging.borrow_mut();
            if paging.asking || !paging.has_more() {
                return;
            }
            if paging.pages.is_empty() {
                paging.pages = window
                    .drivers()
                    .iter()
                    .filter_map(|driver| driver.account_key())
                    .filter(|key| only_in.as_ref().is_none_or(|only| only.account == *key))
                    .map(|account| AccountPage { account, cursor: None, has_more: true })
                    .collect();
            }
            paging.asking = true;
            paging
                .pages
                .iter()
                .filter(|page| page.has_more)
                .filter_map(|page| Some((page.account.clone(), window.entry(&page.account)?.driver.session()?.client, page.cursor.clone())))
                .collect()
        };
        if asked.is_empty() {
            self.paging.borrow_mut().asking = false;
            return;
        }
        self.insert_before_tail(vec![Row::Searching]);
        let term = text.trim().to_string();
        let only_token = only_in.map(|only| only.token);
        let searches = async move {
            let asking: Vec<_> = asked
                .into_iter()
                .map(|(account, client, cursor)| {
                    let (term, only_token, author) = (term.clone(), only_token.clone(), author.clone());
                    tokio::spawn(async move {
                        let mut query = MessageSearch::new(&term);
                        query.limit = messages::PAGE;
                        query.cursor = cursor;
                        query.conversation = only_token.as_deref();
                        query.person = author.as_deref();
                        (account, client.search_messages(&query).await)
                    })
                })
                .collect();
            let mut answers = Vec::new();
            for asked in asking {
                if let Ok(answer) = asked.await {
                    answers.push(answer);
                }
            }
            answers
        };
        tasks::run(
            searches,
            glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |answers| {
                    if this.generation.get() != generation {
                        return;
                    }
                    this.remove_searching();
                    let Some(window) = this.window.upgrade() else { return };
                    let first = window.account_key();
                    let mut found: Vec<Found> = Vec::new();
                    let mut failed = 0;
                    let mut paging = this.paging.borrow_mut();
                    for (account, result) in answers {
                        let Some(page_of) = paging.pages.iter_mut().find(|page| page.account == account) else { continue };
                        let page = match result {
                            Ok(page) => page,
                            Err(error) => {
                                log::warn!("searching messages failed: {error}");
                                page_of.has_more = false;
                                failed += 1;
                                continue;
                            }
                        };
                        page_of.cursor = page.cursor;
                        page_of.has_more = page.has_more;
                        let list = window.entry(&account).map(|entry| entry.driver.list());
                        for hit in page.hits {
                            let conversation = list.as_ref().and_then(|list| list.get(&hit.token)).map(|conversation| conversation.display_name.clone());
                            let mut one = messages::from_server(&text, hit, conversation.as_deref());
                            if first.as_deref() != Some(account.as_str()) {
                                one.token = account.conversation(&one.token).id();
                            }
                            found.push(one);
                        }
                    }
                    paging.asking = false;
                    let added = messages::new_ones(found, &mut paging.shown);
                    drop(paging);
                    if added.is_empty() && failed > 0 && !this.has_results() {
                        // Translators: Go To's message mode when the server did not answer the search.
                        this.insert_before_tail(vec![Row::Note(tr("The server could not search messages").to_string())]);
                        return;
                    }
                    let count = added.len();
                    if count > 0 {
                        this.insert_before_tail(added.into_iter().map(Row::Message).collect());
                        // Translators: what a screen reader hears when messages found on the server are added to the
                        // list of Go To's message mode.
                        let said = fill(tr_n("{count} more result", "{count} more results", count as u64), &[("count", &count)]);
                        this.entry.announce(&said, gtk::AccessibleAnnouncementPriority::Low);
                    } else if !this.has_results() {
                        // Translators: Go To's message mode when neither the loaded messages nor the server's hold
                        // the words typed.
                        let none = tr("No messages found");
                        this.insert_before_tail(vec![Row::Note(none.to_string())]);
                    }
                    if this.selection.selected() == gtk::INVALID_LIST_POSITION {
                        this.select_first();
                    }
                }
            ),
        );
    }

    /// Whether the list holds a result.
    fn has_results(&self) -> bool {
        self.model.n_items() > self.tail()
    }

    /// In message mode, the server's next page once the selection nears the last row.
    fn more_when_near_the_end(self: &Rc<Self>) {
        if self.mode.get() != Mode::Messages {
            return;
        }
        let selected = self.selection.selected();
        let results = self.model.n_items() - self.tail();
        let wanted = {
            let paging = self.paging.borrow();
            paging.has_more() && !paging.asking
        };
        if wanted && selected != gtk::INVALID_LIST_POSITION && selected + NEAR_THE_END >= results {
            let text = self.entry.text().to_string();
            self.ask_messages(text, self.generation.get());
        }
    }

    /// How many rows follow the ranked ones: "Searching the server…" and "Search messages for".
    fn tail(&self) -> u32 {
        let count = self.model.n_items();
        (0..count).rev().take_while(|position| !self.row(*position).is_some_and(|row| row.is_result())).count() as u32
    }

    /// Inserts rows above the tail; the selected row stays selected, wherever it moves.
    fn insert_before_tail(&self, rows: Vec<Row>) {
        let at = self.model.n_items() - self.tail();
        let selected = self.selection.selected();
        let count = rows.len() as u32;
        let objects: Vec<glib::BoxedAnyObject> = rows.into_iter().map(object).collect();
        self.model.splice(at, 0, &objects);
        if selected != gtk::INVALID_LIST_POSITION {
            self.selection.set_selected(if selected >= at { selected + count } else { selected });
        }
    }

    /// Takes a note out of the list (`no_match` once people are found), keeping the selected row selected.
    fn remove_note(&self, text: &str) {
        let selected = self.selection.selected();
        let Some(position) = (0..self.model.n_items()).find(|position| matches!(self.row(*position), Some(Row::Note(note)) if note == text)) else { return };
        self.model.remove(position);
        if selected != gtk::INVALID_LIST_POSITION && selected > position {
            self.selection.set_selected(selected - 1);
        }
    }

    fn remove_searching(&self) {
        let selected = self.selection.selected();
        let Some(position) = (0..self.model.n_items()).find(|position| matches!(self.row(*position), Some(Row::Searching))) else { return };
        self.model.remove(position);
        if selected != gtk::INVALID_LIST_POSITION && selected > position {
            self.selection.set_selected(selected - 1);
        }
    }

    /// The selected row is the entry's active descendant, and is said.
    fn selection_moved(&self) {
        let object = self.model.item(self.selection.selected()).and_downcast::<glib::BoxedAnyObject>();
        let Some(object) = object else {
            self.entry.reset_relation(gtk::AccessibleRelation::ActiveDescendant);
            return;
        };
        let item = object.borrow::<Item>();
        if let Some(widget) = item.widget.borrow().upgrade() {
            self.entry.update_relation(&[gtk::accessible::Relation::ActiveDescendant(widget.upcast_ref())]);
        }
        if !self.opening.get() && !self.quiet.get() {
            self.entry.announce(&self.spoken(&item.row), gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    fn bind(&self, list_item: &gtk::ListItem) {
        let Some(object) = list_item.item().and_downcast::<glib::BoxedAnyObject>() else { return };
        let Some(widget) = list_item.child() else { return };
        let item = object.borrow::<Item>();
        item.widget.replace(widget.downgrade());
        if list_item.is_selected() {
            self.entry.update_relation(&[gtk::accessible::Relation::ActiveDescendant(widget.upcast_ref())]);
        }
        let parts = parts(&widget);
        list_item.set_selectable(item.row.selectable());
        list_item.set_activatable(item.row.selectable());
        list_item.set_accessible_label(&self.spoken(&item.row));
        parts.detail.set_visible(false);
        parts.badge.set_visible(false);
        parts.archived.set_visible(false);
        parts.shortcut.set_visible(false);
        parts.avatar.set_visible(false);
        crate::util::show_dot(&parts.dot, None);
        parts.icon.set_visible(true);
        parts.excerpt.set_visible(false);
        parts.title.remove_css_class("dim-label");
        parts.kind.set_label("");
        match &item.row {
            Row::Hit { hit, why } => {
                parts.title.set_markup(&marked(&hit.entry.title, hit.highlights()));
                if let Some(detail) = why.clone().or_else(|| hit.entry.detail.clone()) {
                    parts.detail.set_label(&detail);
                    parts.detail.set_visible(true);
                }
                parts.kind.set_label(kind_label(&hit.entry.id, hit.entry.kind));
                if let Some(key) = hit.entry.shortcut.as_deref().and_then(key_in_words) {
                    parts.shortcut.set_label(&key);
                    parts.shortcut.set_visible(true);
                }
                match Target::parse(&hit.entry.id) {
                    Some(Target::Conversation { .. } | Target::Person { .. }) => {
                        parts.icon.set_visible(false);
                        parts.avatar.set_visible(true);
                        parts.avatar.set_text(Some(&hit.entry.title));
                        parts.avatar.set_custom_image(None::<&gdk::Paintable>);
                        crate::util::show_dot(&parts.dot, self.presence(&hit.entry.id));
                        let opened = self.opened.borrow();
                        if let (Some(conversation), Some(window)) = (opened.as_ref().and_then(|opened| opened.conversation(&hit.entry.id)), self.window.upgrade()) {
                            window.load_conversation_avatar(conversation, &parts.avatar);
                            // The capsule as the list has it.
                            let unread = opened.as_ref().map(|opened| opened.unread(&hit.entry.id)).unwrap_or_default();
                            crate::util::show_capsule(&parts.badge, vox_core::sidebar::Capsule::of(conversation, unread).as_ref(), unread.messages, unread.mentioned);
                            parts.archived.set_visible(conversation.is_archived);
                        }
                    }
                    Some(Target::Setting(_)) => parts.icon.set_icon_name(Some("emblem-system-symbolic")),
                    _ => {
                        parts.icon.set_icon_name(Some(if hit.entry.destructive { "dialog-warning-symbolic" } else { "go-next-symbolic" }));
                        if self.opened.borrow().as_ref().is_some_and(|opened| opened.held.contains(&hit.entry.id)) {
                            parts.title.add_css_class("dim-label");
                        }
                    }
                }
            }
            Row::Searching => {
                parts.title.set_markup(&glib::markup_escape_text(&searching()));
                parts.title.add_css_class("dim-label");
                parts.icon.set_icon_name(Some("content-loading-symbolic"));
            }
            Row::SearchMessages(term) => {
                parts.title.set_markup(&glib::markup_escape_text(&search_messages_title(term)));
                parts.icon.set_icon_name(Some("system-search-symbolic"));
                if let Some(key) = commands::definition("search-messages").and_then(|definition| definition.linux).and_then(key_in_words) {
                    parts.shortcut.set_label(&key);
                    parts.shortcut.set_visible(true);
                }
            }
            Row::Message(found) => {
                let (conversation, label) = self.found_conversation(&found.token);
                let conversation = conversation.as_ref();
                let name = conversation.map(|conversation| conversation.display_name.clone()).unwrap_or_default();
                parts.title.set_markup(&glib::markup_escape_text(&name));
                let line = message_line(found);
                parts.detail.set_label(&if label.is_empty() { line } else { vox_core::accounts::label_and_time(&label, &line) });
                parts.detail.set_visible(true);
                parts.excerpt.set_markup(&marked_bytes(&found.excerpt, &found.marks));
                parts.excerpt.set_visible(true);
                parts.icon.set_visible(false);
                parts.avatar.set_visible(true);
                parts.avatar.set_text(Some(&name));
                parts.avatar.set_custom_image(None::<&gdk::Paintable>);
                if let (Some(conversation), Some(window)) = (conversation, self.window.upgrade()) {
                    window.load_conversation_avatar(conversation, &parts.avatar);
                }
            }
            Row::Note(note) => {
                parts.title.set_markup(&glib::markup_escape_text(note));
                parts.title.add_css_class("dim-label");
                parts.icon.set_icon_name(Some("system-search-symbolic"));
            }
            Row::Heading(title, subject) => {
                parts.title.set_markup(&format!("<b>{}</b>", glib::markup_escape_text(title)));
                parts.icon.set_visible(false);
                parts.avatar.set_visible(true);
                parts.avatar.set_text(Some(&subject.title));
                parts.avatar.set_custom_image(None::<&gdk::Paintable>);
                let opened = self.opened.borrow();
                let conversation = opened.as_ref().and_then(|opened| opened.conversation(&subject.id).or_else(|| subject.token.as_ref().and_then(|token| opened.first(token))));
                if let (Some(conversation), Some(window)) = (conversation, self.window.upgrade()) {
                    window.load_conversation_avatar(conversation, &parts.avatar);
                }
            }
            Row::Action(action, subject) => {
                parts.title.set_markup(&glib::markup_escape_text(&action_title(*action, &subject.title)));
                parts.icon.set_icon_name(Some(action_icon(*action)));
            }
            Row::MessageAction(action, _) => {
                parts.title.set_markup(&glib::markup_escape_text(&found_action_title(*action)));
                parts.icon.set_icon_name(Some(match action {
                    FoundAction::Show => "go-next-symbolic",
                    FoundAction::ReplyPrivately => "avatar-default-symbolic",
                }));
            }
        }
    }

    /// The presence dot for a row's id: a one-to-one's other person's status, or a person's as last told (their
    /// conversations' participants, the server's search); none for a group, a command or a status not known.
    fn presence(&self, id: &str) -> Option<vox_core::statuses::Colour> {
        match Target::parse(id)? {
            Target::Person { account, user } => vox_core::statuses::dot(self.palette.upgrade()?.members.borrow().status_of(&account, &user)),
            Target::Conversation { .. } => {
                let opened = self.opened.borrow();
                let conversation = opened.as_ref()?.conversation(id)?;
                vox_core::statuses::dot(conversation.status.as_deref().filter(|_| conversation.kind == ConversationType::OneToOne))
            }
            _ => None,
        }
    }

    /// What a screen reader says for a row: one line, its title, kind, why, unread count and key in words.
    fn spoken(&self, row: &Row) -> String {
        match row {
            Row::Hit { hit, why } => {
                let mut parts = vec![hit.entry.title.clone()];
                parts.extend(self.presence(&hit.entry.id).map(|presence| presence.words().to_string()));
                parts.push(kind_label(&hit.entry.id, hit.entry.kind).to_string());
                if let Some(line) = why.clone().or_else(|| hit.entry.detail.clone()) {
                    parts.push(line);
                }
                let opened = self.opened.borrow();
                if let Some((opened, conversation)) = opened.as_ref().and_then(|opened| Some((opened, opened.conversation(&hit.entry.id)?))) {
                    let unread = opened.unread(&hit.entry.id);
                    if unread.messages > 0 {
                        parts.push(vox_core::conversations::unread_words(unread.messages, unread.mentioned));
                    }
                    if conversation.is_archived {
                        // Translators: said for an archived conversation in Go To's list.
                        parts.push(tr("Archived").to_string());
                    }
                }
                if let Some(key) = hit.entry.shortcut.as_deref().and_then(key_in_words) {
                    parts.push(key);
                }
                parts.join(", ")
            }
            Row::Searching => searching(),
            Row::SearchMessages(term) => search_messages_title(term),
            Row::Message(found) => {
                let (conversation, label) = self.found_conversation(&found.token);
                let name = conversation.map(|conversation| conversation.display_name.clone()).unwrap_or_default();
                [name, label, message_line(found), found.excerpt.clone()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", ")
            }
            Row::Note(note) | Row::Heading(note, _) => note.clone(),
            Row::Action(action, subject) => action_title(*action, &subject.title),
            Row::MessageAction(action, _) => found_action_title(*action),
        }
    }

    /// A message found's conversation, on its own account (another account's named by `ConversationKey::id`), and
    /// that account's label, empty with one account.
    fn found_conversation(&self, named: &str) -> (Option<Conversation>, String) {
        let Some(window) = self.window.upgrade() else { return (None, String::new()) };
        let Some(key) = window.key_of(named) else { return (None, String::new()) };
        let conversation = window.entry(&key.account).and_then(|entry| entry.driver.conversation(&key.token));
        (conversation, window.label_of(&key.account).text)
    }

    /// Does the row's one thing: a place opens, a command runs. Go To closes first, so the focus goes back to the
    /// window.
    fn activate(self: &Rc<Self>, position: u32) {
        let Some(row) = self.row(position) else { return };
        let (Some(palette), Some(window)) = (self.palette.upgrade(), self.window.upgrade()) else { return };
        let key = Query::parse(&self.entry.text()).key();
        match row {
            Row::Searching | Row::Note(_) | Row::Heading(..) => {}
            Row::Action(action, subject) => self.act(action, subject, &key),
            Row::MessageAction(action, found) => {
                self.close();
                self.to_main(&window);
                let session = window.key_of(&found.token).and_then(|key| window.entry(&key.account)).and_then(|entry| entry.driver.session());
                let reply = found.private_reply().map(|reply| vox_core::private_reply::PrivateReply { from: ConversationKey::token_of(&reply.from).to_owned(), ..reply });
                match (action, reply, session) {
                    (FoundAction::ReplyPrivately, Some(reply), Some(session)) => crate::conversation::reply_privately(&window, &session, reply),
                    _ => open_at(&window, &found),
                }
            }
            // Message mode in the same window, the text carried over.
            Row::SearchMessages(term) => self.to_messages(term),
            Row::Message(found) => {
                self.close();
                self.to_main(&window);
                open_at(&window, &found);
            }
            Row::Hit { hit, .. } => {
                let id = hit.entry.id.clone();
                // A command that shows another list in Go To changes it in place; the text that found the command
                // is not the search.
                if let Some(Target::Command(name)) = Target::parse(&id) {
                    if stays_in_go_to(&name) {
                        palette.picked(&id, &key);
                        self.to_messages(String::new());
                        return;
                    }
                }
                self.close();
                if !matches!(Target::parse(&id), Some(Target::Command(ref name)) if stays_in_call(name)) {
                    self.to_main(&window);
                }
                match Target::parse(&id) {
                    Some(Target::Conversation { token, .. }) => {
                        // Opening it counts its use (`Window::open_conversation`); the text is learned here.
                        palette.learn(&id, &key);
                        window.open_conversation(&opened_as(&id, &token));
                    }
                    Some(Target::Person { account, user }) => {
                        palette.picked(&id, &key);
                        crate::person_composer::show(&window, &account, &user, &hit.entry.title);
                    }
                    Some(Target::Command(name)) => {
                        palette.picked(&id, &key);
                        run(&window, &name);
                    }
                    Some(Target::Setting(name)) => {
                        let Some(setting) = SettingId::parse(&name) else { return };
                        palette.picked(&id, &key);
                        crate::preferences::show_row(&window, setting);
                    }
                    None => {}
                }
            }
        }
    }
}

impl Ui {
    /// Does one of a row's actions: Go To closes first, except where the action shows another list in it.
    fn act(self: &Rc<Self>, action: RowAction, subject: Subject, key: &str) {
        let (Some(palette), Some(window)) = (self.palette.upgrade(), self.window.upgrade()) else { return };
        match action {
            RowAction::SearchHere | RowAction::MessagesFrom => {
                *self.filter.borrow_mut() = match (action, &subject.token, &subject.user) {
                    (RowAction::SearchHere, Some(token), _) => Filter::In { token: token.clone(), name: subject.title.clone() },
                    (RowAction::MessagesFrom, _, Some(user)) => Filter::From { user: user.clone(), name: subject.title.clone() },
                    _ => return,
                };
                self.to_messages(String::new());
            }
            RowAction::ConversationsWith => self.show_conversations_with(&subject),
            RowAction::Open | RowAction::Chat => {
                self.close();
                self.to_main(&window);
                match &subject.token {
                    Some(token) => {
                        palette.learn(&subject.id, key);
                        window.open_conversation(&opened_as(&subject.id, token));
                    }
                    None => {
                        let Some(user) = &subject.user else { return };
                        palette.picked(&subject.id, key);
                        let account = match Target::parse(&subject.id) {
                            Some(Target::Person { account, .. }) => account,
                            _ => String::new(),
                        };
                        crate::person_composer::show(&window, &account, user, &subject.title);
                    }
                }
            }
            RowAction::Call | RowAction::VideoCall | RowAction::Details => {
                let Some(token) = subject.token.clone() else { return };
                self.close();
                self.to_main(&window);
                palette.learn(&subject.id, key);
                let token = opened_as(&subject.id, &token);
                window.open_conversation(&token);
                when_open(&window, &token, move |view| match action {
                    RowAction::Details => {
                        if let Some(details) = view.details() {
                            details.show();
                        }
                    }
                    _ => view.start_call(action == RowAction::VideoCall),
                });
            }
        }
    }
}

/// Conversations with Anna when none is found.
fn none_with(name: &str) -> String {
    // Translators: Go To's Conversations with Anna when none is found among the conversations whose members the app
    // has seen or asked for. {name} is the person's.
    fill(tr("No conversations with {name} seen yet"), &[("name", &name)])
}

/// An action's title on its row, the person's name in it where it has one.
fn action_title(action: RowAction, name: &str) -> String {
    match action {
        // Translators: actions on a row of Go To (→ or Tab): open the conversation.
        RowAction::Open => tr("Open").to_string(),
        // Translators: actions on a person's row of Go To: write to them.
        RowAction::Chat => tr("Chat").to_string(),
        RowAction::Call => tr("Call").to_string(),
        RowAction::VideoCall => tr("Video Call").to_string(),
        RowAction::Details => tr("Details").to_string(),
        // Translators: actions on a conversation's row of Go To: search its messages.
        RowAction::SearchHere => tr("Search Messages Here").to_string(),
        RowAction::ConversationsWith => conversations_with_title(name),
        // Translators: actions on a person's row of Go To: search the messages they wrote. {name} is theirs.
        RowAction::MessagesFrom => fill(tr("Messages from {name}"), &[("name", &name)]),
    }
}

/// A message found's action on its row.
fn found_action_title(action: FoundAction) -> String {
    match action {
        // Translators: Go To's actions on a message found (→ or Tab): open its conversation at it.
        FoundAction::Show => tr("Show in Conversation").to_string(),
        FoundAction::ReplyPrivately => tr("Reply Privately").to_string(),
    }
}

/// A conversation of account `account` as a row of Go To.
fn conversation_hit(account: &str, conversation: &Conversation) -> Hit {
    Hit { entry: Arc::new(sources::conversation_entry(account, conversation, &[])), matched: None, learned: false }
}

fn conversations_with_title(name: &str) -> String {
    // Translators: actions on a person's row of Go To: the conversations both are in. {name} is theirs.
    fill(tr("Conversations with {name}"), &[("name", &name)])
}

fn action_icon(action: RowAction) -> &'static str {
    match action {
        RowAction::Open | RowAction::Chat => "chat-message-new-symbolic",
        RowAction::Call => "call-start-symbolic",
        RowAction::VideoCall => "camera-video-symbolic",
        RowAction::Details => "info-outline-symbolic",
        RowAction::SearchHere | RowAction::MessagesFrom => "system-search-symbolic",
        RowAction::ConversationsWith => "system-users-symbolic",
    }
}

/// Runs `then` on the conversation's view once it is open (it opens a moment after `Window::open_conversation`).
fn when_open(window: &Rc<Window>, token: &str, then: impl FnOnce(Rc<crate::conversation::ConversationView>) + 'static) {
    let (window, token) = (window.clone(), token.to_string());
    let mut then = Some(then);
    let tries = Cell::new(0);
    glib::timeout_add_local(Duration::from_millis(100), move || {
        if let Some(view) = window.open_view().filter(|view| view.token == ConversationKey::token_of(&token)) {
            if let Some(then) = then.take() {
                then(view);
            }
            return glib::ControlFlow::Break;
        }
        tries.set(tries.get() + 1);
        if tries.get() >= 60 {
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}

/// The places in the order a first run shows them, the open conversation left out: the unread first, then the
/// latest activity, archived conversations after the rest; people seen without a one-to-one last.
fn initial_order(opened: &Opened) -> Vec<Candidate> {
    let mut places: Vec<(&Candidate, Option<&Conversation>)> = opened
        .places
        .iter()
        .map(|candidate| (candidate, opened.conversation(candidate.id())))
        .filter(|(candidate, _)| key_id(candidate.id()).is_none_or(|id| Some(&id) != opened.open.as_ref()))
        .collect();
    places.sort_by(|(_, left), (_, right)| match (left, right) {
        (Some(left), Some(right)) => left
            .is_archived
            .cmp(&right.is_archived)
            .then((right.unread_messages > 0).cmp(&(left.unread_messages > 0)))
            .then(right.last_activity.cmp(&left.last_activity)),
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    });
    places.into_iter().map(|(candidate, _)| candidate.clone()).collect()
}

fn searching() -> String {
    // Translators: a row at the end of Go To's list while the server is asked for people.
    tr("Searching the server…").to_string()
}

/// Go To's quiet line where no conversation, person, command or setting matches what is typed.
fn no_match() -> &'static str {
    // Translators: Go To's list, over "Search messages for", when nothing matches what is typed.
    tr("No Conversations Found")
}

fn search_messages_title(term: &str) -> String {
    // Translators: Go To's last row, which searches the messages for what was typed. {term} is the text typed.
    fill(tr("Search messages for “{term}”"), &[("term", &term)])
}

/// A message's second line: who wrote it, when, and that it is in a thread.
fn message_line(found: &Found) -> String {
    let mut parts = vec![found.author.clone(), crate::util::short_time(found.timestamp)];
    if found.thread_id.is_some() {
        // Translators: on a message found by Go To's message mode, after its author and time: it is a thread's.
        parts.push(tr("In a thread").to_string());
    }
    parts.retain(|part| !part.is_empty());
    parts.join(" · ")
}

/// The messages the open timeline holds, by its conversation: what message mode finds at once.
fn loaded_messages(window: &Rc<Window>) -> Loaded {
    window.open_view().map(|view| (view.token.clone(), view.held_messages())).into_iter().collect()
}

/// Opens the message's conversation and goes to the message, loading it when it is older than those loaded
/// (`ConversationView::reveal_message`); a server that cannot load around it opens it in the browser. The composer
/// takes the focus, so the next keys write the answer.
fn open_at(window: &Rc<Window>, found: &Found) {
    open_message(window, &found.token, found.message_id, found.link.clone());
}

/// Opens conversation `token` at message `id`, the focus in its composer; where the window cannot load the message,
/// `link` (Talk's web address for it) opens in the browser.
pub fn open_message(window: &Rc<Window>, token: &str, id: i64, link: Option<String>) {
    window.open_conversation(token);
    let shown = window.clone();
    when_open(window, token, move |view| {
        if !view.reveal_message(id, link.clone()) {
            if let Some(link) = &link {
                // Translators: a toast after choosing a message found that the window cannot load; Talk's web app
                // opens on it.
                shown.toast(tr("That message is older than those loaded: it opens in the browser"));
                crate::util::open_uri(link);
            }
        }
        shown.go_to_area(Area::Composer);
    });
}

/// The text selected in the focused label (a message's in the timeline), for Ctrl+Shift+K to search for.
pub fn selected_text(window: &Window) -> Option<String> {
    let label = gtk::prelude::GtkWindowExt::focus(&window.window)?.downcast::<gtk::Label>().ok()?;
    let (start, end) = label.selection_bounds()?;
    let (start, end) = (start.min(end) as usize, start.max(end) as usize);
    let text: String = label.text().chars().skip(start).take(end - start).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

/// The row's kind, said and shown dimly beside it.
fn kind_label(id: &str, kind: Kind) -> &'static str {
    match (Target::parse(id), kind) {
        // Translators: the kind of a row in Go To, shown beside it: someone to write to.
        (Some(Target::Person { .. }), _) => tr("Person"),
        // Translators: the kind of a row in Go To, shown beside it.
        (_, Kind::Place) => tr("Conversation"),
        // Translators: the kind of a row in Go To, shown beside it.
        (_, Kind::Command) => tr("Command"),
        // Translators: the kind of a row in Go To, shown beside it: a row in Preferences.
        (_, Kind::Setting) => tr("Setting"),
    }
}

/// A GTK accelerator in words, as a screen reader says it ("Ctrl+Shift+K").
fn key_in_words(accelerator: &str) -> Option<String> {
    let (key, modifiers) = gtk::accelerator_parse(accelerator)?;
    Some(gtk::accelerator_get_label(key, modifiers).to_string())
}

/// The title as Pango markup, the matched letters in bold.
fn marked(title: &str, highlights: &[std::ops::Range<usize>]) -> String {
    marked_bytes(title, &byte_ranges(title, highlights))
}

/// Text as Pango markup, the byte ranges given in bold (a message's excerpt).
fn marked_bytes(text: &str, ranges: &[std::ops::Range<usize>]) -> String {
    let mut markup = String::with_capacity(text.len() + 16);
    let mut at = 0;
    for range in ranges {
        if range.start < at || range.end > text.len() || !text.is_char_boundary(range.start) || !text.is_char_boundary(range.end) {
            continue;
        }
        markup.push_str(&glib::markup_escape_text(&text[at..range.start]));
        markup.push_str("<b>");
        markup.push_str(&glib::markup_escape_text(&text[range.clone()]));
        markup.push_str("</b>");
        at = range.end;
    }
    markup.push_str(&glib::markup_escape_text(&text[at..]));
    markup
}

fn row_widget() -> gtk::Widget {
    let avatar = adw::Avatar::new(28, None, true);
    let (avatar_overlay, dot) = crate::util::avatar_with_status(&avatar);
    let icon = gtk::Image::builder().pixel_size(16).width_request(28).height_request(28).build();
    let title = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).use_markup(true).build();
    let detail = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label"]).build();
    let excerpt = gtk::Label::builder().xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).use_markup(true).visible(false).build();
    let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
    text.append(&title);
    text.append(&detail);
    text.append(&excerpt);
    let badge = gtk::Label::builder().css_classes(["unread-badge"]).valign(gtk::Align::Center).build();
    let archived = gtk::Image::builder().icon_name("folder-symbolic").pixel_size(12).css_classes(["dim-label"]).build();
    let kind = gtk::Label::builder().css_classes(["caption", "dim-label"]).valign(gtk::Align::Center).build();
    let shortcut = gtk::Label::builder().css_classes(["caption", "dim-label", "numeric"]).valign(gtk::Align::Center).build();
    let row = gtk::Box::builder().spacing(10).margin_top(4).margin_bottom(4).margin_start(4).margin_end(4).build();
    for child in [avatar_overlay.upcast_ref::<gtk::Widget>(), icon.upcast_ref(), text.upcast_ref(), badge.upcast_ref(), archived.upcast_ref(), kind.upcast_ref(), shortcut.upcast_ref()] {
        row.append(child);
    }
    // SAFETY: "parts" is only ever set here, to a `RowParts`, and read back as one by `parts`.
    unsafe {
        row.set_data("parts", RowParts { avatar, dot, icon, title, detail, badge, archived, kind, shortcut, excerpt });
    }
    row.upcast()
}

fn parts(widget: &gtk::Widget) -> &RowParts {
    // SAFETY: set on every row widget as it is made (`row_widget`), as a `RowParts`, and never taken off or replaced.
    unsafe { widget.data::<RowParts>("parts").expect("a row of Go To").as_ref() }
}

/// A letter typed in the conversation list, which opens Go To with it (GNOME's type to search): printable, without
/// Ctrl, Alt or Super.
pub fn typed(key: gdk::Key, modifiers: gdk::ModifierType) -> Option<char> {
    if modifiers.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK) {
        return None;
    }
    key.to_unicode().filter(|character| !character.is_control() && !character.is_whitespace())
}

/// What Go To's commands decide "applies now" by: the account, the open conversation, the call, the status.
fn context(window: &Rc<Window>) -> Context {
    let session = window.session();
    let has = |feature: &str| session.as_ref().is_some_and(|session| session.talk().has(feature));
    let conversation = window.open_view().zip(session.as_ref()).map(|(view, session)| {
        let conversation = view.conversation();
        let mut context = ConversationContext::of(&conversation, &session.capabilities(&conversation));
        context.has_scheduled = true;
        context.has_breakout_rooms = crate::breakout_rooms::can_manage(session, &conversation);
        context
    });
    let call = window.open_calls().first().and_then(|token| window.call_window(token)).map(|call| call.palette_context());
    let status = window.window.application().and_then(|app| app.lookup_action("status")).and_then(|action| action.state()).and_then(|state| state.get::<String>());
    Context { signed_in: session.is_some(), open_conversations_listed: has("listable-rooms"), conversation, call, status }
}

/// Whether a command, chosen in Go To, shows another list in it rather than closing it: Search Messages, its
/// message mode.
fn stays_in_go_to(name: &str) -> bool {
    name == "search-messages"
}

/// Runs a command picked in Go To, as its menu item or key does; one that waits (the lobby) says why instead.
/// Go To's commands that act on the call itself: picked over the call's window, they leave it in front.
fn stays_in_call(name: &str) -> bool {
    matches!(
        name,
        "mute" | "unmute" | "camera-on" | "camera-off" | "raise-hand" | "lower-hand" | "share-screen" | "grid-view" | "speaker-view" | "end-call-for-everyone" | "leave-call" | "show-call" | "show-chat" | "hide-chat"
    )
}

fn run(window: &Rc<Window>, name: &str) {
    if let Some(why) = commands::held(name, &context(window)) {
        window.toast(why);
        return;
    }
    let app = window.window.application();
    let app_action = |action: &str, target: Option<&glib::Variant>| {
        if let Some(app) = &app {
            app.activate_action(action, target);
        }
    };
    let view = window.open_view();
    let token = view.as_ref().map(|view| view.token.clone()).unwrap_or_default();
    let details = || view.as_ref().and_then(|view| view.details());
    let call = || window.open_calls().first().and_then(|token| window.call_window(token));
    match name {
        "new-conversation" => app_action("new-conversation", None),
        "join-open-conversation" => crate::new_conversation::show_open(window),
        "search-messages" => app_action("search-messages", None),
        "find-in-conversation" => app_action("find", None),
        "conversation-details" => {
            if let Some(details) = details() {
                details.show();
            }
        }
        "threads" | "breakout-rooms" | "new-poll" | "new-thread" => {
            if let Some(view) = &view {
                view.run_action(name);
            }
        }
        "scheduled-messages" => {
            if let Some(view) = &view {
                view.run_action("scheduled");
            }
        }
        "add-people" => {
            if let Some(details) = details() {
                details.add_people();
            }
        }
        "rename-conversation" => {
            if let Some(details) = details() {
                details.rename();
            }
        }
        "mark-read" => window.mark_read_here(&token),
        "mark-unread" => window.mark_unread_here(&token),
        "add-favorite" | "remove-favorite" => window.set_favorite(&token, name == "add-favorite"),
        "notify-all" | "notify-mentions" | "notify-off" => {
            let level = match name {
                "notify-all" => 1,
                "notify-mentions" => 2,
                _ => 3,
            };
            if let Some(details) = details() {
                details.set_notifications(level);
            }
        }
        "archive" | "unarchive" => window.set_archived(&token, name == "archive", false),
        "copy-link" | "open-in-browser" => {
            let Some(session) = window.session() else { return };
            let link = session.client.conversation_link(&token);
            if name == "open-in-browser" {
                crate::util::open_uri(&link);
            } else if let Some(display) = gdk::Display::default() {
                display.clipboard().set_text(&link);
                // Translators: shown when Go To's Copy Link has put the conversation's link on the clipboard.
                window.toast(tr("Link copied"));
            }
        }
        "attach-file" => app_action("attach", None),
        "leave-conversation" => window.ask_to_leave(&token),
        "delete-conversation" => {
            if let Some(details) = details() {
                details.delete();
            }
        }
        "start-call" | "join-call" | "start-video-call" | "join-with-video" => {
            if let Some(view) = &view {
                view.start_call(name.contains("video"));
            }
        }
        "show-call" => window.show_call(),
        "leave-call" => window.leave_call(),
        "mute" | "unmute" | "camera-on" | "camera-off" | "raise-hand" | "lower-hand" | "share-screen" | "grid-view" | "speaker-view" | "end-call-for-everyone" | "show-chat" | "hide-chat" => {
            if let Some(call) = call() {
                call.run_palette_command(name);
            }
        }
        "status-online" | "status-away" | "status-busy" | "status-dnd" | "status-invisible" => {
            let status = name.trim_start_matches("status-");
            app_action("status", Some(&status.to_variant()));
        }
        "status-message" => app_action("status-message", None),
        "preferences" => app_action("preferences", None),
        "keyboard-shortcuts" => app_action("shortcuts", None),
        "go-to-sidebar" | "go-to-messages" | "go-to-message-field" | "go-to-details" => {
            let area = match name {
                "go-to-sidebar" => Area::Sidebar,
                "go-to-messages" => Area::Timeline,
                "go-to-message-field" => Area::Composer,
                _ => Area::Details,
            };
            // After Go To has closed and given the focus back, so the area keeps it.
            let window = window.clone();
            glib::idle_add_local_once(move || {
                window.go_to_area(area);
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matched_letters_are_bold_and_the_rest_escaped() {
        assert_eq!(marked("Design & review", &[0..3, 9..12]), "<b>Des</b>ign &amp; <b>rev</b>iew");
        assert_eq!(marked("<b>", &[]), "&lt;b&gt;");
    }

    #[test]
    fn type_to_search_takes_printable_letters_without_modifiers() {
        assert_eq!(typed(gdk::Key::a, gdk::ModifierType::empty()), Some('a'));
        assert_eq!(typed(gdk::Key::A, gdk::ModifierType::SHIFT_MASK), Some('A'));
        assert_eq!(typed(gdk::Key::aring, gdk::ModifierType::empty()), Some('å'));
        assert_eq!(typed(gdk::Key::a, gdk::ModifierType::CONTROL_MASK), None);
        assert_eq!(typed(gdk::Key::space, gdk::ModifierType::empty()), None);
        assert_eq!(typed(gdk::Key::Return, gdk::ModifierType::empty()), None);
    }

    #[test]
    fn every_linux_command_runs_something() {
        // A command `run` does not know would do nothing when picked.
        let source = include_str!("palette.rs");
        let run = &source[source.find("fn run(").expect("run")..source.find("#[cfg(test)]").expect("tests")];
        for command in commands::registry(Platform::Linux).all() {
            let name = command.entry.id.trim_start_matches("cmd:");
            assert!(run.contains(&format!("\"{name}\"")), "Go To's {name} runs nothing on Linux");
        }
    }

    #[test]
    fn over_the_call_window_only_the_call_commands_leave_it_in_front() {
        // Each is one of Go To's commands, so a renamed one is not silently sent to the main window.
        let names: Vec<String> = commands::registry(Platform::Linux).all().map(|command| command.entry.id.trim_start_matches("cmd:").to_string()).collect();
        let staying: Vec<&String> = names.iter().filter(|name| stays_in_call(name)).collect();
        assert_eq!(staying.len(), 14, "{staying:?}");
        assert!(!stays_in_call("new-conversation") && !stays_in_call("preferences") && !stays_in_call("start-call"));
    }

    #[test]
    fn only_search_messages_stays_in_go_to_and_nothing_closes_it_but_close() {
        // A command that runs after Go To closed and then shows Go To again would find it still closing, and be lost
        // with it: the one that shows a list in Go To changes it in place.
        let staying: Vec<String> = commands::registry(Platform::Linux).all().map(|command| command.entry.id.trim_start_matches("cmd:").to_string()).filter(|name| stays_in_go_to(name)).collect();
        assert_eq!(staying, ["search-messages"]);
        // Every way of closing goes through `Ui::close`, which marks Go To closing, so nothing asked for while it
        // closes is lost (`Palette::show` shows it again once it has closed).
        let source = include_str!("palette.rs");
        let code = &source[..source.find("#[cfg(test)]").expect("tests")];
        assert_eq!(code.matches(".dialog.close()").count(), 0, "close Go To with Ui::close");
        assert_eq!(code.matches(".force_close()").count(), 1, "only Ui::close closes the dialog");
    }
}
