//! Go To on the Mac (docs/palette.md, "Across the bridge to Swift"; ROADMAP.md, M3, step 5b): the core's palette
//! (`vox_core::palette`, over `quickpick`) as an object Swift asks and draws.
//!
//! **Nothing is matched or ranked in Swift.** A [`Palette`] gathers what it searches when it opens (the account's
//! places, the commands that apply to the window's [`PaletteContext`] and that the app runs, and the clock, so the
//! order holds still while it is open), ranks each text Swift gives it, and hands back rows as records
//! ([`PaletteRow`]): the title with its matched letters as UTF-16 ranges for `AttributedString`, the second line, the
//! kind's word, the key as the menus draw it, and what VoiceOver says for the row, in the core's words.
//!
//! **Late results** (the server's people, the server's messages, the conversations someone is in) are async calls
//! with the bridge's [`Cancel`] and the text's generation: an answer for an older text comes back empty, and what is
//! new is handed back to be put above the list's tail, so no row above it moves.
//!
//! **What is learned** is one store per device ([`PaletteShared`], `quickpick.json` in the app's data folder, beside
//! the account's files): every window's palette and the sidebar's search share it. Sign Out keeps it, dropping the
//! places of the account that left; Forget empties it. It is written a few seconds after a change and when the app
//! quits ([`Account::palette_save`]), never on a timer of its own.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use talk_api::conversations::{Conversation, ConversationType};
use talk_api::participants::ParticipantSource;
use talk_api::search::MessageSearch;
use talk_api::user_status::StatusType;
use vox_core::i18n::{fill, tr, tr_n};
use vox_core::palette::commands::{self, Context, ConversationContext, Platform};
use vox_core::palette::messages::{self, Found, FoundAction};
use vox_core::palette::quickpick::{utf16_ranges, Candidate, FileStore, Hit, Kind, Query, Ranker, Results, Store};
use vox_core::palette::sources::{self, Members, RowAction};
use vox_core::palette::{conversation_id, Target};

use crate::account::Account;
use crate::conversations::ConversationRow;
use crate::timeline::Conversation as OpenConversation;
use crate::{cancellable, runtime, BridgeError, Cancel};

/// The places shown before anything is typed.
const INITIAL_ROWS: usize = 8;
/// How many of the server's people are asked for.
const SERVER_PEOPLE: u32 = 10;
/// How long after a change what was learned is written: picks come in bursts.
const SAVE_AFTER: Duration = Duration::from_secs(3);
/// Conversations with Anna asks the members of this many groups not seen yet, the most recently active.
const MEMBERS_ASKED: usize = 30;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A range of a text, in UTF-16 code units, as `AttributedString` and `NSString` count.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct MarkRange {
    pub start: u32,
    pub length: u32,
}

fn marks(text: &str, char_ranges: &[std::ops::Range<usize>]) -> Vec<MarkRange> {
    utf16_ranges(text, char_ranges)
        .into_iter()
        .map(|range| MarkRange { start: range.start as u32, length: (range.end - range.start) as u32 })
        .collect()
}

/// A message's marks: the core gives them as byte ranges of its excerpt.
fn byte_marks(text: &str, byte_ranges: &[std::ops::Range<usize>]) -> Vec<MarkRange> {
    byte_ranges
        .iter()
        .filter(|range| range.end <= text.len() && text.is_char_boundary(range.start) && text.is_char_boundary(range.end))
        .map(|range| {
            let start = text[..range.start].encode_utf16().count();
            let length = text[range.clone()].encode_utf16().count();
            MarkRange { start: start as u32, length: length as u32 }
        })
        .collect()
}

/// What a row is, for its picture or symbol and what Return does on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PaletteRowKind {
    Conversation,
    /// Someone without a one-to-one: Return opens an empty composer for them.
    Person,
    Command,
    Setting,
    /// "Search messages for “budget”", the main list's last row whenever text is typed.
    SearchMessages,
    /// "Searching the server…", while a request is out.
    Searching,
    /// A message found, in message mode.
    Message,
    /// What message mode says instead of results; never selected.
    Note,
    /// The name over a row's actions; never selected.
    Heading,
    /// One of a row's actions (→ or Tab).
    Action,
}

/// What → or Tab offers on a row (`vox_core::palette::sources::RowAction`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PaletteAction {
    Open,
    Chat,
    Call,
    VideoCall,
    Details,
    SearchHere,
    ConversationsWith,
    MessagesFrom,
    /// A message found's: its conversation, opened at it (what Return does on it).
    ShowInConversation,
    /// A message found's: Reply Privately ([`Palette::private_reply`]).
    ReplyPrivately,
}

impl From<FoundAction> for PaletteAction {
    fn from(action: FoundAction) -> Self {
        match action {
            FoundAction::Show => PaletteAction::ShowInConversation,
            FoundAction::ReplyPrivately => PaletteAction::ReplyPrivately,
        }
    }
}

impl From<RowAction> for PaletteAction {
    fn from(action: RowAction) -> Self {
        match action {
            RowAction::Open => PaletteAction::Open,
            RowAction::Chat => PaletteAction::Chat,
            RowAction::Call => PaletteAction::Call,
            RowAction::VideoCall => PaletteAction::VideoCall,
            RowAction::Details => PaletteAction::Details,
            RowAction::SearchHere => PaletteAction::SearchHere,
            RowAction::ConversationsWith => PaletteAction::ConversationsWith,
            RowAction::MessagesFrom => PaletteAction::MessagesFrom,
        }
    }
}

/// A row of Go To, as Swift draws it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PaletteRow {
    /// The entry's id (`conv:…`, `person:…`, `cmd:…`, `set:…`); a message's `message:<token>:<id>`; empty for the
    /// rows that are not entries.
    pub id: String,
    pub kind: PaletteRowKind,
    pub title: String,
    /// The title's matched letters, to mark in bold.
    pub marks: Vec<MarkRange>,
    /// The second line: why it matched ("Anna Berg is in it"), a user id, a page; a message's author.
    pub detail: Option<String>,
    /// The kind in a word, shown dim beside it ("Conversation", "Command"); empty for the rows that are not entries.
    pub kind_label: String,
    /// The key, as the Mac's menus draw it ("⇧⌘U").
    pub shortcut: Option<String>,
    /// What VoiceOver says for it, as one line: title, kind, why, unread count, archived, the key in words.
    pub spoken: String,
    /// Asks first.
    pub destructive: bool,
    /// Rows that are only words (a note, a heading, "Searching the server…") are never selected.
    pub selectable: bool,
    /// The conversation's row as the sidebar has it, for its picture, unread count and archive mark.
    pub conversation: Option<ConversationRow>,
    /// The person's user id (a one-to-one's other person, or someone without one).
    pub user: Option<String>,
    /// The presence dot on the picture: a one-to-one's other person's, or the person's as last told (their
    /// conversations' participants, the server's search); none for a group or a status not known.
    pub presence: Option<crate::account::StatusColour>,
    /// A message's id, its excerpt and the words found in it.
    pub message_id: Option<i64>,
    pub excerpt: Option<String>,
    pub excerpt_marks: Vec<MarkRange>,
    /// A message's time, in seconds since the epoch, for the app's own time words.
    pub timestamp: i64,
    /// "In a thread", for a thread's message.
    pub thread: Option<String>,
    /// An action row's action.
    pub action: Option<PaletteAction>,
    /// A message's link in Talk's web app, where the server gave one.
    pub link: Option<String>,
    /// The key of the account a conversation, a person or a message found is of (SPEC.md, "More than one
    /// account"): a person found is written to as it, a message's private reply goes from it.
    pub account: Option<String>,
}

impl PaletteRow {
    fn words(kind: PaletteRowKind, title: String, selectable: bool) -> Self {
        PaletteRow {
            id: String::new(),
            kind,
            spoken: title.clone(),
            title,
            marks: Vec::new(),
            detail: None,
            kind_label: String::new(),
            shortcut: None,
            destructive: false,
            selectable,
            conversation: None,
            user: None,
            presence: None,
            message_id: None,
            excerpt: None,
            excerpt_marks: Vec::new(),
            timestamp: 0,
            thread: None,
            action: None,
            link: None,
            account: None,
        }
    }
}

/// Which window Go To opens in: a conversation window's picks of places open in the main window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PaletteWindow {
    Main,
    Conversation,
}

/// What the commands' "applies when" is decided over, as the window knows it; the rest (the conversation's state and
/// permissions, the account's status, the server's features) the bridge reads from the driver.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PaletteContext {
    /// The conversation open in the window, if any.
    pub open: Option<String>,
    pub window: PaletteWindow,
    /// The commands the app runs (by name, `new-conversation`): a command it does not run yet is not offered.
    pub commands: Vec<String>,
    /// The call this client is in, if any: its commands (Mute, Turn Camera On, Raise Hand, ...) are offered by it.
    pub call: Option<PaletteCall>,
}

/// The call's state as Go To's commands need it (`vox_core::palette::commands::CallContext`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PaletteCall {
    pub muted: bool,
    pub camera_on: bool,
    pub hand_raised: bool,
    pub can_share_screen: bool,
    pub speaker_view: bool,
    pub moderator: bool,
    /// The call window's Chat inspector shows: Go To offers Hide Chat, else Show Chat.
    pub chat_shown: bool,
}

impl From<PaletteCall> for commands::CallContext {
    fn from(call: PaletteCall) -> Self {
        commands::CallContext {
            muted: call.muted,
            camera_on: call.camera_on,
            hand_raised: call.hand_raised,
            can_share_screen: call.can_share_screen,
            speaker_view: call.speaker_view,
            moderator: call.moderator,
            chat_shown: call.chat_shown,
        }
    }
}

/// The rows for a text, and its generation.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PaletteResults {
    pub rows: Vec<PaletteRow>,
    pub generation: u64,
    /// The server is to be asked for people once typing rests ([`Palette::server_people`]).
    pub ask_server: bool,
}

/// Message mode narrowed to one conversation or one author, shown as a chip before the field.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum MessageFilter {
    Everywhere,
    In { token: String, name: String },
    From { user: String, name: String },
}

/// Message mode's rows for a text: the loaded messages at once, or the server's next page.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MessagePage {
    pub rows: Vec<PaletteRow>,
    pub generation: u64,
    /// The server is to be asked ([`Palette::more_messages`]), once typing rests or the selection nears the end.
    pub ask_server: bool,
    /// What to say below the rows instead of, or after, results: too little typed, none found, not connected.
    pub note: Option<PaletteRow>,
}

/// A command of the Mac's, as the core's table has it: for the menu bar's items and their check.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PaletteCommand {
    /// Its name (`mark-unread`); its entry id is `cmd:` and the name.
    pub name: String,
    /// Its title on the Mac, translated.
    pub title: String,
    /// The key, as the Mac's menus draw it.
    pub key: Option<String>,
    pub destructive: bool,
    /// Commands of which one applies at a time share a group (Mark as Read and Mark as Unread).
    pub group: Option<String>,
}

/// The Mac's commands, in the table's order.
#[uniffi::export]
pub fn palette_commands() -> Vec<PaletteCommand> {
    commands::COMMANDS
        .iter()
        .filter(|definition| definition.on(Platform::Mac))
        .map(|definition| {
            let entry = definition.entry(Platform::Mac);
            PaletteCommand {
                name: definition.name.to_string(),
                title: entry.title,
                key: definition.mac.map(str::to_string),
                destructive: definition.destructive,
                group: definition.exclusive.map(str::to_string),
            }
        })
        .collect()
}

/// A Mac key as VoiceOver says it: "Shift Command U".
#[uniffi::export]
pub fn key_in_words(key: String) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut rest = String::new();
    for character in key.chars() {
        match character {
            // Translators: a modifier key's name, as a screen reader says a shortcut on the Mac (Control-K).
            '⌃' => words.push(tr("Control").to_string()),
            // Translators: a modifier key's name, as a screen reader says a shortcut on the Mac (Option-Command-F).
            '⌥' => words.push(tr("Option").to_string()),
            // Translators: a modifier key's name, as a screen reader says a shortcut on the Mac (Shift-Command-K).
            '⇧' => words.push(tr("Shift").to_string()),
            // Translators: a modifier key's name, as a screen reader says a shortcut on the Mac (Command-K).
            '⌘' => words.push(tr("Command").to_string()),
            other => rest.push(other),
        }
    }
    let key = match rest.as_str() {
        // Translators: a key's name, as a screen reader says a shortcut on the Mac (Command-Comma).
        "," => tr("Comma").to_string(),
        other => other.to_uppercase(),
    };
    words.push(key);
    words.join(" ")
}

/// "Searching the server…", the row below the results while the server is asked.
#[uniffi::export]
pub fn palette_searching_row() -> PaletteRow {
    // Translators: a row at the end of Go To's list while the server is asked for people.
    PaletteRow::words(PaletteRowKind::Searching, tr("Searching the server…").to_string(), false)
}

/// The field's placeholder, which is also its name for VoiceOver.
#[uniffi::export]
pub fn palette_placeholder(messages: bool) -> String {
    if messages {
        // Translators: the placeholder of Go To's search field in message mode (Ctrl+Shift+K).
        tr("Search messages").to_string()
    } else {
        // Translators: the placeholder of Go To's search field; ">" shows the commands alone.
        tr("Go to a conversation, person, command or setting").to_string()
    }
}

/// The chip before the field for a filter of message mode ("In: Design review"); none for none.
#[uniffi::export]
pub fn palette_filter_chip(filter: MessageFilter) -> Option<String> {
    match filter {
        MessageFilter::Everywhere => None,
        // Translators: the chip before Go To's field when its message search is narrowed to one conversation.
        MessageFilter::In { name, .. } => Some(fill(tr("In: {name}"), &[("name", &name)])),
        // Translators: the chip before Go To's field when its message search is narrowed to one person's messages.
        MessageFilter::From { name, .. } => Some(fill(tr("From: {name}"), &[("name", &name)])),
    }
}

/// What VoiceOver hears when rows are added below: "3 more results".
#[uniffi::export]
pub fn palette_more_results(count: u32) -> String {
    // Translators: what a screen reader hears when people found on the server are added to Go To's list.
    fill(tr_n("{count} more result", "{count} more results", u64::from(count)), &[("count", &count)])
}

/// The word for a row's kind.
fn kind_label(id: &str, kind: Kind) -> String {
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
    .to_string()
}

fn search_messages_title(term: &str) -> String {
    // Translators: Go To's last row, which searches the messages for what was typed. {term} is the text typed.
    fill(tr("Search messages for “{term}”"), &[("term", &term)])
}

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
        // Translators: actions on a person's row of Go To: the conversations both are in. {name} is theirs.
        RowAction::ConversationsWith => fill(tr("Conversations with {name}"), &[("name", &name)]),
        // Translators: actions on a person's row of Go To: search the messages they wrote. {name} is theirs.
        RowAction::MessagesFrom => fill(tr("Messages from {name}"), &[("name", &name)]),
    }
}

/// The store of what Go To learned, and the members seen, for the whole app: every window's palette and the
/// sidebar's search share them. Kept on the [`Account`] object.
pub(crate) struct PaletteShared {
    store: Mutex<FileStore>,
    members: Mutex<Members>,
    /// Changes with every member list remembered: the places are folded again at the next opening.
    members_version: AtomicU64,
    save_pending: AtomicBool,
}

impl PaletteShared {
    pub(crate) fn open(data: &std::path::Path) -> Arc<Self> {
        Arc::new(PaletteShared {
            store: Mutex::new(FileStore::open(vox_core::palette::store_path(data))),
            members: Mutex::new(Members::default()),
            members_version: AtomicU64::new(0),
            save_pending: AtomicBool::new(false),
        })
    }

    fn change(self: &Arc<Self>, change: impl FnOnce(&mut Store)) {
        locked(&self.store).change(change);
        if self.save_pending.swap(true, Ordering::SeqCst) {
            return;
        }
        let shared = self.clone();
        runtime().spawn(async move {
            tokio::time::sleep(SAVE_AFTER).await;
            shared.save();
        });
    }

    /// What Go To learned, for a ranking of its own (Forward…'s conversations).
    pub(crate) fn with_learned<T>(&self, read: impl FnOnce(&Store) -> T) -> T {
        read(locked(&self.store).store())
    }

    /// Writes what changed now.
    pub(crate) fn save(&self) {
        self.save_pending.store(false, Ordering::SeqCst);
        if let Err(error) = locked(&self.store).save() {
            log::error!("what Go To learned could not be written: {error}");
        }
    }

    /// Settings, Privacy, Forget What Go To Has Learned: everything learned goes, written at once.
    pub(crate) fn forget_all(&self) {
        locked(&self.store).change(|store| store.forget_all());
        self.save();
    }

    /// An account signed out: its places go, the rest of what was learned stays.
    pub(crate) fn forget_account(&self, account: &str) {
        locked(&self.members).clear();
        self.members_version.fetch_add(1, Ordering::SeqCst);
        locked(&self.store).change(|store| store.retain(|id| !vox_core::palette::belongs_to(id, account)));
        self.save();
    }

    fn remember_members(&self, account: &str, token: &str, participants: &[talk_api::participants::Participant], own_user: &str) {
        locked(&self.members).remember(account, token, participants, own_user);
        self.members_version.fetch_add(1, Ordering::SeqCst);
    }
}

#[uniffi::export]
impl Account {
    /// A Go To of its own, for one window's card or the sidebar's search; what it learns is the app's, shared.
    pub fn palette(self: Arc<Self>) -> Arc<Palette> {
        Arc::new(Palette { account: self, state: Mutex::new(State::default()) })
    }

    /// A conversation was opened, from anywhere (the list, a notification, Go To): its use counts, as on Linux.
    pub fn palette_used(&self, token: String) {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.palette_used(token),
        };
        let Some(session) = self.driver.session() else { return };
        let id = conversation_id(&session.account.key(), &token);
        self.palette.change(|store| store.used(&id, SystemTime::now()));
    }

    /// Forget What Go To Has Learned: everything learned goes, written at once.
    pub fn palette_forget_all(&self) {
        self.palette.change(Store::forget_all);
        self.palette.save();
    }

    /// Writes what Go To learned now (the app quits).
    pub fn palette_save(&self) {
        self.palette.save();
    }
}

/// What a palette searches while it shows, gathered as it opens.
struct Opened {
    account: String,
    places: Arc<Vec<Candidate>>,
    users: Arc<HashSet<String>>,
    commands: Vec<Candidate>,
    /// The commands that wait (the lobby), by entry id: rows that say why and are not selected.
    held: HashSet<String>,
    /// The primary account's conversations, by token.
    conversations: HashMap<String, Conversation>,
    /// The other accounts' conversations, by the name Swift knows them by (`ConversationKey::id`, `crate::app`).
    others: HashMap<String, Conversation>,
    /// Every account's conversations' rows as the sidebar has them, by Swift's names, for their pictures, counts and
    /// marks.
    rows: HashMap<String, ConversationRow>,
    /// The open conversation, left out of what shows before anything is typed.
    open: Option<String>,
    now: SystemTime,
}

impl Opened {
    /// A conversation by the name Swift knows it by (`crate::app`): the primary's by its token, another's with its key.
    fn conversation_named(&self, named: &str) -> Option<&Conversation> {
        self.conversations.get(named).or_else(|| self.others.get(named))
    }

    /// Account `account`'s conversations.
    fn conversations_of<'a>(&'a self, account: &'a str) -> Box<dyn Iterator<Item = &'a Conversation> + 'a> {
        if account == self.account {
            return Box::new(self.conversations.values());
        }
        Box::new(self.others.iter().filter(move |(named, _)| vox_core::store::ConversationKey::from_id(named).is_some_and(|key| key.account.as_str() == account)).map(|(_, conversation)| conversation))
    }

    fn conversation(&self, id: &str) -> Option<&Conversation> {
        match Target::parse(id)? {
            Target::Conversation { account, token } if account == self.account => self.conversations.get(&token),
            Target::Conversation { account, token } => self.others.get(&format!("{token} {account}")),
            _ => None,
        }
    }

    /// The name Swift knows a conversation's entry by: its token for the primary's, the token and the account's key
    /// for another's (`crate::app`).
    fn named(&self, id: &str) -> Option<String> {
        match Target::parse(id)? {
            Target::Conversation { account, token } if account == self.account => Some(token),
            Target::Conversation { account, token } => Some(format!("{token} {account}")),
            _ => None,
        }
    }
}

/// The places as last folded, with what they were folded from.
struct FoldedPlaces {
    /// Each account's list, in the accounts' order.
    lists: Vec<Arc<vox_core::conversations::ConversationList>>,
    members: u64,
    /// The accounts and their labels, in the same order.
    accounts: Vec<(String, String)>,
    candidates: Arc<Vec<Candidate>>,
    users: Arc<HashSet<String>>,
}

/// Message mode's server pages for the text typed: each account's (SPEC.md, "More than one account").
#[derive(Default)]
struct Paging {
    /// Each account asked, by its key: the cursor of its next page and whether it has one. Empty until the first ask.
    pages: Vec<(String, Option<String>, bool)>,
    /// The messages shown, local and the server's: each once.
    shown: HashSet<(String, i64)>,
    /// The messages shown, by their rows' ids, for their actions.
    found: HashMap<String, Found>,
}

#[derive(Default)]
struct State {
    opened: Option<Opened>,
    folded: Option<FoldedPlaces>,
    results: Results,
    generation: u64,
    paging: Paging,
}

/// One Go To: a window's card, or the sidebar's search (module docs).
#[derive(uniffi::Object)]
pub struct Palette {
    account: Arc<Account>,
    state: Mutex<State>,
}

impl Palette {
    fn row_for(&self, opened: &Opened, hit: &Hit) -> PaletteRow {
        let entry = &hit.entry;
        let why = sources::why_line(hit);
        let target = Target::parse(&entry.id);
        let conversation = opened.conversation(&entry.id);
        let kind = match (&target, entry.kind) {
            (Some(Target::Person { .. }), _) => PaletteRowKind::Person,
            (_, Kind::Place) => PaletteRowKind::Conversation,
            (_, Kind::Command) => PaletteRowKind::Command,
            (_, Kind::Setting) => PaletteRowKind::Setting,
        };
        let detail = why.or_else(|| entry.detail.clone());
        let label = kind_label(&entry.id, entry.kind);
        let row = conversation.and(opened.named(&entry.id)).and_then(|named| opened.rows.get(&named).cloned());
        let presence = match (&target, &row) {
            (Some(Target::Person { account, user }), _) => vox_core::statuses::dot(locked(&self.account.palette.members).status_of(account, user)).map(Into::into),
            (_, Some(row)) => row.presence,
            _ => None,
        };
        let mut spoken = vec![entry.title.clone()];
        spoken.extend(presence.map(|presence| vox_core::statuses::Colour::from(presence).words().to_string()));
        spoken.push(label.clone());
        spoken.extend(detail.clone());
        if let Some(conversation) = conversation {
            if conversation.unread_messages > 0 {
                spoken.push(vox_core::conversations::unread_words(conversation.unread_messages, conversation.unread_mention));
            }
            if conversation.is_archived {
                // Translators: said for an archived conversation in Go To's list.
                spoken.push(tr("Archived").to_string());
            }
        }
        if let Some(key) = &entry.shortcut {
            spoken.push(key_in_words(key.clone()));
        }
        let user = match (&target, conversation) {
            (Some(Target::Person { user, .. }), _) => Some(user.clone()),
            (_, Some(conversation)) if conversation.kind == ConversationType::OneToOne => Some(conversation.name.clone()),
            _ => None,
        };
        PaletteRow {
            id: entry.id.clone(),
            kind,
            title: entry.title.clone(),
            marks: marks(&entry.title, hit.highlights()),
            detail,
            kind_label: label,
            shortcut: entry.shortcut.clone(),
            spoken: spoken.join(", "),
            destructive: entry.destructive,
            selectable: !opened.held.contains(&entry.id),
            conversation: row,
            user,
            presence,
            message_id: None,
            excerpt: None,
            excerpt_marks: Vec::new(),
            timestamp: 0,
            thread: None,
            action: None,
            link: None,
            account: match target {
                Some(Target::Person { account, .. } | Target::Conversation { account, .. }) => Some(account),
                _ => None,
            },
        }
    }

    /// A message found's actions (`messages::actions`): Show in Conversation, and Reply Privately where its
    /// conversation's message menu offers it, under a heading with the reply bar's line for it ("Ben: Lunch?"),
    /// whose picture is its author's (`detail`). A message of another account's conversation is weighed with that
    /// account's session.
    fn message_actions(&self, opened: Option<&Opened>, row: &PaletteRow, found: &Found) -> Vec<PaletteRow> {
        let (account, _) = self.owner(&found.token);
        let session = self.account_of(&account).and_then(|account| account.driver.session());
        let here = opened
            .and_then(|opened| opened.conversation_named(&found.token))
            .zip(session.as_ref())
            .map(|(conversation, session)| vox_core::allowed::Here::of(conversation, &session.capabilities(conversation)));
        let own_user = session.as_ref().map(|session| session.account.user_id.clone()).unwrap_or_default();
        let actions = messages::actions(found, here.as_ref(), &own_user);
        let title = vox_core::drafts::reply_label(&found.author, &found.excerpt);
        let mut heading = PaletteRow::words(PaletteRowKind::Heading, title.clone(), false);
        heading.spoken = fill(tr_n("Actions for {name}, {count} action", "Actions for {name}, {count} actions", actions.len() as u64), &[("name", &title), ("count", &actions.len())]);
        heading.id = row.id.clone();
        heading.detail = Some(found.author.clone());
        heading.message_id = Some(found.message_id);
        heading.user = found.author_id.clone();
        heading.account = row.account.clone();
        let mut rows = vec![heading];
        for action in actions {
            let title = match action {
                // Translators: Go To's actions on a message found (→ or Tab): open its conversation at it.
                FoundAction::Show => tr("Show in Conversation").to_string(),
                FoundAction::ReplyPrivately => tr("Reply Privately").to_string(),
            };
            rows.push(PaletteRow {
                id: row.id.clone(),
                conversation: row.conversation.clone(),
                message_id: Some(found.message_id),
                link: found.link.clone(),
                action: Some(action.into()),
                account: row.account.clone(),
                ..PaletteRow::words(PaletteRowKind::Action, title, true)
            });
        }
        rows
    }

    /// A message found as a row; its token is the name Swift knows its conversation by (`crate::app`).
    fn message_row(&self, opened: Option<&Opened>, found: &Found) -> PaletteRow {
        let name = opened
            .and_then(|opened| opened.conversation_named(&found.token))
            .map(|conversation| conversation.display_name.clone())
            .unwrap_or_default();
        // Translators: on a message found by Go To's message mode, after its author and time: it is a thread's.
        let thread = found.thread_id.map(|_| tr("In a thread").to_string());
        let spoken = [name.clone(), found.author.clone(), thread.clone().unwrap_or_default(), found.excerpt.clone()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        PaletteRow {
            id: format!("message:{}:{}", found.token, found.message_id),
            detail: Some(found.author.clone()).filter(|author| !author.is_empty()),
            spoken,
            conversation: opened.and_then(|opened| opened.rows.get(&found.token).cloned()),
            message_id: Some(found.message_id),
            excerpt: Some(found.excerpt.clone()),
            excerpt_marks: byte_marks(&found.excerpt, &found.marks),
            timestamp: found.timestamp,
            thread,
            link: found.link.clone(),
            account: Some(self.owner(&found.token).0),
            ..PaletteRow::words(PaletteRowKind::Message, name, true)
        }
    }

    /// Every account signed in, the primary first: its key, its label where there are two or more, and its object.
    pub(crate) fn every_account(&self) -> Vec<(String, String, Arc<Account>)> {
        let app = &self.account.app;
        let primary = self.account.account_key();
        let drivers = app.store.drivers();
        let labels = if drivers.len() > 1 { app.labels() } else { Vec::new() };
        let kept: Vec<String> = app.kept_accounts().into_iter().map(|details| details.key).collect();
        let mut every: Vec<(String, String, Arc<Account>)> = drivers
            .into_iter()
            .filter_map(|(key, _)| {
                let account = if primary.as_ref() == Some(&key) { self.account.clone() } else { app.account(&key)? };
                let label = labels.iter().find(|label| label.key == key.as_str()).map(|label| label.text.clone()).unwrap_or_default();
                Some((key.to_string(), label, account))
            })
            .collect();
        // The primary first, then the accounts' order.
        every.sort_by_key(|(key, ..)| (primary.as_ref().is_none_or(|primary| primary.as_str() != key), kept.iter().position(|each| each == key)));
        every
    }

    /// The account of key `key`.
    fn account_of(&self, key: &str) -> Option<Arc<Account>> {
        if self.account.account_key().is_some_and(|primary| primary.as_str() == key) {
            return Some(self.account.clone());
        }
        self.account.app.account(&vox_core::store::AccountKey::from_kept(key))
    }

    /// The name Swift knows conversation `token` of account `account` by: its token for the primary's, else the
    /// token and the key (`ConversationKey::id`).
    pub(crate) fn named(&self, account: &str, token: &str) -> String {
        if self.account.account_key().is_none_or(|primary| primary.as_str() == account) {
            token.to_string()
        } else {
            vox_core::store::AccountKey::from_kept(account).conversation(token).id()
        }
    }

    /// The account and the token a name Swift gave is of ([`Palette::named`] backwards).
    pub(crate) fn owner(&self, named: &str) -> (String, String) {
        match vox_core::store::ConversationKey::from_id(named) {
            Some(key) => (key.account.to_string(), key.token),
            None => (self.account.account_key().map(|key| key.to_string()).unwrap_or_default(), named.to_string()),
        }
    }

    /// What the commands decide "applies when" by: the account, the open conversation, the status.
    fn context(&self, open: Option<&str>, call: Option<commands::CallContext>) -> Context {
        let driver = &self.account.driver;
        let session = driver.session();
        let has = |feature: &str| session.as_ref().is_some_and(|session| session.talk().has(feature));
        let conversation = open.and_then(|token| driver.conversation(token)).zip(session.as_ref()).map(|(conversation, session)| {
            let mut context = ConversationContext::of(&conversation, &session.capabilities(&conversation));
            context.has_scheduled = true;
            context.has_breakout_rooms = driver.key(&conversation.token).and_then(|key| driver.here(&key)).is_some_and(|here| here.breakout_rooms);
            context
        });
        let status = driver.own_status().map(|status| {
            match status {
                StatusType::Online => "online",
                StatusType::Away => "away",
                StatusType::Busy => "busy",
                StatusType::Dnd => "dnd",
                StatusType::Invisible => "invisible",
                StatusType::Offline => "offline",
                StatusType::Other => "",
            }
            .to_string()
        });
        Context { signed_in: session.is_some(), open_conversations_listed: has("listable-rooms"), conversation, call, status }
    }
}

/// The places in the order a first run shows them, the open conversation left out: the unread first, then the
/// latest activity, archived conversations after the rest; people seen without a one-to-one last.
fn initial_order(opened: &Opened) -> Vec<Candidate> {
    let mut places: Vec<(&Candidate, Option<&Conversation>)> = opened
        .places
        .iter()
        .map(|candidate| (candidate, opened.conversation(candidate.id())))
        .filter(|(_, conversation)| conversation.is_none_or(|conversation| Some(&conversation.token) != opened.open.as_ref()))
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

#[uniffi::export]
impl Palette {
    /// Gathers what it searches, as it opens: the places (folded again only when the list or the members changed),
    /// the commands that apply in `context` and that the app runs, and the clock, so the order holds still while it
    /// shows. Nothing while signed out.
    pub fn open(&self, context: PaletteContext) {
        let driver = &self.account.driver;
        let Some(session) = driver.session() else {
            locked(&self.state).opened = None;
            return;
        };
        let account = session.account.key();
        let list = driver.list();
        // Every account's places (SPEC.md, "More than one account"), the primary's first, each with its label on its
        // second line where there are two or more.
        let app = self.account.app.clone();
        let accounts: Vec<(vox_core::store::AccountKey, vox_core::driver::AccountDriver)> = app.store.drivers();
        let labels = app.labels();
        let several = accounts.len() > 1;
        let named: Vec<(String, String)> = accounts
            .iter()
            .map(|(key, _)| (key.to_string(), if several { labels.iter().find(|label| label.key == key.as_str()).map(|label| label.text.clone()).unwrap_or_default() } else { String::new() }))
            .collect();
        // A federated pair is one place, its shown copy (`store::pairs`).
        let lists: Vec<Arc<vox_core::conversations::ConversationList>> = accounts.iter().map(|(key, each)| app.store.shown_list(key).unwrap_or_else(|| each.list())).collect();
        let members_version = self.account.palette.members_version.load(Ordering::SeqCst);
        let mut state = locked(&self.state);
        let fresh = state.folded.as_ref().is_some_and(|folded| {
            folded.lists.len() == lists.len() && folded.lists.iter().zip(&lists).all(|(held, now)| Arc::ptr_eq(held, now)) && folded.members == members_version && folded.accounts == named
        });
        if !fresh {
            let members = locked(&self.account.palette.members);
            let (mut candidates, mut users) = (Vec::new(), HashSet::new());
            for ((key, each), ((_, label), each_list)) in accounts.iter().zip(named.iter().zip(&lists)) {
                let own = each.session().map(|session| session.account.user_id).unwrap_or_default();
                let places = sources::places(key.as_str(), each_list.all(), &own, &members);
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
            }
            state.folded = Some(FoldedPlaces { lists: lists.clone(), members: members_version, accounts: named, candidates: Arc::new(candidates), users: Arc::new(users) });
        }
        let folded = state.folded.as_ref().expect("folded above");
        let (places, users) = (folded.candidates.clone(), folded.users.clone());
        let runs: HashSet<&str> = context.commands.iter().map(String::as_str).collect();
        let core_context = self.context(context.open.as_deref(), context.call.map(Into::into));
        // What waits (the lobby) shows with why as its line, and is not selected (`row_for`).
        let commands: Vec<Candidate> = commands::offered(&commands::registry(Platform::Mac), &core_context)
            .into_iter()
            .filter(|entry| runs.contains(entry.id.trim_start_matches("cmd:")))
            .map(Candidate::new)
            .collect();
        let held = commands.iter().map(Candidate::id).filter(|id| commands::held(id.trim_start_matches("cmd:"), &core_context).is_some()).map(str::to_string).collect();
        let conversations = list.all().map(|conversation| (conversation.token.clone(), conversation.clone())).collect();
        let mut rows: HashMap<String, ConversationRow> = self.account.rows(list.all()).into_iter().map(|row| (row.token.clone(), row)).collect();
        let mut others = HashMap::new();
        for (key, each) in accounts.iter().filter(|(key, _)| key.as_str() != account) {
            let Some(other) = app.account(key) else { continue };
            let other_list = each.list();
            others.extend(other_list.all().map(|conversation| (key.conversation(&conversation.token).id(), conversation.clone())));
            // Each account names its rows as Swift knows them (`Account::named`).
            rows.extend(other.rows(other_list.all()).into_iter().map(|row| (row.token.clone(), row)));
        }
        state.opened = Some(Opened { account, places, users, commands, held, conversations, others, rows, open: context.open, now: SystemTime::now() });
        state.results = Results::default();
        state.paging = Paging::default();
    }

    /// The rows for `text`: before anything is typed, the places opened last; with `>`, the commands; otherwise the
    /// places, people and commands that match, best first, and "Search messages for" last.
    pub fn query(&self, text: String) -> PaletteResults {
        let mut state = locked(&self.state);
        state.generation += 1;
        let generation = state.generation;
        let Some(opened) = state.opened.as_ref() else {
            return PaletteResults { rows: Vec::new(), generation, ask_server: false };
        };
        let query = Query::parse(&text);
        let hits = {
            let store = locked(&self.account.palette.store);
            let ranker = Ranker::new(store.store(), opened.now);
            if query.is_empty() {
                ranker.initial(&initial_order(opened), INITIAL_ROWS)
            } else if query.commands_only {
                ranker.rank(&query, &opened.commands)
            } else {
                let mut candidates: Vec<Candidate> = Vec::with_capacity(opened.places.len() + opened.commands.len());
                candidates.extend(opened.places.iter().cloned());
                candidates.extend(opened.commands.iter().cloned());
                ranker.rank(&query, &candidates)
            }
        };
        let mut rows: Vec<PaletteRow> = hits.iter().map(|hit| self.row_for(opened, hit)).collect();
        if !query.is_empty() && !query.commands_only {
            let term = text.trim().to_string();
            let mut row = PaletteRow::words(PaletteRowKind::SearchMessages, search_messages_title(&term), true);
            row.shortcut = commands::definition("search-messages").and_then(|definition| definition.mac).map(str::to_string);
            if let Some(key) = &row.shortcut {
                row.spoken = format!("{}, {}", row.title, key_in_words(key.clone()));
            }
            rows.push(row);
        }
        let ask_server = !query.commands_only && query.pattern.key().chars().filter(|character| !character.is_whitespace()).count() >= 2;
        state.results = Results::new(hits, generation);
        PaletteResults { rows, generation, ask_server }
    }

    /// The server's people for `text`, those not shown yet, to put below the local rows (above "Search messages
    /// for"): every account's server's at once, each found person with its account's label; none when a newer text
    /// was typed since `generation`.
    pub async fn server_people(&self, text: String, generation: u64, cancel: Arc<Cancel>) -> Result<Vec<PaletteRow>, BridgeError> {
        let asked: Vec<(String, String, String, talk_api::Client)> = self
            .every_account()
            .into_iter()
            .filter_map(|(key, label, account)| account.driver.session().map(|session| (key, label, session.account.user_id.clone(), session.client.clone())))
            .collect();
        if asked.is_empty() {
            return Ok(Vec::new());
        }
        let own: HashSet<String> = asked.iter().map(|(key, _, user, _)| vox_core::palette::person_id(key, user)).collect();
        let term = text.trim().to_string();
        let answers = cancellable(Some(cancel), async move {
            let mut asking = tokio::task::JoinSet::new();
            for (index, (key, label, _, client)) in asked.into_iter().enumerate() {
                let term = term.clone();
                asking.spawn(async move { (index, key, label, client.people_search(&term, "", &[ParticipantSource::Users], SERVER_PEOPLE).await) });
            }
            let mut answers = Vec::new();
            while let Some(answer) = asking.join_next().await {
                answers.extend(answer.ok());
            }
            answers.sort_by_key(|(index, ..)| *index);
            Ok(answers)
        })
        .await?;
        let mut found_by: Vec<(String, String, Vec<vox_core::people::Person>)> = Vec::new();
        for (_, key, label, result) in answers {
            match result {
                Ok(found) => {
                    let found: Vec<vox_core::people::Person> = found.into_iter().filter_map(vox_core::people::Person::from_suggestion).collect();
                    locked(&self.account.palette.members).found(&key, &found);
                    found_by.push((key, label, found));
                }
                Err(error) => log::warn!("searching an account's people failed: {error}"),
            }
        }
        let mut state = locked(&self.state);
        if state.generation != generation {
            return Ok(Vec::new());
        }
        let State { opened, results, .. } = &mut *state;
        let Some(opened) = opened.as_ref() else { return Ok(Vec::new()) };
        let pattern = Query::parse(&text).pattern;
        let mut shown = (*opened.users).clone();
        shown.extend(own);
        let mut late: Vec<Hit> = Vec::new();
        for (key, label, found) in &found_by {
            late.extend(sources::server_people(key, found, &shown).into_iter().map(|mut entry| {
                if !label.is_empty() {
                    entry.detail = Some(match entry.detail.take() {
                        Some(detail) => vox_core::accounts::label_and_time(label, &detail),
                        None => label.clone(),
                    });
                }
                let candidate = Candidate::new(entry);
                let matched = pattern.matches(&candidate);
                Hit { entry: candidate.entry.clone(), matched, learned: false }
            }));
        }
        let added = results.append(late);
        Ok(added.iter().map(|hit| self.row_for(opened, hit)).collect())
    }

    /// Message mode's rows for `text` at once: the messages `open` holds (the window's open conversation) that
    /// match, then every account's cached messages (each account's offline index), narrowed by `filter`; or what to
    /// type first; and whether the servers are to be asked. Another account's are named as Swift knows them.
    pub fn messages(&self, text: String, filter: MessageFilter, open: Option<Arc<OpenConversation>>, connected: bool) -> MessagePage {
        let mut state = locked(&self.state);
        state.generation += 1;
        let generation = state.generation;
        state.paging = Paging::default();
        let enough = messages::enough(&text);
        let mut rows = Vec::new();
        if enough {
            let (only_in, author) = match &filter {
                MessageFilter::Everywhere => (None, None),
                MessageFilter::In { token, .. } => (Some(self.owner(token)), None),
                MessageFilter::From { user, .. } => (None, Some(user.as_str())),
            };
            let mut found_here: Vec<messages::Found> = Vec::new();
            if let Some(open) = open {
                let account = open.inner.account.account_key().map(|key| key.to_string()).unwrap_or_default();
                if only_in.as_ref().is_none_or(|(only_account, only)| *only_account == account && *only == open.inner.token) {
                    let held: Vec<talk_api::chat::Message> = open.held_messages();
                    found_here.extend(messages::local(&text, &open.inner.token, held.iter(), author).into_iter().map(|mut found| {
                        found.token = self.named(&account, &found.token);
                        found
                    }));
                }
            }
            // Then the cached messages of every conversation of every account, from each account's offline index
            // (docs/store.md, 6.5): never a sensitive conversation's, nor one no longer in the list.
            for (key, _, account) in self.every_account() {
                if only_in.as_ref().is_some_and(|(only_account, _)| *only_account != key) {
                    continue;
                }
                let list = account.driver.list();
                let cached = self.account.files.search_cached(&key, &text, messages::LOCAL_LIMIT * 4);
                let hidden = |token: &str| list.get(token).is_none_or(|conversation| conversation.is_sensitive);
                let shown: HashSet<(String, i64)> = found_here.iter().map(messages::Found::key).collect();
                let only = only_in.as_ref().map(|(_, token)| token.as_str());
                found_here.extend(messages::cached(&text, cached, only, author, hidden, &shown).into_iter().map(|mut found| {
                    found.token = self.named(&key, &found.token);
                    found
                }));
            }
            for found in found_here {
                if !state.paging.shown.insert(found.key()) {
                    continue;
                }
                let row = self.message_row(state.opened.as_ref(), &found);
                state.paging.found.insert(row.id.clone(), found);
                rows.push(row);
            }
        }
        let note = if !enough {
            // Translators: Go To's message mode before two letters are typed.
            Some(PaletteRow::words(PaletteRowKind::Note, tr("Type two letters to search").to_string(), false))
        } else if !connected {
            // Translators: Go To's message mode while the server cannot be reached: the messages the app has loaded
            // are searched, the server's are not.
            Some(PaletteRow::words(PaletteRowKind::Note, tr("Not connected: only messages already loaded are searched").to_string(), false))
        } else {
            None
        };
        MessagePage { rows, generation, ask_server: enough && connected, note }
    }

    /// The servers' next pages of messages for `text`, those not shown yet: every connected account's server at
    /// once (the one `filter` names alone), each with its next page; with `ask_server` while any has another. None
    /// when a newer text was typed since `generation`. A note says when nothing at all was found.
    pub async fn more_messages(&self, text: String, filter: MessageFilter, generation: u64, cancel: Arc<Cancel>) -> Result<MessagePage, BridgeError> {
        let empty = MessagePage { rows: Vec::new(), generation, ask_server: false, note: None };
        let (only_in, author) = match &filter {
            MessageFilter::Everywhere => (None, None),
            MessageFilter::In { token, .. } => (Some(self.owner(token)), None),
            MessageFilter::From { user, .. } => (None, Some(user.clone())),
        };
        let accounts = self.every_account();
        let (asked, nothing_yet) = {
            let mut state = locked(&self.state);
            if state.paging.pages.is_empty() {
                state.paging.pages = accounts
                    .iter()
                    .filter(|(key, ..)| only_in.as_ref().is_none_or(|(only_account, _)| only_account == key))
                    .map(|(key, ..)| (key.clone(), None, true))
                    .collect();
            }
            let asked: Vec<(String, talk_api::Client, Option<String>)> = state
                .paging
                .pages
                .iter()
                .filter(|(_, _, has_more)| *has_more)
                .filter_map(|(key, cursor, _)| {
                    let session = accounts.iter().find(|(each, ..)| each == key)?.2.driver.session()?;
                    Some((key.clone(), session.client.clone(), cursor.clone()))
                })
                .collect();
            (asked, state.paging.shown.is_empty())
        };
        if asked.is_empty() {
            return Ok(empty);
        }
        let term = text.trim().to_string();
        let only_token = only_in.map(|(_, token)| token);
        let answers = cancellable(Some(cancel), async move {
            let mut asking = tokio::task::JoinSet::new();
            for (index, (key, client, cursor)) in asked.into_iter().enumerate() {
                let (term, only_token, author) = (term.clone(), only_token.clone(), author.clone());
                asking.spawn(async move {
                    let mut query = MessageSearch::new(&term);
                    query.limit = messages::PAGE;
                    query.cursor = cursor;
                    query.conversation = only_token.as_deref();
                    query.person = author.as_deref();
                    (index, key, client.search_messages(&query).await)
                });
            }
            let mut answers = Vec::new();
            while let Some(answer) = asking.join_next().await {
                answers.extend(answer.ok());
            }
            answers.sort_by_key(|(index, ..)| *index);
            Ok(answers)
        })
        .await?;
        let mut state = locked(&self.state);
        if state.generation != generation {
            return Ok(empty);
        }
        let (mut found, mut failed) = (Vec::new(), 0);
        let asked_count = answers.len();
        for (_, key, result) in answers {
            let Some(index) = state.paging.pages.iter().position(|(each, ..)| *each == key) else { continue };
            let page = match result {
                Ok(page) => page,
                Err(error) => {
                    log::error!("searching an account's messages failed: {error}");
                    state.paging.pages[index].2 = false;
                    failed += 1;
                    continue;
                }
            };
            state.paging.pages[index].1 = page.cursor;
            state.paging.pages[index].2 = page.has_more;
            let list = accounts.iter().find(|(each, ..)| *each == key).map(|(.., account)| account.driver.list());
            for hit in page.hits {
                let name = list.as_ref().and_then(|list| list.get(&hit.token)).map(|conversation| conversation.display_name.clone());
                let mut one = messages::from_server(&text, hit, name.as_deref());
                one.token = self.named(&key, &one.token);
                found.push(one);
            }
        }
        let has_more = state.paging.pages.iter().any(|(_, _, has_more)| *has_more);
        let added = messages::new_ones(found, &mut state.paging.shown);
        let rows: Vec<PaletteRow> = added.iter().map(|found| self.message_row(state.opened.as_ref(), found)).collect();
        for (row, found) in rows.iter().zip(added) {
            state.paging.found.insert(row.id.clone(), found);
        }
        let note = if failed == asked_count && nothing_yet {
            // Translators: Go To's message mode when the server did not answer the search.
            Some(PaletteRow::words(PaletteRowKind::Note, tr("The server could not search messages").to_string(), false))
        } else {
            // Translators: Go To's message mode when neither the loaded messages nor the server's hold the words typed.
            state.paging.shown.is_empty().then(|| PaletteRow::words(PaletteRowKind::Note, tr("No messages found").to_string(), false))
        };
        Ok(MessagePage { rows, generation, ask_server: has_more, note })
    }

    /// A row was picked for the text typed: its use counts and the text learns it. A conversation's use is counted
    /// where it opens ([`Account::palette_used`]), so only the text is learned for it here.
    pub fn picked(&self, id: String, text: String) {
        let key = Query::parse(&text).key();
        let now = SystemTime::now();
        match Target::parse(&id) {
            Some(Target::Conversation { .. }) => self.account.palette.change(|store| store.learn(&id, &key, now)),
            Some(_) => self.account.palette.change(|store| store.picked(&id, &key, now)),
            None => {}
        }
    }

    /// ⌘⌫ on a row of the empty list: what was learned about it goes.
    pub fn forget(&self, id: String) {
        self.account.palette.change(|store| store.forget(&id));
    }

    /// A row's actions (→ or Tab), under a heading with its name: a conversation's, or a person's for a one-to-one
    /// and someone without one; none for commands.
    pub fn actions(&self, row: PaletteRow) -> Vec<PaletteRow> {
        let state = locked(&self.state);
        if row.kind == PaletteRowKind::Message {
            return state.paging.found.get(&row.id).map(|found| self.message_actions(state.opened.as_ref(), &row, found)).unwrap_or_default();
        }
        let Some(opened) = state.opened.as_ref() else { return Vec::new() };
        let conversation = opened.conversation(&row.id);
        let person = row.kind == PaletteRowKind::Person;
        let actions = sources::row_actions(conversation, person);
        if actions.is_empty() {
            return Vec::new();
        }
        let mut heading = PaletteRow::words(PaletteRowKind::Heading, row.title.clone(), false);
        // Translators: what a screen reader hears when a row's actions show in Go To. {name} is the row's.
        heading.spoken = fill(tr_n("Actions for {name}, {count} action", "Actions for {name}, {count} actions", actions.len() as u64), &[("name", &row.title), ("count", &actions.len())]);
        heading.id = row.id.clone();
        heading.conversation = row.conversation.clone();
        heading.user = row.user.clone();
        heading.account = row.account.clone();
        let mut rows = vec![heading];
        for action in actions {
            let title = action_title(action, &row.title);
            rows.push(PaletteRow {
                id: row.id.clone(),
                conversation: row.conversation.clone(),
                user: row.user.clone(),
                action: Some(action.into()),
                account: row.account.clone(),
                ..PaletteRow::words(PaletteRowKind::Action, title, true)
            });
        }
        rows
    }

    /// Reply Privately's start on a message found (`PaletteAction::ReplyPrivately` on its row's id): the author's
    /// one-to-one is opened or made, and the reply started there, as the message menu's does. None where it is not
    /// a message shown, or its author is not a user.
    pub fn private_reply(&self, id: String) -> Option<crate::timeline::PrivateReplyStart> {
        let reply = locked(&self.state).paging.found.get(&id)?.private_reply()?;
        // The quote names the conversation on its own server: its token, without the account Swift's name adds.
        let from = self.owner(&reply.from).1;
        Some(crate::timeline::PrivateReplyStart { author: reply.author, message_id: reply.message_id, from, label: reply.label })
    }

    /// Conversations with someone of account `account` (the primary where none is given), at once: their one-to-one
    /// and the groups seen with them on that account, most used first, under a heading; the server is asked for the
    /// rest ([`Palette::more_conversations_with`]).
    pub fn conversations_with(&self, user: String, name: String, account: Option<String>) -> Vec<PaletteRow> {
        let state = locked(&self.state);
        let Some(opened) = state.opened.as_ref() else { return Vec::new() };
        let account = account.unwrap_or_else(|| opened.account.clone());
        let mut heading = PaletteRow::words(PaletteRowKind::Heading, action_title(RowAction::ConversationsWith, &name), false);
        heading.user = Some(user.clone());
        heading.account = Some(account.clone());
        let members = locked(&self.account.palette.members);
        let found: Vec<&Conversation> = sources::conversations_with(&account, &user, opened.conversations_of(&account), &members);
        drop(members);
        let mut rows = vec![heading];
        rows.extend(self.conversation_rows(opened, &account, found));
        rows
    }

    /// The groups of account `account` (the primary where none is given) whose members were not seen yet, asked for
    /// theirs (30 at most, the most recently active); those holding `user`, as rows. The members found are
    /// remembered, for two names finding a group too.
    pub async fn more_conversations_with(&self, user: String, account: Option<String>, cancel: Arc<Cancel>) -> Result<Vec<PaletteRow>, BridgeError> {
        let account = account.or_else(|| self.account.account_key().map(|key| key.to_string())).unwrap_or_default();
        let Some(session) = self.account_of(&account).and_then(|each| each.driver.session()) else { return Ok(Vec::new()) };
        let tokens: Vec<String> = {
            let state = locked(&self.state);
            let Some(opened) = state.opened.as_ref() else { return Ok(Vec::new()) };
            let members = locked(&self.account.palette.members);
            sources::members_unseen(&account, opened.conversations_of(&account), &members, MEMBERS_ASKED).into_iter().map(|conversation| conversation.token.clone()).collect()
        };
        let client = session.client.clone();
        let answers = cancellable(Some(cancel), async move {
            let mut asked = tokio::task::JoinSet::new();
            for token in tokens {
                let client = client.clone();
                asked.spawn(async move { (client.participants(&token, false).await, token) });
            }
            let mut answers = Vec::new();
            while let Some(answer) = asked.join_next().await {
                if let Ok((Ok(participants), token)) = answer {
                    answers.push((token, participants));
                }
            }
            Ok(answers)
        })
        .await?;
        let own_user = session.account.user_id.clone();
        let mut holding = Vec::new();
        for (token, participants) in &answers {
            self.account.palette.remember_members(&account, token, participants, &own_user);
            if participants.iter().any(|participant| participant.actor_type == "users" && participant.actor_id == user) {
                holding.push(self.named(&account, token));
            }
        }
        let state = locked(&self.state);
        let Some(opened) = state.opened.as_ref() else { return Ok(Vec::new()) };
        let found: Vec<&Conversation> = holding.iter().filter_map(|named| opened.conversation_named(named)).collect();
        Ok(self.conversation_rows(opened, &account, found))
    }
}

impl Palette {
    /// Conversations of account `account` as rows, the most used first, then the latest activity.
    fn conversation_rows(&self, opened: &Opened, account: &str, mut found: Vec<&Conversation>) -> Vec<PaletteRow> {
        let store = locked(&self.account.palette.store);
        let frecency = |conversation: &Conversation| store.store().frecency(&conversation_id(account, &conversation.token), opened.now);
        found.sort_by(|left, right| frecency(right).total_cmp(&frecency(left)).then(right.last_activity.cmp(&left.last_activity)));
        drop(store);
        found
            .into_iter()
            .map(|conversation| {
                let entry = sources::conversation_entry(account, conversation, &[]);
                let hit = Hit { entry: Arc::new(entry), matched: None, learned: false };
                self.row_for(opened, &hit)
            })
            .collect()
    }
}

impl OpenConversation {
    /// The messages the timeline holds now: what message mode finds at once.
    pub(crate) fn held_messages(&self) -> Vec<talk_api::chat::Message> {
        let shown = locked(&self.inner.shown);
        vox_core::rows::held_messages(&shown.items).cloned().collect()
    }
}

#[cfg(test)]
#[allow(clippy::single_range_in_vec_init)]
mod tests {
    use super::*;

    #[test]
    fn marks_are_utf16_for_attributed_strings() {
        // "Ærø 👋 dag": the emoji is two UTF-16 units, so "dag" starts at 6, not 5.
        let title = "Ærø 👋 dag";
        assert_eq!(marks(title, &[0..2, 6..9]), [MarkRange { start: 0, length: 2 }, MarkRange { start: 7, length: 3 }]);
        assert_eq!(byte_marks("café budget", &[6..12]), [MarkRange { start: 5, length: 6 }]);
        assert!(byte_marks("abc", &[2..9]).is_empty(), "a range past the text is dropped");
    }

    #[test]
    fn keys_are_said_in_words() {
        assert_eq!(key_in_words("⇧⌘U".into()), "Shift Command U");
        assert_eq!(key_in_words("⌥⌘F".into()), "Option Command F");
        assert_eq!(key_in_words("⌘,".into()), "Command Comma");
        assert_eq!(key_in_words("⌃1".into()), "Control 1");
    }

    #[test]
    fn the_macs_commands_come_from_the_table() {
        let table = palette_commands();
        let named = |name: &str| table.iter().find(|command| command.name == name).cloned();
        assert!(named("keyboard-shortcuts").is_none(), "Linux's only");
        let unread = named("mark-unread").unwrap();
        assert_eq!((unread.title.as_str(), unread.key.as_deref(), unread.group.as_deref()), ("Mark as Unread", Some("⇧⌘U"), Some("read")));
        assert_eq!(named("preferences").unwrap().title, "Settings…");
        assert!(named("leave-conversation").unwrap().destructive);
        assert_eq!(named("raise-hand").unwrap().key.as_deref(), Some("⇧⌘Y"));
        assert_eq!(named("search-messages").unwrap().key.as_deref(), Some("⇧⌘K"));
        let chat = named("show-chat").unwrap();
        assert_eq!((chat.key.as_deref(), chat.group.as_deref()), (Some("⇧⌘C"), Some("chat")), "the call window's Chat inspector");
    }

    #[test]
    fn the_chat_inspector_decides_show_or_hide_chat() {
        let call = |chat_shown| PaletteCall { muted: false, camera_on: false, hand_raised: false, can_share_screen: true, speaker_view: false, moderator: false, chat_shown };
        assert!(commands::CallContext::from(call(true)).chat_shown);
        assert!(!commands::CallContext::from(call(false)).chat_shown);
    }

    #[test]
    fn words_for_the_rows_that_are_not_entries() {
        assert_eq!(palette_searching_row().title, "Searching the server…");
        assert!(!palette_searching_row().selectable);
        assert_eq!(palette_filter_chip(MessageFilter::In { token: "t".into(), name: "Design".into() }).as_deref(), Some("In: Design"));
        assert_eq!(palette_filter_chip(MessageFilter::Everywhere), None);
        assert_eq!(palette_more_results(1), "1 more result");
        assert_eq!(palette_placeholder(true), "Search messages");
    }
}
