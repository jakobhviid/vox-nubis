//! The open conversation's timeline on the Mac (ROADMAP.md, M3, step 5): the core's `ConversationDriver` with its
//! rows, shaped for an `NSTableView` data source that applies diffs.
//!
//! **The logic stays in the core, shared with Linux:** the driver runs the conversation (waiting, the outbox, edits,
//! reactions, typing, pages); `vox_core::rows` lays a snapshot out as keyed rows and turns one layout into the next
//! (`rows::changes`); `vox_core::labels` words each row for VoiceOver; `timeline::ReadMarker` keeps what was seen and
//! told. The bridge keeps the rows Swift shows, each with an identity that lasts while its row is kept or changed in
//! place, and tells Swift each change as removals (old places), insertions and changes in place (new places, with
//! their rows), so the table applies exactly that and keeps its place, its selection and an open menu.
//!
//! **Events in order.** Everything the driver tells comes to [`TimelineListener::event`] on the bridge's runtime, in
//! the driver's order; Swift yields each into one `AsyncStream` read on the main actor, so a change never overtakes the
//! one before it.

use talk_api::IntentTicket;
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use talk_api::chat::{Message, Parent};
use talk_api::rich::{FileRef, MentionKind, Segment};
use vox_core::conversation::{Command, ConversationDriver, ConversationEvent, ConversationPlatform, Opening, Snapshot};
use vox_core::driver::{AccountDriver, Session};
use vox_core::links::PreviewState;
use vox_core::pins::Pins;
use vox_core::rows::{self, held_messages, Item, Row, RowKind};
use vox_core::timeline::{Gap, GapEdge, Outgoing, OutgoingContent, OutgoingState, ReadMarker};

use crate::account::Account;
use crate::conversations::PictureData;
use crate::{cancellable, runtime, BridgeError};

/// How long Quit waits for an open conversation to leave and write its cache (`Conversation::close_for_quit`), as long
/// as Linux's Quit does.
const QUIT_DEADLINE: Duration = Duration::from_secs(2);

/// What the platform answers while the bridge lays rows out: the day a time falls on, and the time as the person
/// reads it. Called on the bridge's runtime; neither may call back into the bridge.
#[uniffi::export(with_foreign)]
pub trait TimelineListener: Send + Sync {
    /// Something changed: apply it on the main actor, in order.
    fn event(&self, event: TimelineEvent);
    /// The calendar day `timestamp` (seconds since 1970) falls on where the person is, as a number that grows by one
    /// a day (`Calendar.current`).
    fn day(&self, timestamp: i64) -> i32;
    /// `timestamp` as a time of day, as the person's clock shows it ("08:56", "8:56 AM").
    fn clock(&self, timestamp: i64) -> String;
}

/// A file in a message.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FileView {
    /// The file's id on the server, for its preview.
    pub id: String,
    pub name: String,
    /// Where it is in the account's files, to download it.
    pub path: String,
    /// Its page in Nextcloud's web interface.
    pub link: Option<String>,
    pub mimetype: String,
    pub size: Option<u64>,
    /// Shown as a picture or video: the server has a preview of it, or it is a HEIF picture decoded here
    /// (`decoded_here`).
    pub picture: bool,
    /// A HEIF picture without the server's preview (Nextcloud previews HEIC only with an Imagick that reads it), small
    /// enough to fetch: [`Conversation::file_picture`] fetches it whole, and the app's ImageIO draws it.
    pub decoded_here: bool,
    pub video: bool,
    pub width: Option<u32>,
    pub height: Option<u32>,
    /// What it is to the app's player: a video or a sound file plays there (`crate::playing`); none for the rest.
    pub play: Option<crate::playing::PlayKind>,
    /// Whether the Mac's player opens its kind: not WebM, Matroska or Ogg, whose card says so up front
    /// (`crate::playing::plays_elsewhere_words`) and offers Open With.
    pub plays_here: bool,
    /// A voice message's recording (`vox_core::playing::voice_message`): played in its bubble, where its kind plays
    /// here (`plays_here`).
    pub voice: bool,
}

impl FileView {
    pub(crate) fn of(file: &FileRef) -> Self {
        FileView {
            id: file.id.clone(),
            name: file.name.clone(),
            path: file.path.clone(),
            link: file.link.clone(),
            mimetype: file.mimetype.clone(),
            size: file.size,
            picture: shows_as_picture(file),
            decoded_here: decoded_here(file),
            video: file.is_video(),
            width: file.width,
            height: file.height,
            play: vox_core::playing::playable(file).map(Into::into),
            plays_here: crate::playing::plays_here(vox_core::playing::Container::of(file)),
            voice: false,
        }
    }

    /// A file of a message: a voice message's recording is told apart.
    pub(crate) fn in_message(file: &FileRef, message_type: &talk_api::chat::MessageType) -> Self {
        FileView { voice: vox_core::playing::voice_message(message_type, file), ..FileView::of(file) }
    }
}

/// Whether a file shows as a picture or video: the server previews it, or it is a HEIF picture decoded here.
fn shows_as_picture(file: &FileRef) -> bool {
    (file.preview_available && (file.is_image() || file.is_video())) || decoded_here(file)
}

/// A HEIF picture without the server's preview, where the app reads HEIF (its ImageIO, given as it starts).
fn decoded_here(file: &FileRef) -> bool {
    vox_core::pictures::heif_without_preview(file) && crate::settings::reads_heif()
}

/// A piece of a message's text, in order: Markdown text, a mention, or another object by name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TextPart {
    /// Text, Markdown where the message is (`MessageView::markdown`).
    Text { text: String },
    /// A mention, by name; `me`: of the account (or everyone), which shows on a tint in others' messages.
    Mention { name: String, me: bool },
    /// A named object (a deck card, a location); its link, if it has one.
    Object { name: String, link: Option<String> },
}

/// The message a reply answers, as its quote shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReplyView {
    pub id: i64,
    pub author: String,
    /// Its text without Markdown, as one line.
    pub text: String,
    pub deleted: bool,
}

/// A reaction's chip.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReactionView {
    pub emoji: String,
    pub count: u32,
    /// One of them is the account's.
    pub own: bool,
    /// What VoiceOver says for it ("Thumbs up, 2, including you"); who reacted comes on demand
    /// ([`Conversation::who_reacted`]).
    pub label: String,
}

/// A message as a bubble shows it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MessageView {
    pub id: i64,
    pub actor_type: String,
    pub actor_id: String,
    pub author: String,
    pub own: bool,
    /// Under the previous message's name and picture (the same author, a few minutes apart).
    pub grouped: bool,
    pub timestamp: i64,
    pub parts: Vec<TextPart>,
    pub markdown: bool,
    /// Its text as plain text, mentions by name: for Copy and a drag.
    pub plain: String,
    /// One to three emoji alone, shown large without a bubble.
    pub large_emoji: Option<String>,
    pub deleted: bool,
    pub edited: bool,
    pub pinned: bool,
    pub files: Vec<FileView>,
    pub reply: Option<ReplyView>,
    pub reactions: Vec<ReactionView>,
    /// The first link a preview card is asked for ([`Conversation::preview`]).
    pub link: Option<String>,
    /// A poll's name, shown as its card.
    pub poll: Option<String>,
    /// The poll's id, which its card opens.
    pub poll_id: Option<i64>,
    /// The card's line under the question: whether the poll ended (`vox_core::polls::card_line`).
    pub poll_line: Option<String>,
    /// The thread it is in, by id (its first message's), where it is in one: Reply in Thread opens it.
    pub thread_id: Option<i64>,
    /// A reply in a thread: "In thread “Release date”" (`vox_core::threads::in_thread_line`), shown over it where its
    /// thread's first message is not loaded (a message row; not a reply under its summary, nor in the thread pane),
    /// and a click opens the thread.
    pub thread_line: Option<String>,
    pub replyable: bool,
    /// What VoiceOver says for it (Linux's words), its state (sent, read) aside.
    pub label: String,
}

/// A message on its way.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PendingState {
    Queued,
    Sending,
    /// Sent, its arrival not confirmed yet.
    Unconfirmed,
    /// Not sent: why, in words.
    Failed { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PendingView {
    pub reference_id: String,
    /// The text, or a file's caption.
    pub text: String,
    pub file_name: Option<String>,
    pub size: Option<u64>,
    pub state: PendingState,
    /// Edit takes it back into the composer while it has not left.
    pub can_take_back: bool,
    /// Discard is offered: not while its request is on its way.
    pub can_discard: bool,
    pub in_thread: bool,
    pub queued_at: i64,
    /// Its state in words ("Waiting to send", "Not sent: ..."), beside it.
    pub state_text: String,
    /// What VoiceOver says for it ("You: the text. Waiting to send").
    pub label: String,
}

/// A thread's summary under its first message.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThreadView {
    pub root: i64,
    pub title: String,
    pub replies: u32,
    pub last_author: Option<String>,
    pub last_time: Option<i64>,
    pub open: bool,
    /// While open: replies not shown under it, read in the thread pane.
    pub not_shown: u32,
    /// Its first message is the account's: the summary keeps to that side.
    pub own: bool,
    /// Replies held that are new (`vox_core::threads::Seen`): an accent dot and [`ThreadView::unread_line`].
    pub unread: u32,
    /// "2 new replies", where any are new.
    pub unread_line: Option<String>,
    pub label: String,
}

/// A thread whose summary has new replies, for the pill at the timeline's foot and the toolbar's Threads button.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct UnreadThread {
    pub root: i64,
    pub title: String,
    pub replies: u32,
}

/// A system message's line.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SystemLine {
    pub id: i64,
    pub text: String,
    pub timestamp: i64,
}

/// What a row of the timeline shows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum RowContent {
    /// The line before the first unread message from someone else.
    NewMessages,
    /// A day's heading, for the platform to word.
    Day { timestamp: i64 },
    /// One system message, or (`more` not empty) a folded run: `shown` is its most telling event, `more` the rest.
    System { shown: SystemLine, more: Vec<SystemLine>, label: String },
    Message { message: MessageView },
    /// Pictures sent alone one after another, as tiles in one bubble.
    Pictures { messages: Vec<MessageView> },
    Pending { pending: PendingView },
    /// Messages not loaded between two runs: filled as it comes into view ([`Conversation::fill_gap`]).
    Gap { after: i64, before: i64 },
    Thread { thread: ThreadView },
    /// A reply under its open thread's summary.
    ThreadReply { message: MessageView },
    /// The last row: who is typing, there whether or not anyone is.
    Typing,
}

/// A row of the timeline.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TimelineRow {
    /// The row's identity in the table, kept while the row is kept or changed in place.
    pub id: u64,
    /// The core's key (`m<id>`, `d<day>`, ...).
    pub key: String,
    /// The newest message the row reads for the read marker when it is seen (0 for a line between messages): a
    /// thread's summary its first message, its replies being the thread's to see (`ThreadItem::reads`).
    pub newest: i64,
    pub content: RowContent,
}

/// A row at its place in the new list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlacedRow {
    pub index: u32,
    pub row: TimelineRow,
}

/// One change to the table: remove `removed` (places in the old list, applied first), then insert `inserted` (places
/// in the new list, rising), then show `changed` in place (places in the new list).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TimelineChange {
    pub removed: Vec<u32>,
    pub inserted: Vec<PlacedRow>,
    pub changed: Vec<PlacedRow>,
    /// More messages are above the oldest held.
    pub has_older: bool,
    /// One's own messages up to this one are read by everyone (where read status is shared): their marks change in
    /// place.
    pub last_common_read: Option<i64>,
    /// The cached runs of messages, shown while the server's come.
    pub cached: bool,
    /// The answer to a page into a gap: keep the place beside it.
    pub filled_gap: bool,
    /// Messages from others below what the person has seen: the jump button's badge. A thread's folded replies are
    /// not counted: [`TimelineChange::unread_threads`] says them.
    pub unread_below: u32,
    /// The threads with new replies, the newest first (`vox_core::threads::unread_threads`).
    pub unread_threads: Vec<UnreadThread>,
    /// The pill at the timeline's foot while threads have new replies ("New reply in Release date"); a click goes to
    /// the first's summary and opens it there.
    pub thread_attention: Option<String>,
}

/// A link's preview card.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LinkCard {
    pub url: String,
    pub title: String,
    pub description: Option<String>,
    /// Its picture, fetched with [`Conversation::link_picture`].
    pub image_url: Option<String>,
}

/// The pinned message the bar under the toolbar shows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PinView {
    pub id: i64,
    pub author: String,
    /// Its text as one line.
    pub text: String,
}

/// Reply Privately's start ([`Conversation::private_reply`]): the author's user id, and the message answered with its
/// group conversation and the bar's name for it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PrivateReplyStart {
    pub author: String,
    pub message_id: i64,
    pub from: String,
    pub label: String,
}

/// A private reply's quote: the group conversation and the message there, and the quote's author line ("Ben in
/// Plans").
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QuotedPlace {
    pub token: String,
    pub message_id: i64,
    pub author_line: String,
}

/// Reply Privately's start on `message`, where `here` offers it.
fn private_reply_start(here: &vox_core::allowed::Here, message: &talk_api::chat::Message, own_user: &str, now: i64) -> Option<PrivateReplyStart> {
    let own = message.actor_type == talk_api::chat::ActorType::Users && message.actor_id == own_user;
    if !here.message(message, own, now).reply_privately {
        return None;
    }
    let reply = vox_core::private_reply::PrivateReply::of(message);
    Some(PrivateReplyStart { author: reply.author, message_id: reply.message_id, from: reply.from, label: reply.label })
}

/// A private reply's quote, on the reply `message`.
fn quoted_place_of(message: &talk_api::chat::Message) -> Option<QuotedPlace> {
    let talk_api::chat::Parent::Message(parent) = message.parent.as_ref()? else { return None };
    let origin = parent.private_origin()?;
    Some(QuotedPlace { token: origin.token, message_id: origin.message_id, author_line: vox_core::private_reply::quote_author(parent) })
}

/// What the person may do to one message (`vox_core::allowed::MessageActions`): what its menu offers.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Record)]
pub struct MessageActions {
    pub react: bool,
    pub reply: bool,
    pub reply_in_thread: bool,
    pub edit: bool,
    pub delete: bool,
    pub pin: bool,
    pub forward: bool,
    pub remind: bool,
    /// Mark Unread from Here (`vox_core::timeline::offers_unread_from_here`, where the server has a read marker).
    pub mark_unread: bool,
}

impl From<vox_core::allowed::MessageActions> for MessageActions {
    fn from(actions: vox_core::allowed::MessageActions) -> Self {
        MessageActions {
            react: actions.react,
            reply: actions.reply,
            reply_in_thread: actions.reply_in_thread,
            edit: actions.edit,
            delete: actions.delete,
            pin: actions.pin,
            forward: actions.forward,
            remind: actions.remind,
            mark_unread: false,
        }
    }
}

/// What the timeline tells Swift.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum TimelineEvent {
    Changed { change: TimelineChange },
    /// Who is typing, as the line under the messages says it; empty for nobody.
    Typing { line: String },
    /// A message's link card, after [`Conversation::preview`]; none when it has none.
    Preview { id: i64, card: Option<LinkCard> },
    /// The pin bar's message changed; none hides the bar.
    Pin { pin: Option<PinView> },
    /// Something asked for failed: the words to show (`vox_core::failure`).
    Problem { text: String },
    /// A problem told before, a failure of the connection, is over: the server answers again. Its words go where
    /// they still show (the problem bar).
    ProblemOver { text: String },
    /// A change the server took, said in passing.
    Done { text: String },
    /// The server took a read marker; `unread_below` as [`TimelineChange::unread_below`].
    Read { marker: i64, unread_below: u32 },
    /// The conversation is gone: deleted, or the account removed from it.
    Gone,
    /// The server refused the credential.
    SignedOut,
    /// A pending or failed message taken back, to change in the composer (`Conversation::start_reply` for its
    /// reply, where the field is free). `reply_from`: a private reply's group conversation, so it comes back as a
    /// private reply (`Conversation::start_private_reply`, the bar naming the message without its text).
    TakenBack { text: String, reply_to: Option<i64>, reply_from: Option<String> },
    /// An upload's progress.
    Progress { reference_id: String, done: u64, total: u64 },
    /// After [`Conversation::reveal`]: whether the message is held now (none: the server cannot load around it).
    Revealed { id: i64, found: Option<bool> },
    /// An edit the server did not take, and why; its text, so nothing typed is lost.
    EditFailed { id: i64, text: String, reason: String },
    /// Mark Unread from Here was taken, or failed and was taken back. Taken, `before` is the read marker it moved
    /// back from, for Undo ([`Conversation::undo_mark_unread`] while open, [`Account::move_read_marker`] after).
    MarkedUnread { done: bool, before: Option<i64> },
    /// The composer's bar says something new: a reply kept in a draft was named once its message came.
    ComposerBar { bar: Option<String> },
    /// The conversation's other view (the main window's timeline, or the call window's Chat inspector) changed the
    /// draft: this composer follows with its text, tokens and all, and its bar (the reply being written). Not told
    /// while an edit is written here, as an edit is no draft (ARCHITECTURE.md, "One conversation in two places").
    Draft { parts: Vec<crate::composer::ComposerPart>, bar: Option<String> },
    /// New messages from others to say to VoiceOver at a low priority, gathered and worded by the core
    /// (`vox_core::arrivals`): told while this view says arrivals ([`Conversation::set_saying`]).
    Arrived { text: String },
}

/// The rows Swift shows, by identity, and what the layout needs again.
pub(crate) struct Shown {
    /// Each row's identity, key and fingerprint, in order.
    rows: Vec<(u64, String, u64)>,
    /// The messages each row holds, by row, for jumping to a message.
    members: Vec<Vec<i64>>,
    next_id: u64,
    pub(crate) items: Vec<Item>,
    has_older: bool,
    last_common_read: Option<i64>,
    /// "New Messages" goes after this message (0: no line).
    unread_from: i64,
    pub(crate) read: ReadMarker,
    /// What the person has seen of the threads' replies (`vox_core::threads::Seen`).
    pub(crate) seen_threads: vox_core::threads::Seen,
    /// Before Mark Unread from Here: the read marker and the line, for its failure and for Undo, until the person
    /// writes or comes back.
    unread_before: Option<(i64, i64)>,
    pins: Option<Pins>,
    /// The newest pin or unpin notice the pins have followed, and the pin the account hid.
    pins_seen: i64,
    pin_hidden: i64,
    pin_shown: Option<i64>,
    who_reacted: vox_core::reactions::WhoReacted,
    /// The newest system message followed that changed the conversation's settings or its call (read-only, the lobby,
    /// a call started): a newer one fetches the conversation at once (`follow_settings`).
    settings_seen: i64,
    /// The thread pane's messages as fetched, by id: a reply older than the timeline holds is acted on from there
    /// (Forward…), as it is not among `items`.
    pub(crate) thread_pages: std::collections::HashMap<i64, Message>,
}

impl Shown {
    /// A message the person can act on: one the timeline holds, or one the thread pane fetched.
    pub(crate) fn message(&self, id: i64) -> Option<Message> {
        held_messages(&self.items).find(|message| message.id == id).or_else(|| self.thread_pages.get(&id)).cloned()
    }
}

pub(crate) fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) struct Inner {
    listener: Arc<dyn TimelineListener>,
    /// The account's listener: the list changed under it as this timeline moved its row.
    pub(crate) account_listener: Arc<dyn crate::account::AccountListener>,
    pub(crate) shown: Mutex<Shown>,
    pub(crate) own_user: String,
    pub(crate) token: String,
    pub(crate) account: AccountDriver,
    pub(crate) session: Session,
    /// The composer's reply or edit (`crate::composer`).
    pub(crate) composer: Mutex<vox_core::composer::Context>,
    /// The account's files, where the draft is kept.
    pub(crate) files: vox_core::files::AccountFiles,
    /// Where the outbox's files are opened, and told once sent.
    keeper: Arc<dyn crate::composer::FileKeeper>,
    /// The app's settings: Send Pictures Smaller, read as a file is queued.
    settings: Arc<crate::settings::SettingsKeeper>,
    /// The account's places, kept with its cache (`crate::reading`): a conversation gone forgets its own.
    pub(crate) reading_places: Arc<Mutex<vox_core::reading_place::ReadingPlaces>>,
    /// Where the conversation opened (`vox_core::reading_place`), for the table's first placing.
    pub(crate) opening: crate::reading::ReadingOpening,
    /// This view of the driver, for what an event moves in the other views (the line taken back after Mark Unread
    /// from Here failed). Let go as the view closes, so the driver's platform does not keep its own driver.
    line_mover: Mutex<Option<ConversationDriver>>,
    /// Messages from others said to VoiceOver as they arrive (`vox_core::arrivals`, as Linux says them to Orca).
    arrivals: Mutex<vox_core::arrivals::Arrivals>,
    /// Whether this view says arrivals now: it shows in the key window of the active app ([`Conversation::set_saying`]).
    saying: AtomicBool,
    /// The call window's Chat inspector: its threads' unseen replies leave the list's row to the main window's view,
    /// whose own they would contradict (each view keeps what it has seen).
    beside_call: bool,
}

impl Inner {
    pub(crate) fn tell(&self, event: TimelineEvent) {
        self.listener.event(event);
    }

    /// Lays the items out and tells Swift what changed since the rows it shows.
    fn relayout(&self, shown: &mut Shown, cached: bool, filled_gap: bool) {
        let mut days: HashMap<i64, i32> = HashMap::new();
        let listener = self.listener.clone();
        let day = |timestamp: i64| -> rows::DayKey {
            // Asked a few times a message: kept by the hour.
            let hour = timestamp.div_euclid(3600);
            let number = *days.entry(hour).or_insert_with(|| listener.day(hour * 3600));
            (0, 0, number)
        };
        let day = std::cell::RefCell::new(day);
        let day = |timestamp: i64| (day.borrow_mut())(timestamp);
        let lone_picture = |message: &Message| rows::is_lone_picture(message);
        let context = rows::Layout { own_user: &self.own_user, unread_from: shown.unread_from, day: &day, lone_picture: &lone_picture, seen_threads: &shown.seen_threads };
        let laid = rows::layout(&shown.items, &context);
        let unread_threads = vox_core::threads::unread_threads(&laid);
        // A reply folded off screen keeps the conversation's row unread while it is open, though Talk's one read marker
        // passes it once a newer message is read.
        let thread_replies: u32 = unread_threads.iter().map(|thread| thread.replies).sum();
        if !self.beside_call && self.account.threads_unread(&self.token, thread_replies) {
            self.account_listener.event(crate::account::AccountEvent::ListUpdated { removed: Vec::new() });
        }
        let old: Vec<(String, u64)> = shown.rows.iter().map(|(_, key, fingerprint)| (key.clone(), *fingerprint)).collect();
        let new: Vec<(String, u64)> = laid.iter().map(|row| (row.key.clone(), row.fingerprint)).collect();
        let changes = rows::changes(&old, &new);
        let mut identities = Vec::with_capacity(laid.len());
        for from in &changes.from_old {
            identities.push(match from {
                Some(old_at) => shown.rows[*old_at].0,
                None => {
                    shown.next_id += 1;
                    shown.next_id
                }
            });
        }
        // A poll's card says whether it ended (the row's fingerprint changes with it, `rows::layout`).
        let ended = rows::ended_polls(&shown.items);
        let placed = |index: usize| PlacedRow { index: index as u32, row: self.row(identities[index], &laid[index], &ended) };
        let change = TimelineChange {
            removed: changes.removed.iter().map(|at| *at as u32).collect(),
            inserted: changes.inserted.iter().map(|at| placed(*at)).collect(),
            changed: changes.changed.iter().map(|at| placed(*at)).collect(),
            has_older: shown.has_older,
            last_common_read: shown.last_common_read,
            cached,
            filled_gap,
            unread_below: self.unread_below(shown),
            thread_attention: vox_core::threads::attention_line(&unread_threads),
            unread_threads: unread_threads.into_iter().map(|thread| UnreadThread { root: thread.root, title: thread.title, replies: thread.replies }).collect(),
        };
        shown.members = laid.iter().map(members_of).collect();
        shown.rows = laid.into_iter().zip(identities).map(|(row, id)| (id, row.key, row.fingerprint)).collect();
        self.tell(TimelineEvent::Changed { change });
    }

    /// This view moved the "New Messages" line: the conversation's other views draw it there too.
    fn move_line(&self, after: i64) {
        let driver = locked(&self.line_mover).clone();
        if let Some(driver) = driver {
            driver.move_line(after);
        }
    }

    fn unread_below(&self, shown: &Shown) -> u32 {
        vox_core::timeline::count_unread(rows::shown_messages(&shown.items), shown.read.seen(), &self.own_user) as u32
    }

    fn row(&self, id: u64, row: &Row, ended: &HashSet<i64>) -> TimelineRow {
        let (newest, content) = match &row.kind {
            RowKind::NewMessages => (0, RowContent::NewMessages),
            RowKind::Day { timestamp, .. } => (0, RowContent::Day { timestamp: *timestamp }),
            RowKind::System(message) => {
                let shown = system_line(message);
                let label = format!("{}, {}", shown.text, self.listener.clock(message.timestamp));
                (message.id, RowContent::System { shown, more: Vec::new(), label })
            }
            RowKind::SystemRun(events) => {
                let events: Vec<&Message> = events.iter().collect();
                let telling = vox_core::labels::telling_event(&events);
                let label = vox_core::labels::system_run_label(&events, &self.listener.clock(telling.timestamp));
                let more = events.iter().filter(|event| event.id != telling.id).map(|event| system_line(event)).collect();
                (events.last().map_or(0, |event| event.id), RowContent::System { shown: system_line(telling), more, label })
            }
            RowKind::Message { message, grouped, own } => (message.id, RowContent::Message { message: self.message(message, *grouped, *own, ended) }),
            RowKind::Pictures { run, grouped, own } => {
                let messages = run.iter().enumerate().map(|(at, message)| self.message(message, *grouped || at > 0, *own, ended)).collect();
                (run.last().map_or(0, |message| message.id), RowContent::Pictures { messages })
            }
            RowKind::Pending { outgoing, in_thread } => (0, RowContent::Pending { pending: pending(outgoing, *in_thread) }),
            RowKind::Gap(gap) => (0, RowContent::Gap { after: gap.after, before: gap.before }),
            RowKind::Thread(thread) => {
                let mut label = vox_core::i18n::fill(
                    // Translators: what VoiceOver says for a thread's summary in the timeline: its title, and how many
                    // replies it has.
                    vox_core::i18n::tr_n("Thread {title}, {count} reply", "Thread {title}, {count} replies", u64::from(thread.replies)),
                    &[("title", &thread.title), ("count", &thread.replies)],
                );
                let unread_line = (thread.unread > 0).then(|| vox_core::threads::new_replies_line(thread.unread));
                if let Some(line) = &unread_line {
                    // Translators: what VoiceOver says for a thread's summary with new replies. {summary} is the
                    // thread and its replies ("Thread Plans, 3 replies"), {new} how many are new ("2 new replies").
                    label = vox_core::i18n::fill(vox_core::i18n::tr("{summary}, {new}"), &[("summary", &label), ("new", line)]);
                }
                let view = ThreadView {
                    root: thread.root,
                    title: thread.title.clone(),
                    replies: thread.replies,
                    last_author: thread.last.as_ref().map(|(author, _)| author.clone()),
                    last_time: thread.last.as_ref().map(|(_, time)| *time),
                    open: thread.open,
                    not_shown: thread.not_shown,
                    own: thread.root_actor == self.own_user,
                    unread: thread.unread,
                    unread_line,
                    label,
                };
                (thread.reads(), RowContent::Thread { thread: view })
            }
            RowKind::ThreadReply { message, own } => (message.id, RowContent::ThreadReply { message: self.message(message, true, *own, ended) }),
            RowKind::Typing => (0, RowContent::Typing),
        };
        TimelineRow { id, key: row.key.clone(), newest, content }
    }

    pub(crate) fn message(&self, message: &Message, grouped: bool, own: bool, ended: &HashSet<i64>) -> MessageView {
        let parts = message
            .segments()
            .into_iter()
            .filter_map(|segment| match segment {
                Segment::Text(text) => Some(TextPart::Text { text }),
                Segment::Mention(mention) => {
                    let me = mention.kind == MentionKind::Everyone || (mention.kind == MentionKind::User && mention.id == self.own_user);
                    Some(TextPart::Mention { name: mention.name, me })
                }
                // Files show as cards and pictures below the text; a poll as its card.
                Segment::File(_) => None,
                Segment::Object(object) if object.kind == "talk-poll" => None,
                Segment::Object(object) => {
                    let link = object.fields.get("link").and_then(|link| link.as_str()).map(str::to_string);
                    Some(TextPart::Object { name: object.name, link })
                }
            })
            .collect();
        // In a thread, every message has the thread's first as its parent: no quote of it.
        let reply = match &message.parent {
            Some(Parent::Message(parent)) if message.thread() != Some(parent.id) => Some(ReplyView {
                id: parent.id,
                author: rows::author_name(parent),
                text: one_line(&parent_text(parent)),
                deleted: parent.is_deleted(),
            }),
            _ => None,
        };
        let reactions = message
            .reactions
            .iter()
            .map(|(emoji, count)| {
                let own = message.reactions_self.contains(emoji);
                ReactionView { emoji: emoji.clone(), count: *count, own, label: vox_core::labels::reaction_label(emoji, *count, own) }
            })
            .collect();
        let plain = talk_api::rich::names_text(&message.message, &message.message_parameters);
        MessageView {
            id: message.id,
            actor_type: actor_type(&message.actor_type).to_string(),
            actor_id: message.actor_id.clone(),
            author: rows::author_name(message),
            own,
            grouped,
            timestamp: message.timestamp,
            parts,
            markdown: message.markdown,
            plain,
            large_emoji: vox_core::labels::large_emoji(message),
            deleted: message.is_deleted(),
            edited: message.last_edit_timestamp.is_some(),
            pinned: vox_core::labels::is_pinned(message),
            files: message.files().iter().map(|file| FileView::in_message(file, &message.message_type)).collect(),
            reply,
            reactions,
            link: (!message.is_deleted()).then(|| vox_core::links::preview_links(&message.message).into_iter().next()).flatten(),
            poll: message.poll_id().map(|_| message.message_parameters.values().find(|parameter| parameter.kind == "talk-poll").map(|poll| poll.name.clone()).unwrap_or_default()),
            poll_id: message.poll_id(),
            poll_line: message.poll_id().map(|poll| vox_core::polls::card_line(ended.contains(&poll)).to_string()),
            thread_id: message.thread(),
            thread_line: message.thread().filter(|thread| *thread != message.id).map(|_| vox_core::threads::in_thread_line(message.thread_title.as_deref().unwrap_or_default())),
            replyable: message.is_replyable && !message.is_deleted(),
            label: vox_core::labels::message_label(message, own, &self.listener.clock(message.timestamp), shows_as_picture),
        }
    }

    /// Takes a snapshot from the driver.
    fn snapshot(self: &Arc<Self>, snapshot: Snapshot) {
        let mut shown = locked(&self.shown);
        shown.items = snapshot.items;
        shown.has_older = snapshot.has_older;
        shown.last_common_read = snapshot.last_common_read;
        self.relayout(&mut shown, snapshot.cached, snapshot.filled_gap);
        self.hold_arrivals(&shown, snapshot.cached);
        // The list's row shows what this timeline already has, a pin's notice too, not what the last list fetch had.
        if let Some(newest) = held_messages(&shown.items).max_by_key(|message| message.id) {
            if self.account.timeline_newest(&self.token, newest) {
                self.account_listener.event(crate::account::AccountEvent::ListUpdated { removed: Vec::new() });
            }
        }
        let settings_changed = !snapshot.cached && self.settings_changed(&mut shown);
        if !snapshot.cached {
            self.follow_pins(&mut shown);
        }
        drop(shown);
        self.name_reply();
        if settings_changed {
            self.follow_settings();
        }
    }

    /// New messages from others, said once a burst has gathered (`vox_core::arrivals::GATHER`), as Linux's view does.
    fn hold_arrivals(self: &Arc<Self>, shown: &Shown, cached: bool) {
        let saying = self.saying.load(Ordering::Relaxed);
        let first = locked(&self.arrivals).hold(held_messages(&shown.items), &self.own_user, cached, saying, shows_as_picture);
        if first {
            let inner = Arc::clone(self);
            runtime().spawn(async move {
                tokio::time::sleep(vox_core::arrivals::GATHER).await;
                inner.say_arrivals();
            });
        }
    }

    /// Tells the burst gathered, unless the view stopped saying arrivals meanwhile.
    fn say_arrivals(&self) {
        let said = {
            let mut arrivals = locked(&self.arrivals);
            if !self.saying.load(Ordering::Relaxed) {
                arrivals.forget();
                return;
            }
            arrivals.take()
        };
        if let Some(text) = said {
            self.tell(TimelineEvent::Arrived { text });
        }
    }

    /// Whether a system message newer than those followed changed the conversation's settings or its call.
    fn settings_changed(&self, shown: &mut Shown) -> bool {
        let newest = held_messages(&shown.items)
            .filter(|message| vox_core::conversations::changes_conversation(&message.system_message))
            .map(|message| message.id)
            .max()
            .unwrap_or(0);
        if newest <= shown.settings_seen {
            return false;
        }
        shown.settings_seen = newest;
        true
    }

    /// The conversation is fetched at once after a change of its settings (made read-only, the lobby, a moderator's
    /// role) or its call, as Linux's view fetches it: the list holds it, and the row's `here` brings the composer,
    /// the menus and the call buttons along, rather than wait for the list's next refresh.
    fn follow_settings(&self) {
        let (client, token, account, listener) = (self.session.client.clone(), self.token.clone(), self.account.clone(), self.account_listener.clone());
        runtime().spawn(async move {
            match client.conversation(&token).await {
                Ok(conversation) => {
                    account.hold_change(conversation);
                    listener.event(crate::account::AccountEvent::ListUpdated { removed: Vec::new() });
                }
                // Not answered: the list's next refresh brings it.
                Err(error) => log::info!("following a conversation's settings: {}", vox_core::failure::redact(&error.to_string())),
            }
        });
    }

    /// The pins follow the chat's notices newer than those followed, once they are loaded.
    fn follow_pins(&self, shown: &mut Shown) {
        let notices: Vec<Message> = held_messages(&shown.items)
            .filter(|message| matches!(message.system_message.as_str(), "message_pinned" | "message_unpinned") && message.id > shown.pins_seen)
            .cloned()
            .collect();
        if let Some(pins) = shown.pins.as_mut() {
            for notice in &notices {
                pins.apply(notice);
            }
        }
        if let Some(newest) = notices.iter().map(|notice| notice.id).max() {
            shown.pins_seen = newest;
        }
        self.show_pin(shown);
    }

    fn show_pin(&self, shown: &mut Shown) {
        let pin = shown.pins.as_ref().and_then(|pins| pins.banner(shown.pin_hidden, vox_core::now_seconds())).map(|message| PinView {
            id: message.id,
            author: rows::author_name(message),
            text: one_line(&talk_api::rich::names_text(&message.message, &message.message_parameters)),
        });
        let id = pin.as_ref().map(|pin| pin.id);
        if id != shown.pin_shown {
            shown.pin_shown = id;
            self.tell(TimelineEvent::Pin { pin });
        }
    }

    /// The server took a read marker: the list follows it at once, with what is left unread below it.
    fn read(&self, marker: i64) {
        let mut shown = locked(&self.shown);
        shown.read.confirmed(marker);
        let seen = shown.read.seen();
        let below = self.unread_below(&shown);
        // The row counts a thread's folded replies too, which the jump button leaves to the summary.
        let left = vox_core::timeline::count_unread(held_messages(&shown.items), seen, &self.own_user) as u32;
        let newest = held_messages(&shown.items).map(|message| message.id).max().unwrap_or(0);
        drop(shown);
        let read = self.account.read(&self.token, vox_core::store::account_list::ReadMark { marker: seen, left, newest });
        // What was read takes its notifications off the screen, as on the server.
        if !read.withdraw.is_empty() {
            self.account_listener.event(crate::account::AccountEvent::Withdraw { ids: read.withdraw });
        }
        if read.row_changed {
            self.account_listener.event(crate::account::AccountEvent::ListUpdated { removed: Vec::new() });
        }
        self.tell(TimelineEvent::Read { marker, unread_below: below });
    }
}

/// Talk's name for an actor's kind (`users`, `guests`, ...).
fn actor_type(kind: &talk_api::chat::ActorType) -> &'static str {
    use talk_api::chat::ActorType;
    match kind {
        ActorType::Users => "users",
        ActorType::Guests => "guests",
        ActorType::Bots => "bots",
        ActorType::Bridged => "bridged",
        ActorType::DeletedUsers => "deleted_users",
        ActorType::FederatedUsers => "federated_users",
        ActorType::Other => "other",
    }
}

/// The messages a row holds, for finding a message's row.
fn members_of(row: &Row) -> Vec<i64> {
    if !row.members.is_empty() {
        return row.members.clone();
    }
    match &row.kind {
        RowKind::Message { message, .. } | RowKind::System(message) | RowKind::ThreadReply { message, .. } => vec![message.id],
        RowKind::Thread(thread) => vec![thread.root],
        _ => Vec::new(),
    }
}

fn system_line(message: &Message) -> SystemLine {
    SystemLine { id: message.id, text: vox_core::labels::system_text(message), timestamp: message.timestamp }
}

fn parent_text(parent: &Message) -> String {
    let text = talk_api::rich::names_text(&parent.message, &parent.message_parameters);
    if parent.markdown { vox_core::text::markdown_plain(&text) } else { text }
}

/// Text as one line: its lines joined by spaces.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn pending(outgoing: &Outgoing, in_thread: bool) -> PendingView {
    let (text, file_name, size) = match &outgoing.content {
        OutgoingContent::Text(text) => (text.clone(), None, None),
        OutgoingContent::File { name, caption, size, .. } => (caption.clone().unwrap_or_default(), Some(name.clone()), *size),
    };
    let state = match &outgoing.state {
        OutgoingState::Queued => PendingState::Queued,
        OutgoingState::Sending => PendingState::Sending,
        OutgoingState::Unconfirmed => PendingState::Unconfirmed,
        OutgoingState::Failed { reason } => PendingState::Failed { reason: reason.clone() },
    };
    let shown = file_name.as_ref().map_or_else(|| text.clone(), |name| if text.is_empty() { name.clone() } else { format!("{name}, {text}") });
    PendingView {
        reference_id: outgoing.reference_id.clone(),
        state_text: vox_core::labels::pending_state(&outgoing.state),
        label: vox_core::labels::pending_label(&shown, &outgoing.state),
        text,
        file_name,
        size,
        state,
        can_take_back: outgoing.can_take_back(),
        can_discard: outgoing.can_discard(),
        in_thread,
        queued_at: outgoing.queued_at,
    }
}

fn link_card(state: Option<PreviewState>) -> Option<LinkCard> {
    match state {
        Some(PreviewState::Ready(preview)) => Some(LinkCard { url: preview.url, title: preview.title, description: preview.description, image_url: preview.image_url }),
        _ => None,
    }
}

/// The server took the marker Mark Unread from Here put back, asked in this view or another: what this view shows
/// does not read the conversation again until the person writes or comes back here (the hold), and the marker the
/// server has is the one put back, so coming back reads it again. The marker it moved back from, for Undo, where this
/// view asked.
fn marked_unread(shown: &mut Shown, marker: i64) -> Option<i64> {
    if shown.unread_before.is_none() {
        shown.read.hold();
    }
    shown.read.moved_back(marker);
    shown.unread_before.map(|(before, _)| before)
}

/// The other view's draft, for this composer to follow: its parts and its bar, the composer's reply taking the
/// draft's. None while an edit is written here (an edit is no draft, and stays in its view), or where the composer
/// holds that draft already.
fn follow_draft(context: &mut vox_core::composer::Context, draft: &vox_core::drafts::Draft) -> Option<(Vec<crate::composer::ComposerPart>, Option<String>)> {
    if context.editing.is_some() {
        return None;
    }
    let (followed, parts) = vox_core::composer::Context::from_draft(draft);
    *context = followed;
    Some((parts.into_iter().map(crate::composer::ComposerPart::from).collect(), context.bar()))
}

/// The driver's platform: its events, through the rows, to Swift's listener.
struct Platform {
    inner: Arc<Inner>,
}

impl ConversationPlatform for Platform {
    fn event(&self, event: ConversationEvent) {
        let inner = &self.inner;
        let event = match event {
            ConversationEvent::Timeline(snapshot) => return inner.snapshot(snapshot),
            ConversationEvent::Read { marker } => return inner.read(marker),
            ConversationEvent::Typing(line) => TimelineEvent::Typing { line },
            ConversationEvent::Preview { id, state } => TimelineEvent::Preview { id, card: link_card(state) },
            ConversationEvent::Problem(text) => TimelineEvent::Problem { text },
            ConversationEvent::ProblemOver(text) => TimelineEvent::ProblemOver { text },
            // The server refused something for what the person may do here: the list brings the conversation as it
            // is now, and the app follows it (its composer, its menus through `Conversation::actions`).
            ConversationEvent::Changed(conversation) => {
                inner.account.hold_change(*conversation);
                inner.account.refresh();
                return;
            }
            ConversationEvent::Done(text) => TimelineEvent::Done { text: text.to_string() },
            ConversationEvent::MarkedUnread { marker, conversation } => {
                if let Some(conversation) = conversation {
                    inner.account.hold_change(*conversation);
                }
                let before = marked_unread(&mut locked(&inner.shown), marker);
                TimelineEvent::MarkedUnread { done: true, before }
            }
            ConversationEvent::MarkUnreadFailed => {
                let mut shown = locked(&inner.shown);
                if let Some((_, line)) = shown.unread_before.take() {
                    shown.unread_from = line;
                    shown.read.release();
                    inner.relayout(&mut shown, false, false);
                    // The other view moved its line with this one's: it goes back too.
                    drop(shown);
                    inner.move_line(line);
                }
                TimelineEvent::MarkedUnread { done: false, before: None }
            }
            ConversationEvent::SignedOut => TimelineEvent::SignedOut,
            ConversationEvent::Gone => {
                inner.account.gone(&inner.token);
                locked(&inner.reading_places).forget(&inner.token);
                TimelineEvent::Gone
            }
            // A private reply's group conversation stays behind: the Mac's composer does not take it back yet
            // (ROADMAP.md).
            ConversationEvent::TakenBack { text, reply_to, reply_from } => TimelineEvent::TakenBack { text, reply_to, reply_from },
            ConversationEvent::Progress { reference_id, done, total } => TimelineEvent::Progress { reference_id, done, total },
            ConversationEvent::Revealed { id, found } => TimelineEvent::Revealed { id, found },
            ConversationEvent::EditFailed { id, text, reason } => TimelineEvent::EditFailed { id, text, reason },
            // The conversation's other view changed the draft: this composer follows, unless an edit is written here.
            ConversationEvent::Draft(draft) => {
                let Some((parts, bar)) = follow_draft(&mut locked(&inner.composer), &draft) else { return };
                inner.tell(TimelineEvent::Draft { parts, bar });
                // A reply kept without its name is named once its message is held, as a restored draft's is.
                inner.name_reply();
                return;
            }
            // The other view moved the "New Messages" line (Mark Unread from Here, its Undo): this one draws it there.
            ConversationEvent::Line(after) => {
                let mut shown = locked(&inner.shown);
                if shown.unread_from != after {
                    shown.unread_from = after;
                    inner.relayout(&mut shown, false, false);
                }
                return;
            }
        };
        inner.tell(event);
    }

    /// A large picture made smaller where the person wants that (Settings, General, Send Pictures Smaller), as on
    /// Linux; the original the app wrote (a pasted picture) goes once its copy is made.
    fn prepare_file(&self, source: &str, name: &str, files: &dyn vox_core::session::FileReferences) -> vox_core::conversation::PreparedFile {
        if self.inner.settings.get().send_smaller_pictures {
            let folder = crate::settings::outgoing_folder(&self.inner.files.paths().data);
            if let Some(prepared) = crate::settings::smaller_picture(source, name, files, &folder) {
                log::info!("a picture made smaller to send: {} bytes", prepared.size.unwrap_or(0));
                self.inner.keeper.file_sent(source.to_string());
                return prepared;
            }
        }
        let size = files.open(source).ok().and_then(|path| std::fs::metadata(path).ok()).map(|metadata| metadata.len());
        files.release(source);
        vox_core::conversation::PreparedFile { source: source.to_string(), name: name.to_string(), size }
    }

    fn file_sent(&self, source: &str) {
        // A smaller copy the bridge made is the bridge's to remove; the rest are Swift's.
        if !crate::settings::sent_copy_removed(source, &crate::settings::outgoing_folder(&self.inner.files.paths().data)) {
            self.inner.keeper.file_sent(source.to_string());
        }
    }
}

/// The open conversation: its timeline's rows, what the person does to it, and what it tells. Made by
/// [`Account::open_conversation`]; [`Conversation::close`] (or dropping it) closes it.
#[derive(uniffi::Object)]
pub struct Conversation {
    pub(crate) driver: ConversationDriver,
    pub(crate) inner: Arc<Inner>,
}

#[uniffi::export]
impl Account {
    /// Opens a conversation of the list: its timeline comes to `listener`, the cached runs of messages at once (before
    /// this returns), then the server's. `shown`: whether its window shows. Which conversation is open for the list
    /// stays the list's to say (`ConversationList::set_open`), as a conversation's own window may be in front. `files`
    /// opens the outbox's files when their turn comes.
    pub fn open_conversation(
        &self,
        token: String,
        listener: Arc<dyn TimelineListener>,
        files: Arc<dyn crate::composer::FileKeeper>,
        shown: bool,
    ) -> Result<Arc<Conversation>, BridgeError> {
        self.open_view(token, listener, files, shown, false)
    }

    /// Opens the call's conversation in the call window's Chat inspector, as [`Account::open_conversation`] does,
    /// but at the newest messages, as a call's chat is read as it goes, and without taking the place the main window
    /// keeps. Where the conversation is open in the main window already, this is a second view of the same driver
    /// (ARCHITECTURE.md, "One conversation in two places"): one timeline, outbox, wait and signaling session, the
    /// draft and the "New Messages" line shared.
    pub fn open_conversation_beside_call(
        &self,
        token: String,
        listener: Arc<dyn TimelineListener>,
        files: Arc<dyn crate::composer::FileKeeper>,
        shown: bool,
    ) -> Result<Arc<Conversation>, BridgeError> {
        self.open_view(token, listener, files, shown, true)
    }

    /// The conversation shown beside a call, in the call window's Chat inspector while it shows in a window that
    /// shows (none: none does): no notification alerts about it, as about the conversation open in the main window,
    /// and showing it takes its notifications off the screen (`AccountDriver::set_beside`).
    pub fn set_beside(&self, token: Option<String>) {
        self.withdraw(self.driver.set_beside(token.as_deref()));
    }
}

impl Account {
    /// A view of `token`: the conversation's driver opened, or joined where another view has it open already.
    fn open_view(
        &self,
        token: String,
        listener: Arc<dyn TimelineListener>,
        files: Arc<dyn crate::composer::FileKeeper>,
        shown: bool,
        beside_call: bool,
    ) -> Result<Arc<Conversation>, BridgeError> {
        let Some(session) = self.driver.session() else { return Err(BridgeError::Unreachable { reason: "not connected".into() }) };
        let conversation = self.driver.conversation(&token);
        let unread_from = conversation.as_ref().filter(|conversation| conversation.unread_messages > 0).map_or(0, |conversation| conversation.last_read_message);
        // Opened again where it was left, in this session or before it (the place kept with the cache), unless unread
        // messages open it at their line. Beside a call, at the newest.
        let has_unread = conversation.as_ref().is_some_and(|conversation| conversation.unread_messages > 0);
        let opening = {
            let mut places = locked(&self.reading_places);
            places.keep_in(self.files.clone(), &session.account.key());
            if beside_call {
                crate::reading::ReadingOpening::Newest
            } else {
                crate::reading::ReadingOpening::from(places.open(&token, has_unread))
            }
        };
        let read_from = conversation.as_ref().map_or(0, |conversation| conversation.last_read_message);
        let last_pinned = conversation.as_ref().map_or(0, |conversation| conversation.last_pinned_id);
        let pin_hidden = conversation.as_ref().map_or(0, |conversation| conversation.hidden_pinned_id);
        let shown_rows = Shown {
            rows: Vec::new(),
            members: Vec::new(),
            next_id: 0,
            items: Vec::new(),
            has_older: true,
            last_common_read: None,
            unread_from,
            read: ReadMarker::new(read_from),
            seen_threads: vox_core::threads::Seen::new(read_from),
            unread_before: None,
            // With no pin, none is asked for; the chat's notices bring the first.
            pins: (last_pinned == 0).then(Pins::default),
            pins_seen: conversation.as_ref().and_then(|conversation| conversation.last_message.as_ref()).map_or(0, |message| message.id),
            pin_hidden,
            pin_shown: None,
            who_reacted: vox_core::reactions::WhoReacted::new(),
            // What the list has already follows the last message it knows; only newer changes fetch it again.
            settings_seen: conversation.as_ref().and_then(|conversation| conversation.last_message.as_ref()).map_or(0, |message| message.id),
            thread_pages: Default::default(),
        };
        let inner = Arc::new(Inner {
            listener,
            account_listener: self.listener.clone(),
            shown: Mutex::new(shown_rows),
            own_user: session.account.user_id.clone(),
            token: token.clone(),
            account: self.driver.clone(),
            session: session.clone(),
            composer: Mutex::new(vox_core::composer::Context::default()),
            files: self.files.clone(),
            keeper: files.clone(),
            settings: self.settings.clone(),
            reading_places: self.reading_places.clone(),
            opening,
            line_mover: Mutex::new(None),
            arrivals: Mutex::new(vox_core::arrivals::Arrivals::default()),
            saying: AtomicBool::new(false),
            beside_call,
        });
        let platform = Arc::new(Platform { inner: inner.clone() });
        // Look Up Link Previews Here, as the conversation opens (Settings, General).
        let opening = Opening { local_previews: self.settings.get().local_link_previews, shown };
        // One driver for the main window's view and the Chat inspector's, when both show this conversation.
        let driver = self.views.open(runtime().handle().clone(), platform, Arc::new(crate::composer::ForeignReferences(files)), self.files.clone(), &session, &token, opening);
        // The "New Messages" line as the conversation's first view placed it.
        {
            let line = driver.line(unread_from);
            let mut shown = locked(&inner.shown);
            if shown.unread_from != line {
                shown.unread_from = line;
                if !shown.items.is_empty() {
                    inner.relayout(&mut shown, false, false);
                }
            }
        }
        *locked(&inner.line_mover) = Some(driver.clone());
        if last_pinned != 0 {
            let (client, pins_inner) = (session.client.clone(), inner.clone());
            runtime().spawn(async move {
                // Not answered: the bar stays hidden, and the chat's notices bring the next pin.
                if let Ok(messages) = client.pinned_messages(&pins_inner.token, 10).await {
                    let mut shown = locked(&pins_inner.shown);
                    shown.pins = Some(Pins::new(messages));
                    pins_inner.show_pin(&mut shown);
                }
            });
        }
        let conversation = Arc::new(Conversation { driver, inner });
        self.conversation_opened(&token, &conversation);
        Ok(conversation)
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        locked(&self.inner.line_mover).take();
    }
}

#[uniffi::export]
impl Conversation {
    pub fn token(&self) -> String {
        self.inner.token.clone()
    }

    /// Closes this view: it hears nothing more. With the conversation's last view, the waiting stops and the chat's
    /// signaling session leaves.
    pub fn close(&self) {
        locked(&self.inner.line_mover).take();
        self.driver.close();
    }

    /// Quitting: closed, and done once the chat's session has left the conversation and the cache is written (with
    /// the run around the place it was left at, told before this), or after [`QUIT_DEADLINE`], as Linux waits at Quit.
    /// Otherwise Talk would list the person in the conversation until the session expires, and the next launch would
    /// open without the messages around the place.
    pub async fn close_for_quit(&self) {
        locked(&self.inner.line_mover).take();
        self.driver.close();
        let left = self.driver.left();
        let _ = cancellable(None, async move {
            if tokio::time::timeout(QUIT_DEADLINE, left).await.is_err() {
                log::info!("quit: a conversation had not left after {} s", QUIT_DEADLINE.as_secs());
            }
            Ok(())
        })
        .await;
    }

    /// The window shows or not (minimised, hidden, another Space, covered): the session turns inactive at once
    /// while it does not (`vox_core::attention`).
    pub fn set_shown(&self, shown: bool) {
        self.driver.set_shown(shown);
    }

    /// The view's window has the focus or not (key, in the active app): shown without it, the session turns inactive
    /// a minute later (`vox_core::attention`), as Talk web's does.
    pub fn set_focused(&self, focused: bool) {
        self.driver.set_focused(focused);
    }

    /// Whether new messages from others are said to VoiceOver as they arrive (`TimelineEvent::Arrived`): while this
    /// view shows in the key window of the active app, as Linux says them while its window has the focus. What comes
    /// while it is off is passed over, and what waits to be said is forgotten, as a notification tells of it.
    pub fn set_saying(&self, saying: bool) {
        self.inner.saying.store(saying, Ordering::Relaxed);
        if !saying {
            locked(&self.inner.arrivals).forget();
        }
    }

    /// The composer changed: whether it has text, for typing.
    pub fn typed(&self, has_text: bool) {
        self.driver.typed(has_text);
    }

    /// Sends a text, replying to `reply_to` if given. Writing reads the conversation.
    pub fn send_text(&self, text: String, reply_to: Option<i64>) {
        self.send_reply(text, reply_to, None);
    }

    /// What a private reply needs to start, for Reply Privately on message `id` (`vox_core::private_reply`): the
    /// author to open the one-to-one with ([`crate::account::Account::one_to_one`]), then
    /// [`Conversation::start_private_reply`] there. None where it is not offered (`MessageActions`' rule) or the message
    /// is not held.
    pub fn private_reply(&self, id: i64) -> Option<PrivateReplyStart> {
        let conversation = self.inner.account.conversation(&self.inner.token)?;
        let here = vox_core::allowed::Here::of(&conversation, &self.inner.session.talk());
        let shown = locked(&self.inner.shown);
        let message = held_messages(&shown.items).find(|message| message.id == id)?;
        private_reply_start(&here, message, &self.inner.own_user, vox_core::now_seconds())
    }

    /// Where choosing the quote on message `id` goes when it is in another conversation: a private reply's quote opens
    /// the group conversation at the message. None for a quote of this conversation.
    pub fn quoted_place(&self, id: i64) -> Option<QuotedPlace> {
        let shown = locked(&self.inner.shown);
        let message = held_messages(&shown.items).find(|message| message.id == id)?;
        quoted_place_of(message)
    }
}

impl Conversation {
    /// Sends a text, replying to `reply_to` if given, privately where `reply_from` names the group conversation of the
    /// message replied to. Writing reads the conversation.
    pub(crate) fn send_reply(&self, text: String, reply_to: Option<i64>, reply_from: Option<String>) {
        {
            let mut shown = locked(&self.inner.shown);
            shown.read.release();
            shown.unread_before = None;
        }
        self.driver.typed(false);
        self.driver.send(Command::SendText { text, reply_to, reply_from });
    }
}

#[uniffi::export]
impl Conversation {

    pub fn edit(&self, id: i64, text: String) {
        self.driver.send(Command::Edit { id, text });
    }

    pub fn delete(&self, id: i64) {
        self.driver.send(Command::Delete { id });
    }

    /// Adds the reaction, or takes it back if it is the account's.
    pub fn react(&self, id: i64, emoji: String) {
        self.driver.send(Command::React { id, emoji });
    }

    pub fn pin(&self, id: i64, pinned: bool) {
        self.driver.send(Command::Pin { id, pinned });
    }

    /// Hides the pin bar's message for this account.
    pub fn hide_pin(&self, id: i64) {
        {
            let mut shown = locked(&self.inner.shown);
            shown.pin_hidden = id;
            self.inner.show_pin(&mut shown);
        }
        let (client, token) = (self.inner.session.client.clone(), self.inner.token.clone());
        runtime().spawn(async move {
            let _ = client.hide_pinned_message(&IntentTicket::person(), &token, id).await;
        });
    }

    pub fn retry(&self, reference_id: String) {
        self.driver.send(Command::Retry { reference_id });
    }

    pub fn discard(&self, reference_id: String) {
        self.driver.send(Command::Discard { reference_id });
    }

    /// Edit on a message not sent yet: it comes back as [`TimelineEvent::TakenBack`], if it has not left.
    pub fn take_back(&self, reference_id: String) {
        self.driver.send(Command::TakeBack { reference_id });
    }

    /// Older messages above the oldest, as the person scrolls up to them.
    pub fn load_older(&self) {
        self.driver.send(Command::LoadOlder);
    }

    /// A page into the gap between `after` and `before`: from its newer side when the person scrolls up into it.
    pub fn fill_gap(&self, after: i64, before: i64, from_newer: bool) {
        let edge = if from_newer { GapEdge::Newer } else { GapEdge::Older };
        self.driver.send(Command::FillGap { gap: Gap { after, before }, edge });
    }

    /// Goes to a message not shown: its thread opened, or the messages around it loaded; then
    /// [`TimelineEvent::Revealed`].
    pub fn reveal(&self, id: i64) {
        self.driver.send(Command::Reveal { id });
    }

    /// Where the row holding a message is in the table now, if it is shown.
    pub fn index_of_message(&self, id: i64) -> Option<u32> {
        locked(&self.inner.shown).members.iter().position(|members| members.contains(&id)).map(|at| at as u32)
    }

    pub fn open_thread(&self, root: i64, open: bool) {
        self.driver.send(Command::OpenThread { id: root, open });
    }

    /// Asks for a message's link card; [`TimelineEvent::Preview`] answers.
    pub fn preview(&self, id: i64) {
        self.driver.send(Command::Preview { id });
    }

    /// The person has seen the rows on screen (while the window is in front): `newest` the newest message they stand
    /// for, `keys` their keys ([`TimelineRow::key`]), `at_foot` whether the newest row shows. The read marker goes
    /// once the scrolling rests, which the app waits for before calling this. A thread's reply counts as seen only
    /// where its summary or the reply itself is among the rows, or the thread is open ([`Conversation::saw_thread`]):
    /// at the foot, the marker goes past a folded reply only once its thread was seen (`vox_core::threads`, as
    /// Linux's timeline reads). Seeing a summary lays it out again without its "new replies".
    pub fn saw(&self, newest: i64, keys: Vec<String>, at_foot: bool) {
        let up_to = {
            let mut shown = locked(&self.inner.shown);
            let shown = &mut *shown;
            let threads_changed = shown.seen_threads.see_rows(&shown.items, keys.iter().map(String::as_str));
            let foot = if at_foot { vox_core::threads::newest_at_foot(&shown.items, &shown.seen_threads) } else { 0 };
            shown.read.see(newest.max(foot));
            if threads_changed {
                self.inner.relayout(shown, false, false);
            }
            shown.read.to_send()
        };
        if let Some(up_to) = up_to {
            self.driver.send(Command::MarkRead { up_to });
        }
    }

    /// The thread pane shows the thread up to this reply: its summary no longer counts it as new. The conversation's
    /// read marker does not move for it, as the timeline may hold unread messages before it.
    pub fn saw_thread(&self, root: i64, up_to: i64) {
        let mut shown = locked(&self.inner.shown);
        if shown.seen_threads.see(root, up_to) {
            self.inner.relayout(&mut shown, false, false);
        }
    }

    /// What has been seen: the jump button's count is of messages from others after it.
    pub fn unread_below(&self) -> u32 {
        let shown = locked(&self.inner.shown);
        self.inner.unread_below(&shown)
    }

    /// Mark Unread from Here: "New Messages" moves to the message at once, the read marker goes back to before it,
    /// and what is on screen does not read it again until the person writes or comes back.
    pub fn mark_unread_from(&self, id: i64) {
        {
            let mut shown = locked(&self.inner.shown);
            let marker = shown.read.hold();
            if shown.unread_before.is_none() {
                shown.unread_before = Some((marker, shown.unread_from));
            }
            shown.unread_from = id - 1;
            self.inner.relayout(&mut shown, false, false);
        }
        // The conversation's other view (the call window's Chat inspector, or the main window) moves it too.
        self.driver.move_line(id - 1);
        self.driver.send(Command::MarkUnreadFrom { id });
    }

    /// The person came back to the conversation: what is on screen reads it again.
    pub fn came_back(&self) {
        let mut shown = locked(&self.inner.shown);
        shown.read.release();
        shown.unread_before = None;
    }

    /// Undo after Mark Unread from Here, as Linux's toast's Undo: the line and the read marker go back to where they
    /// were, and what is on screen reads again. False when there is nothing to take back (the person wrote or came
    /// back since).
    pub fn undo_mark_unread(&self) -> bool {
        let marker = {
            let mut shown = locked(&self.inner.shown);
            let Some((marker, line)) = shown.unread_before.take() else { return false };
            shown.unread_from = line;
            shown.read.release();
            self.inner.relayout(&mut shown, false, false);
            drop(shown);
            self.driver.move_line(line);
            marker
        };
        self.driver.send(Command::MoveReadMarker { to: marker });
        true
    }

    /// Remind Me: Talk notifies the account about the message at `at` (seconds since the epoch). Where the server has
    /// reminders ([`Conversation::has_feature`] `remind-me-later`).
    pub async fn set_reminder(&self, id: i64, at: i64) -> Result<(), BridgeError> {
        let (client, token) = (self.inner.session.client.clone(), self.inner.token.clone());
        cancellable(None, async move { Ok(client.set_reminder(&IntentTicket::person(), &token, id, at).await.map(|_| ())?) }).await
    }

    /// What the person may do to a message now (`vox_core::allowed`), for its menu: asked as the menu opens, so it
    /// follows the conversation's permissions as they change. Nothing for a message not held.
    pub fn actions(&self, id: i64) -> MessageActions {
        let Some(conversation) = self.inner.account.conversation(&self.inner.token) else { return MessageActions::default() };
        let here = vox_core::allowed::Here::of(&conversation, &self.inner.session.talk());
        let shown = locked(&self.inner.shown);
        let Some(message) = held_messages(&shown.items).find(|message| message.id == id) else { return MessageActions::default() };
        let own = message.actor_type == talk_api::chat::ActorType::Users && message.actor_id == self.inner.own_user;
        let mut actions = MessageActions::from(here.message(message, own, vox_core::now_seconds()));
        // As Linux's menu: on others' messages, where the server keeps a read marker.
        actions.mark_unread = vox_core::timeline::offers_unread_from_here(message, &self.inner.own_user) && self.inner.session.talk().has("chat-read-marker");
        actions
    }

    /// The quick reactions to offer: the person's most used, then Talk's usual ones.
    pub fn quick_reactions(&self) -> Vec<String> {
        let shown = locked(&self.inner.shown);
        vox_core::timeline::quick_reactions(held_messages(&shown.items), &vox_core::timeline::DEFAULT_REACTIONS, 6)
    }

    /// Who reacted to a message with `emoji`, as the chip's tooltip says it ("You, Bob and Carol").
    pub async fn who_reacted(&self, id: i64, emoji: String) -> Result<String, BridgeError> {
        let inner = self.inner.clone();
        cancellable(None, async move {
            let message = held_messages(&locked(&inner.shown).items).find(|message| message.id == id).cloned();
            let Some(message) = message else { return Ok(String::new()) };
            let known = locked(&inner.shown).who_reacted.get(&message).cloned();
            let reactions = match known {
                Some(reactions) => reactions,
                None => {
                    let reactions = inner.session.client.reactions(&inner.token, id, None).await?;
                    locked(&inner.shown).who_reacted.insert(&message, reactions.clone());
                    reactions
                }
            };
            let reactors = reactions.0.get(&emoji).cloned().unwrap_or_default();
            Ok(vox_core::reactions::names(&reactors, &inner.own_user))
        })
        .await
    }

    /// A file's preview from the server, at about `width` by `height` pixels.
    pub async fn file_preview(&self, file_id: String, width: u32, height: u32) -> Result<Vec<u8>, BridgeError> {
        let client = self.inner.session.client.clone();
        cancellable(None, async move { Ok(client.file_preview(&file_id, width, height).await?) }).await
    }

    /// A file's picture for its tile, at about `width` by `height` pixels: the server's preview, or for a HEIF picture
    /// without one (`FileView::decoded_here`), the file itself, fetched into `folder` as [`Conversation::download`]
    /// keeps it (so Quick Look then fetches nothing), for the app to decode.
    pub async fn file_picture(&self, file: FileView, width: u32, height: u32, folder: String) -> Result<Vec<u8>, BridgeError> {
        if !file.decoded_here {
            return self.file_preview(file.id, width, height).await;
        }
        let path = self.download(file, folder).await?;
        cancellable(None, async move {
            tokio::fs::read(&path)
                .await
                .map_err(|error| BridgeError::of(talk_api::Error::Local { what: "reading a downloaded picture", source: error }))
        })
        .await
    }

    /// A link card's picture.
    pub async fn link_picture(&self, url: String) -> Result<Vec<u8>, BridgeError> {
        let client = self.inner.session.client.clone();
        cancellable(None, async move { Ok(client.preview_picture(&url).await?) }).await
    }

    /// A person's picture at `size` pixels (64, 128, 256, 512).
    pub async fn user_picture(&self, user_id: String, size: u32, dark: bool) -> Result<PictureData, BridgeError> {
        let client = self.inner.session.client.clone();
        let bytes = cancellable(None, async move { Ok(client.user_avatar(&user_id, size, dark).await?) }).await?;
        Ok(PictureData::of(bytes))
    }

    /// Downloads a file of the conversation into `folder` (the app's cache), under its name: the file's path there.
    /// Kept while it is there, so a second Quick Look or Save fetches nothing.
    pub async fn download(&self, file: FileView, folder: String) -> Result<String, BridgeError> {
        let client = self.inner.session.client.clone();
        let user_id = self.inner.session.account.user_id.clone();
        cancellable(None, async move {
            let own = std::path::Path::new(&folder).join(sanitized(&file.id));
            let target = own.join(sanitized(&file.name));
            if file.size.is_some_and(|size| std::fs::metadata(&target).is_ok_and(|metadata| metadata.len() == size)) {
                return Ok(target.to_string_lossy().to_string());
            }
            let local = |error: std::io::Error| BridgeError::of(talk_api::Error::Local { what: "keeping a downloaded file", source: error });
            std::fs::create_dir_all(&own).map_err(local)?;
            let partial = own.join(format!(".{}.part", sanitized(&file.name)));
            let mut writer = tokio::fs::File::create(&partial).await.map_err(local)?;
            client.download_to(&user_id, &file.path, &mut writer, |_| {}).await.map_err(BridgeError::of)?;
            drop(writer);
            std::fs::rename(&partial, &target).map_err(local)?;
            Ok(target.to_string_lossy().to_string())
        })
        .await
    }

    /// The link to a message in Talk's web app.
    pub fn message_link(&self, id: i64) -> String {
        format!("{}#message_{id}", self.inner.session.client.conversation_link(&self.inner.token))
    }
}

/// A name safe as one path component: no separators, not `.` or `..`.
pub(crate) fn sanitized(name: &str) -> String {
    let cleaned: String = name.chars().map(|character| if matches!(character, '/' | '\\' | '\0') { '_' } else { character }).collect();
    match cleaned.trim() {
        "" | "." | ".." => "file".to_string(),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_the_server_stay_one_path_component() {
        assert_eq!(sanitized("../etc/passwd"), ".._etc_passwd");
        assert_eq!(sanitized(".."), "file");
        assert_eq!(sanitized("Report.pdf"), "Report.pdf");
    }

    fn shown(read_from: i64) -> Shown {
        Shown {
            rows: Vec::new(),
            members: Vec::new(),
            next_id: 0,
            items: Vec::new(),
            has_older: true,
            last_common_read: None,
            unread_from: 0,
            read: ReadMarker::new(read_from),
            seen_threads: vox_core::threads::Seen::new(read_from),
            unread_before: None,
            pins: None,
            pins_seen: 0,
            pin_hidden: 0,
            pin_shown: None,
            who_reacted: vox_core::reactions::WhoReacted::new(),
            settings_seen: 0,
            thread_pages: Default::default(),
        }
    }

    #[test]
    fn mark_unread_in_another_view_holds_this_ones_marks_too() {
        // Seen up to 20 here; the other view marked it unread from 11, and the server took 10.
        let mut other = shown(20);
        assert_eq!(marked_unread(&mut other, 10), None, "no Undo here: the other view asked");
        assert!(other.read.is_held() && other.read.to_send().is_none(), "what this view shows does not read it again");
        other.read.release();
        assert_eq!(other.read.to_send(), Some(20), "coming back reads it again");

        let mut asking = shown(20);
        asking.unread_before = Some((asking.read.hold(), 0));
        assert_eq!(marked_unread(&mut asking, 10), Some(20), "Undo goes back to the marker before");
    }

    #[test]
    fn a_draft_from_the_other_view_is_followed_but_not_into_an_edit() {
        let draft = vox_core::drafts::Draft {
            text: "Lunch @ben?".into(),
            reply_to: Some(7143),
            reply_label: Some("Ben: Plans".into()),
            mentions: vec![vox_core::drafts::DraftMention { text: "@ben".into(), name: "Ben".into() }],
            ..Default::default()
        };
        let mut context = vox_core::composer::Context::default();
        let (parts, bar) = follow_draft(&mut context, &draft).unwrap();
        assert_eq!(
            parts,
            [
                crate::composer::ComposerPart::Text { text: "Lunch ".into() },
                crate::composer::ComposerPart::Mention { text: "@ben".into(), name: "Ben".into() },
                crate::composer::ComposerPart::Text { text: "?".into() },
            ]
        );
        assert_eq!(context.reply.as_ref().map(|reply| reply.id), Some(7143), "the reply being written follows");
        assert!(bar.is_some_and(|bar| bar.contains("Ben: Plans")));

        let mut editing = vox_core::composer::Context { reply: None, editing: Some(7150) };
        assert_eq!(follow_draft(&mut editing, &draft), None, "an edit stays in its view");
        assert_eq!(editing.editing, Some(7150));
    }

    #[test]
    fn text_becomes_one_line() {
        assert_eq!(one_line("one\n two\tthree "), "one two three");
    }

    fn talk() -> talk_api::capabilities::TalkCapabilities {
        talk_api::capabilities::TalkCapabilities {
            version: "25.0.10".into(),
            features: ["threads", "private-reply"].iter().map(|feature| feature.to_string()).collect(),
            chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::Value::Null,
        }
    }

    fn here(kind: u8) -> vox_core::allowed::Here {
        let conversation: talk_api::conversations::Conversation = serde_json::from_value(serde_json::json!({
            "id": 1, "token": "group", "type": kind, "displayName": "Plans", "participantType": 3, "permissions": 502, "lastActivity": 1
        }))
        .unwrap();
        vox_core::allowed::Here::of(&conversation, &talk())
    }

    fn message(actor: &str) -> talk_api::chat::Message {
        serde_json::from_value(serde_json::json!({ "id": 7143, "token": "group", "actorType": "users", "actorId": actor,
            "actorDisplayName": "Ben", "timestamp": 1, "messageType": "comment", "message": "Lunch?", "isReplyable": true }))
        .unwrap()
    }

    #[test]
    fn reply_privately_starts_on_another_users_group_message() {
        let start = private_reply_start(&here(2), &message("ben"), "ann", 2).unwrap();
        assert_eq!(start, PrivateReplyStart { author: "ben".into(), message_id: 7143, from: "group".into(), label: "Ben: Lunch?".into() });
        assert!(private_reply_start(&here(2), &message("ann"), "ann", 2).is_none(), "not on one's own message");
        assert!(private_reply_start(&here(1), &message("ben"), "ann", 2).is_none(), "not in a one-to-one");
    }

    #[test]
    fn a_private_replys_quote_opens_the_group() {
        let reply: talk_api::chat::Message = serde_json::from_value(serde_json::json!({ "id": 7146, "token": "one", "actorType": "users",
            "actorId": "ann", "timestamp": 2, "messageType": "comment", "message": "Yes", "parent": { "id": 7145, "token": "group",
            "actorType": "users", "actorId": "ben", "actorDisplayName": "Ben", "timestamp": 1, "messageType": "comment", "message": "Lunch?",
            "metaData": { "replyToMessageId": 7143, "replyToConversationToken": "group", "replyToConversationName": "Plans" } } }))
        .unwrap();
        assert_eq!(quoted_place_of(&reply), Some(QuotedPlace { token: "group".into(), message_id: 7143, author_line: "Ben in Plans".into() }));
        assert_eq!(quoted_place_of(&message("ben")), None, "no quote");
    }
}
