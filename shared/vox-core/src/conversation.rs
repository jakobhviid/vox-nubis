//! The open conversation while it shows (ARCHITECTURE.md, "The conversation's driver"): its [`ChatSession`] run one
//! command at a time, waiting for new messages, the outbox sent in order with a file's upload beside the other
//! commands, the person's changes kept against pages that crossed them, link previews, the cache of its runs of
//! messages, and the chat's signaling session for typing and for the session's state (looking or not). Every
//! platform's timeline runs on it, so they behave alike.
//!
//! **The shape**, as [`crate::driver::AccountDriver`]'s: [`ConversationDriver`] takes the person's commands
//! ([`Command`]) and the platform's inputs (the window shows or not, the composer changed), does the requests on a
//! tokio runtime the platform gives it, and tells the platform what changed through [`ConversationPlatform::event`],
//! from the runtime's threads: a new [`Snapshot`] of the timeline after each change, typing, previews, read marks, and
//! what failed. The platform lays the snapshot out ([`crate::rows::layout`]) and draws it.
//!
//! **More than one view** (the main window's timeline and the call window's chat): one driver runs the conversation
//! for all of them, each view with its own handle ([`ConversationDriver::join`], [`OpenConversations`]), and
//! `crate::views` decides who hears what and keeps the draft and the "New Messages" line they share.
//!
//! **What stays the platform's:** what is on screen, and so what has been seen, which each view tells the account's
//! driver (`AccountDriver::saw`: the read state is the store's, one for every view, `store::read`); where the view
//! scrolls; the "New Messages" line's place; files as the platform's own references ([`FileReferences`]) and what it makes of a
//! picture before it is sent ([`ConversationPlatform::prepare_file`]).

use talk_api::IntentTicket;
use crate::drafts::Draft;
use crate::driver::Session;
use crate::failure::{Action, Failure, Kind};
use crate::files::AccountFiles;
use crate::i18n::{fill, tr};
use crate::links::PreviewState;
use crate::rows::{items_of, Item};
use crate::session::{ChatSession, FileReferences, SendOutcome};
use crate::timeline::{Gap, GapEdge, Outgoing, OutgoingContent, OutgoingState, Timeline};
use crate::typing::Typing;
use crate::updates::ChatWait;
use crate::views::{ViewId, Views};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, Instant};
use talk_api::chat::ChatPage;
use talk_api::Client;
use tokio::runtime::Handle;

/// How many messages a page holds: the newest at the start, an older page, a page into a gap.
const PAGE: u32 = 60;
/// How many messages each side of one gone to are loaded ([`Command::Reveal`]).
const AROUND: u32 = 30;
/// How often the outbox is tried again while it holds anything.
const FLUSH_EVERY: Duration = Duration::from_secs(10);

/// What the person asks of the open conversation.
#[derive(Debug)]
pub enum Command {
    /// The newest messages again (the driver loads them as it starts).
    LoadLatest,
    LoadOlder,
    /// `reply_from`: with `reply_to`, a private reply's group conversation, where the message it answers is
    /// (`vox_core::private_reply`).
    SendText { text: String, reply_to: Option<i64>, reply_from: Option<String> },
    /// A file, as the platform's reference to it ([`FileReferences`]), with its name.
    SendFile { source: String, name: String, reply_to: Option<i64>, reply_from: Option<String> },
    /// A voice message the app recorded (`vox_core::voice_recording`), sent as it is, as Talk's voice message type.
    SendVoiceMessage { source: String, name: String, reply_to: Option<i64>, reply_from: Option<String> },
    Edit { id: i64, text: String },
    Delete { id: i64 },
    React { id: i64, emoji: String },
    Pin { id: i64, pinned: bool },
    Retry { reference_id: String },
    Discard { reference_id: String },
    /// Edit on a pending or failed message: it comes out of the outbox into the composer, if it has not left.
    TakeBack { reference_id: String },
    Preview { id: i64 },
    /// Show a message not shown: open the thread it is folded into, or load the messages around it.
    Reveal { id: i64 },
    /// A thread opened under its first message (its replies fetched as needed), or closed.
    OpenThread { id: i64, open: bool },
    /// A page into a gap, from the side the person scrolls from.
    FillGap { gap: Gap, edge: GapEdge },
}

/// The timeline as it is after a change.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub items: Vec<Item>,
    pub has_older: bool,
    pub last_common_read: Option<i64>,
    /// The newest message the server gave (`Timeline::read_to`), for the read state: none before it gave anything.
    pub read_to: Option<i64>,
    /// The answer to [`Command::FillGap`]: the view keeps the person's place as the page comes in beside the gap.
    pub filled_gap: bool,
    /// The runs as last seen, from the cache, shown while the server's come (the first snapshot only).
    pub cached: bool,
}

fn snapshot(timeline: &Timeline) -> Snapshot {
    Snapshot { items: items_of(timeline), has_older: timeline.has_older(), last_common_read: timeline.last_common_read(), read_to: timeline.read_to(), filled_gap: false, cached: false }
}

/// What the driver tells the platform.
#[derive(Clone, Debug)]
pub enum ConversationEvent {
    /// The timeline changed.
    Timeline(Snapshot),
    /// Who is typing, as the line under the messages says it; empty for nobody.
    Typing(String),
    /// A message's link preview, after [`Command::Preview`]: `None` when it has none.
    Preview { id: i64, state: Option<PreviewState> },
    /// Something the person asked for failed: the words to show ([`crate::failure`]).
    Problem(String),
    /// A problem told before, a failure of the connection, is over: the server answers again. The app takes its
    /// words away where they still show.
    ProblemOver(String),
    /// The conversation as the store has it changed (its fields, what the person may do there, its pin), from a list,
    /// a fetch of it alone (the driver marks it stale after a refusal) or an intent: the views draw it again from the
    /// account's driver (`AccountDriver::open_view`), never from a copy of their own (docs/store.md, F6).
    Changed,
    /// A change the server took, said in passing.
    Done(&'static str),
    /// The conversation's read state in the store changed (what was seen, the marker, a thread's replies, from any
    /// view or another device): the views draw it again from `AccountDriver::reading`.
    ReadChanged,
    /// The server refused the credential: the driver stopped.
    SignedOut,
    /// The conversation is gone: deleted, or the account removed from it.
    Gone,
    /// A pending or failed message taken back out of the outbox, to change in the composer.
    TakenBack { text: String, reply_to: Option<i64>, reply_from: Option<String> },
    /// An upload's progress: bytes sent of the whole.
    Progress { reference_id: String, done: u64, total: u64 },
    /// After [`Command::Reveal`]: whether the message is held now; `None` when the server cannot load around it.
    Revealed { id: i64, found: Option<bool> },
    /// An edit the server did not take, and why: its text goes back where nothing typed is lost.
    EditFailed { id: i64, text: String, reason: String },
    /// Another view of the conversation changed the draft (its text, the reply being written): this view's composer
    /// follows ([`ConversationDriver::set_draft`]).
    Draft(Draft),
    /// Another view moved the "New Messages" line: it goes after this message ([`ConversationDriver::move_line`]).
    Line(i64),
}

/// What the conversation's driver tells the account's store (docs/store.md, stage 4a), so no platform passes it on:
/// each timeline before the views draw it, the read marker writing set, and that the conversation is stale. The
/// account's driver gives it ([`OpenConversations`], `AccountDriver::watch_views`).
pub trait ConversationStore: Send + Sync + 'static {
    /// The timeline changed: the store takes what it needs of it (its read state, the row's newest message, the
    /// pins, what marks the conversation stale), before any view lays it out.
    fn held(&self, token: &str, snapshot: &Snapshot);
    /// Writing in the conversation read it up to `marker`: the server took it.
    fn read_by_writing(&self, token: &str, marker: i64);
    /// The server refused something for what the person may do here, the chat says the conversation is gone, or the
    /// server answers again after a failure of the connection: the store fetches the conversation alone, and every
    /// view follows it ([`ConversationEvent::Changed`]).
    fn stale(&self, token: &str);
}

/// A file made ready to queue ([`ConversationPlatform::prepare_file`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreparedFile {
    pub source: String,
    pub name: String,
    pub size: Option<u64>,
}

/// What only the platform knows, and where the driver's events go.
pub trait ConversationPlatform: Send + Sync + 'static {
    /// Something changed. Called on the driver's runtime: take it to the platform's own thread.
    fn event(&self, event: ConversationEvent);
    /// Whether the person lets others see that they type (the app's setting; the server's typing privacy is the
    /// driver's to check).
    fn sends_typing(&self) -> bool {
        true
    }
    /// A file about to be queued, made ready: a large picture made smaller where the person wants that, its size.
    /// Called on a thread that may block. The default sends it as it is.
    fn prepare_file(&self, source: &str, name: &str, files: &dyn FileReferences) -> PreparedFile {
        let size = files.open(source).ok().and_then(|path| std::fs::metadata(path).ok()).map(|metadata| metadata.len());
        files.release(source);
        PreparedFile { source: source.to_string(), name: name.to_string(), size }
    }
    /// A queued file was posted: what the platform made for it (a smaller copy) may go.
    fn file_sent(&self, _source: &str) {}
}

/// What the driver is told as it opens.
pub struct Opening {
    /// Link previews looked up from this computer where the server gives none (the person's setting).
    pub local_previews: bool,
    /// Whether the window shows, for how long a wait for new messages lasts and the session's state.
    pub shown: bool,
}

/// The chat's signaling session, for typing: this client's session and the others in the conversation.
struct Signaling {
    own: Option<String>,
    /// The others' sessions, with their user ids.
    sessions: Vec<(String, String)>,
    /// With the HPB, messages go over its connection rather than Talk's internal signaling.
    hpb: Option<talk_api::hpb::HpbSender>,
    /// Whether the person is looking (`crate::attention`, for `session_state`).
    attention: crate::attention::Attention,
}

/// What the driver's handle and its tasks share.
struct Shared {
    signaling: Mutex<Signaling>,
    typing: Mutex<Typing>,
    /// Told when the session's own or the person's looking changes, for `session_state`.
    state_changed: tokio::sync::Notify,
    chat_wait: Mutex<ChatWait>,
    /// Told when the window shows again: the wait in flight is given up for one that answers at once.
    wake: tokio::sync::Notify,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the command task takes: the person's, and its own.
enum Work {
    /// A view's command, and which view asked.
    Person(Command, ViewId),
    /// New messages from waiting, and when they arrived.
    Apply { page: ChatPage, received: Instant },
    /// The server no longer has the conversation for this account (its chat answers 404).
    Gone,
    /// Waiting for new messages is answered again after it failed: the connection is back.
    Reachable,
    /// A session said it started or stopped typing.
    Typing { session: String, typing: bool },
    /// One's own typing started: the typing deadline is looked at again.
    TypingChanged,
    /// The view closed: the task ends, once a file on its way is sent.
    Close,
}

/// A file on its way, which runs beside the other commands so a reaction or an edit does not wait for it: its outbox
/// entry's reference, the file's own reference, and the upload.
struct Uploading {
    reference_id: String,
    source: String,
    upload: std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), talk_api::files::AttachFailure>> + Send>>,
}

struct Inner {
    runtime: Handle,
    token: String,
    client: Client,
    typing_client: Client,
    may_send_typing: bool,
    /// The places the conversation shows, and what they share (`crate::views`).
    views: Arc<Views>,
    commands: tokio::sync::mpsc::UnboundedSender<Work>,
    alive: Arc<AtomicBool>,
    /// Told when the view closes, so the chat's signaling session stops waiting and leaves the conversation at once.
    closing: Arc<tokio::sync::Notify>,
    /// Closed (its senders dropped) once the chat's signaling session has left the conversation and the command task
    /// has written the cache.
    left: tokio::sync::watch::Receiver<()>,
    shared: Arc<Shared>,
}

impl Inner {
    fn close(&self) {
        if self.alive.swap(false, Ordering::Relaxed) {
            self.closing.notify_one();
            self.shared.state_changed.notify_one();
            let _ = self.commands.send(Work::Close);
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.close();
    }
}

/// One view's hold on the open conversation: closed (or dropped), the view hears nothing more, and the conversation
/// closes with its last view.
struct ViewHandle {
    id: ViewId,
    inner: Arc<Inner>,
}

impl ViewHandle {
    fn close(&self) {
        if self.inner.views.contains(self.id) {
            let last = self.inner.views.remove(self.id);
            if last {
                self.inner.close();
            } else {
                // The conversation shows and types as the views left do.
                self.inner.views.set_shown(self.id, false);
                set_looking(&self.inner.shared, self.inner.views.looking());
            }
        }
    }
}

impl Drop for ViewHandle {
    fn drop(&mut self) {
        self.close();
    }
}

/// The open conversation while it shows, as one view has it: the conversation runs once however many views show it
/// ([`ConversationDriver::join`], [`OpenConversations`]; ARCHITECTURE.md, "One conversation in two places"). Cheap to
/// clone: every clone is the same view; the last one dropped closes it, as [`ConversationDriver::close`] does.
#[derive(Clone)]
pub struct ConversationDriver {
    view: Arc<ViewHandle>,
}

impl ConversationDriver {
    /// Opens `token` for `session`: shows the cached newest messages at once, loads the server's, waits for new
    /// ones, joins the chat's signaling session for typing, and sends what the outbox kept. Its files are
    /// `account_files`'; a queued file is read through `files`.
    pub fn open(
        runtime: Handle,
        platform: Arc<dyn ConversationPlatform>,
        files: Arc<dyn FileReferences>,
        account_files: AccountFiles,
        session: &Session,
        token: &str,
        opening: Opening,
    ) -> Self {
        Self::open_with(runtime, platform, files, account_files, session, token, opening, None)
    }

    /// [`ConversationDriver::open`], telling `store` what the driver learns ([`ConversationStore`]).
    #[allow(clippy::too_many_arguments)]
    fn open_with(
        runtime: Handle,
        platform: Arc<dyn ConversationPlatform>,
        files: Arc<dyn FileReferences>,
        account_files: AccountFiles,
        session: &Session,
        token: &str,
        opening: Opening,
        store: Option<Arc<dyn ConversationStore>>,
    ) -> Self {
        let talk = session.talk();
        let account = session.account.key();
        let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
        let alive = Arc::new(AtomicBool::new(true));
        let closing = Arc::new(tokio::sync::Notify::new());
        let (signaling_on, left) = tokio::sync::watch::channel(());
        let views = Arc::new(Views::new(platform, opening.shown, token, store));
        let shared = Arc::new(Shared {
            signaling: Mutex::new(Signaling {
                own: None,
                sessions: Vec::new(),
                hpb: None,
                attention: crate::attention::Attention::new(opening.shown, opening.shown, Instant::now()),
            }),
            typing: Mutex::new(Typing::new()),
            state_changed: tokio::sync::Notify::new(),
            chat_wait: Mutex::new(ChatWait::new(opening.shown)),
            wake: tokio::sync::Notify::new(),
        });
        let mut chat = ChatSession::new(session.client.clone(), talk.clone(), session.capabilities.reference_api, &session.account.user_id, token);
        chat.set_local_previews(opening.local_previews);
        // The runs as last seen show at once, with their gaps, laid out as the timeline lays them out (threads
        // folded); the server's answers replace them (`Timeline::restore`).
        chat.timeline_mut().restore(account_files.cached_timeline(&account, token));
        if !chat.timeline().entries().is_empty() {
            let mut first = snapshot(chat.timeline());
            first.cached = true;
            views.tell(ConversationEvent::Timeline(first), None);
        }
        // Clones of the signaling client share its cookies, and so its Nextcloud session and Talk session.
        let typing_client = session.client.fresh_session();
        let cursor = Arc::new(Mutex::new((None, None)));
        let task = CommandTask {
            client: session.client.clone(),
            typing_client: typing_client.clone(),
            chat,
            commands: receiver,
            platform: views.clone(),
            asker: None,
            files,
            cursor: cursor.clone(),
            store: account_files,
            account,
            shared: shared.clone(),
            cache_written: Vec::new(),
            cache_due: false,
            cache_kept: None,
            closed: Some(signaling_on.clone()),
        };
        runtime.spawn(task.run());
        let _ = commands.send(Work::Person(Command::LoadLatest, 0));
        runtime.spawn(wait_for_messages(session.client.clone(), token.to_string(), commands.clone(), cursor, alive.clone(), shared.clone(), session.network.clone()));
        if talk.has("session-state") {
            runtime.spawn(session_state(typing_client.clone(), token.to_string(), alive.clone(), closing.clone(), shared.clone()));
        }
        let stop = Stop { alive: alive.clone(), closing: closing.clone(), _signaling_on: signaling_on };
        runtime.spawn(typing_signaling(typing_client.clone(), token.to_string(), stop, shared.clone(), commands.clone()));
        let inner = Inner {
            runtime,
            token: token.to_string(),
            client: session.client.clone(),
            typing_client,
            may_send_typing: !talk.chat.typing_privacy_private,
            views,
            commands,
            alive,
            closing,
            left,
            shared,
        };
        Self { view: Arc::new(ViewHandle { id: 0, inner: Arc::new(inner) }) }
    }

    /// Another view of this open conversation (the call window's chat beside the main window's timeline): it hears
    /// the timeline and the typing line as they are at once, from the caller's thread, then what every view hears,
    /// and the answers to its own commands (`crate::views`). Its draft is [`ConversationDriver::draft`] where a view
    /// wrote one, and its "New Messages" line [`ConversationDriver::line`].
    pub fn join(&self, platform: Arc<dyn ConversationPlatform>, shown: bool) -> Self {
        Self::joined(self.view.inner.clone(), platform, shown)
    }

    fn joined(inner: Arc<Inner>, platform: Arc<dyn ConversationPlatform>, shown: bool) -> Self {
        let id = inner.views.add(platform, shown);
        inner.views.set_shown(id, shown);
        set_looking(&inner.shared, inner.views.looking());
        Self { view: Arc::new(ViewHandle { id, inner }) }
    }

    fn inner(&self) -> &Inner {
        &self.view.inner
    }

    pub fn token(&self) -> &str {
        &self.inner().token
    }

    /// The account's client, for what the view asks beside the timeline (who reacted, a file's preview).
    pub fn client(&self) -> &Client {
        &self.inner().client
    }

    /// Does what the person asked; what it changes comes as events, the answers to this view alone.
    pub fn send(&self, command: Command) {
        let _ = self.inner().commands.send(Work::Person(command, self.view.id));
    }

    /// Closes this view: it hears nothing more. With the last view the conversation closes: the waiting stops, the
    /// chat's signaling session leaves, and the command task ends once a file on its way is sent.
    pub fn close(&self) {
        self.view.close();
    }

    /// Whether this view is open (not closed, and the conversation not closed under it).
    pub fn is_open(&self) -> bool {
        self.inner().alive.load(Ordering::Relaxed) && self.inner().views.contains(self.view.id)
    }

    /// This view's composer changed what it holds (its text, the reply being written; `Context::draft`): the other
    /// views' composers follow ([`ConversationEvent::Draft`]). The platform keeps the draft where it keeps drafts, as
    /// with one view.
    pub fn set_draft(&self, draft: Draft) {
        self.inner().views.set_draft(self.view.id, draft);
    }

    /// The draft as a view of this conversation last wrote it, for a view opening beside another; `None` when none
    /// wrote one while it was open, and the platform's kept draft stands.
    pub fn draft(&self) -> Option<Draft> {
        self.inner().views.draft()
    }

    /// The "New Messages" line, after this message: the conversation's as its first view placed it, so a view opened
    /// beside it later shows the same line; `proposed` (from the conversation as the list has it) when this is the
    /// first.
    pub fn line(&self, proposed: i64) -> i64 {
        self.inner().views.line(proposed)
    }

    /// This view moved the "New Messages" line (Mark Unread from Here, its Undo): the other views follow
    /// ([`ConversationEvent::Line`]).
    pub fn move_line(&self, after: i64) {
        self.inner().views.move_line(self.view.id, after);
    }

    /// Done once the chat's signaling session, closed with the view, has left the conversation (or never joined), and
    /// the cache is written, for Quit to wait on: otherwise Talk would list it in the conversation until the session
    /// expires, and the cache would miss what changed in the last few seconds.
    /// With more than one view, done once the last has closed.
    pub fn left(&self) -> impl std::future::Future<Output = ()> + Send + 'static {
        let mut left = self.inner().left.clone();
        async move { while left.changed().await.is_ok() {} }
    }

    /// The window shows or not (minimised, hidden, closed into the background): a wait for new messages is shorter
    /// while it shows, and one in flight is given up when it shows again (`ChatWait`); the session's state follows
    /// ([`crate::attention`]): inactive at once while it does not show, so Talk notifies the person (on their phone
    /// too) as it does for a hidden browser tab. With more than one view, the conversation shows while any of them
    /// does.
    pub fn set_shown(&self, shown: bool) {
        let inner = self.inner();
        inner.views.set_shown(self.view.id, shown);
        set_looking(&inner.shared, inner.views.looking());
    }

    /// The view's window has the focus or not: shown without it, the session turns inactive a minute later
    /// ([`crate::attention`]), as Talk web's does. A view starts focused while it shows.
    pub fn set_focused(&self, focused: bool) {
        let inner = self.inner();
        inner.views.set_focused(self.view.id, focused);
        set_looking(&inner.shared, inner.views.looking());
    }

    /// The composer changed: `has_text` is whether anything but spaces is in it. The others hear that this client
    /// types, or stopped, where the person and the server allow it; with more than one view, while any composer has
    /// text.
    pub fn typed(&self, has_text: bool) {
        let inner = self.inner();
        let any = inner.views.typed(self.view.id, has_text);
        if !inner.may_send_typing || !inner.views.sends_typing() {
            return;
        }
        let tell = lock(&inner.shared.typing).typed(any, Instant::now());
        if let Some(typing) = tell {
            self.tell_typing(typing);
            if typing {
                let _ = inner.commands.send(Work::TypingChanged);
            }
        }
    }

    fn tell_typing(&self, typing: bool) {
        let inner = self.inner();
        tell_typing(&inner.runtime, &inner.shared, &inner.typing_client, &inner.token, typing);
    }
}

/// Whether the conversation shows, in any of its views, and whether one that shows has the focus (`looking`, from
/// `Views::looking`): the wait follows the first, the session's state both.
fn set_looking(shared: &Shared, (shown, focused): (bool, bool)) {
    if lock(&shared.chat_wait).set_shown(shown) {
        shared.wake.notify_waiters();
    }
    let changed = lock(&shared.signaling).attention.set(shown, focused, Instant::now());
    if changed {
        shared.state_changed.notify_one();
    }
}

/// The account's open conversations, one driver each however many views show it (ARCHITECTURE.md, "One conversation
/// in two places"): the main window's timeline and the call window's chat of the same conversation share one
/// timeline, outbox, wait and signaling session. Kept by the platform per account; cheap to clone.
#[derive(Clone, Default)]
pub struct OpenConversations {
    open: Arc<Mutex<HashMap<String, Weak<Inner>>>>,
    /// The account's store, which each driver opened from here tells what it learns ([`ConversationStore`]).
    store: Arc<Mutex<Option<Arc<dyn ConversationStore>>>>,
}

impl OpenConversations {
    /// A view of `token`: another view of the driver open already ([`ConversationDriver::join`]), else the driver
    /// opened as [`ConversationDriver::open`] opens it. A driver of an earlier sign-in, closed, is not joined.
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        &self,
        runtime: Handle,
        platform: Arc<dyn ConversationPlatform>,
        files: Arc<dyn FileReferences>,
        account_files: AccountFiles,
        session: &Session,
        token: &str,
        opening: Opening,
    ) -> ConversationDriver {
        let shown = opening.shown;
        if let Some(inner) = self.alive(token) {
            return ConversationDriver::joined(inner, platform, shown);
        }
        // Opened without the map held: a cached timeline tells the store as it opens (`ConversationStore::held`), and
        // the store asks which conversations are open (`OpenConversations::tokens`).
        let store = lock(&self.store).clone();
        let driver = ConversationDriver::open_with(runtime, Arc::clone(&platform), files, account_files, session, token, opening, store);
        let mut open = lock(&self.open);
        if let Some(inner) = open.get(token).and_then(Weak::upgrade).filter(|inner| inner.alive.load(Ordering::Relaxed)) {
            // Another view opened it meanwhile: this one joins it, and the driver opened here closes as it drops.
            drop(open);
            return ConversationDriver::joined(inner, platform, shown);
        }
        open.insert(token.to_string(), Arc::downgrade(&driver.view.inner));
        driver
    }

    /// The driver open for `token`, where one is; the closed ones are forgotten.
    fn alive(&self, token: &str) -> Option<Arc<Inner>> {
        let mut open = lock(&self.open);
        open.retain(|_, inner| inner.upgrade().is_some_and(|inner| inner.alive.load(Ordering::Relaxed)));
        open.get(token).and_then(Weak::upgrade)
    }

    /// The account's store, which the drivers opened from now on tell what they learn. Given once, by the account's
    /// driver (`AccountDriver::watch_views`).
    pub fn attach(&self, store: Arc<dyn ConversationStore>) {
        *lock(&self.store) = Some(store);
    }

    /// The read state of `token` changed in the store: every view of it hears (`ConversationEvent::ReadChanged`).
    pub fn read_changed(&self, token: &str) {
        self.tell(token, ConversationEvent::ReadChanged);
    }

    /// The conversation `token` changed in the store: every view of it hears (`ConversationEvent::Changed`).
    pub fn changed(&self, token: &str) {
        self.tell(token, ConversationEvent::Changed);
    }

    fn tell(&self, token: &str, event: ConversationEvent) {
        let inner = lock(&self.open).get(token).and_then(Weak::upgrade);
        if let Some(inner) = inner.filter(|inner| inner.alive.load(Ordering::Relaxed)) {
            inner.views.tell(event, None);
        }
    }

    /// The conversations open in a view now.
    pub fn tokens(&self) -> Vec<String> {
        lock(&self.open).iter().filter(|(_, inner)| inner.upgrade().is_some_and(|inner| inner.alive.load(Ordering::Relaxed))).map(|(token, _)| token.clone()).collect()
    }

    /// Whether `token` is open in a view now.
    pub fn is_open(&self, token: &str) -> bool {
        lock(&self.open).get(token).and_then(Weak::upgrade).is_some_and(|inner| inner.alive.load(Ordering::Relaxed))
    }
}

/// Tells the others in the conversation that this client types or stopped: over the HPB's connection, or Talk's
/// internal signaling. Nothing when it has no session yet or nobody else is there.
fn tell_typing(runtime: &Handle, shared: &Shared, client: &Client, token: &str, typing: bool) {
    let (own, others, hpb) = {
        let signaling = lock(&shared.signaling);
        let own = signaling.own.clone();
        let others: Vec<String> = signaling.sessions.iter().map(|(session, _)| session.clone()).filter(|session| Some(session) != own.as_ref()).collect();
        (own, others, signaling.hpb.clone())
    };
    let (Some(own), false) = (own, others.is_empty()) else { return };
    let messages: Vec<_> = others.iter().map(|session| talk_api::signaling::PeerMessage::typing(session, typing)).collect();
    let client = client.clone();
    let token = token.to_string();
    runtime.spawn(async move {
        match hpb {
            Some(sender) => {
                for message in &messages {
                    let _ = sender.send(message).await;
                }
            }
            None => {
                let _ = client.send_signaling(&CHAT_SIGNALING, &token, &own, &messages).await;
            }
        }
    });
}

/// The command task: the session's commands one at a time, a snapshot after each.
struct CommandTask {
    chat: ChatSession,
    /// The account's client, to fetch the conversation again after a refusal.
    client: Client,
    commands: tokio::sync::mpsc::UnboundedReceiver<Work>,
    /// The conversation's views: what only the platform knows comes from the first, and what is told goes to those
    /// who hear it (`crate::views`).
    platform: Arc<Views>,
    /// The view whose command is being done, which hears its answers.
    asker: Option<ViewId>,
    files: Arc<dyn FileReferences>,
    /// The newest message seen and the common read, for the waiting task.
    cursor: Arc<Mutex<(Option<i64>, Option<i64>)>>,
    store: AccountFiles,
    account: String,
    shared: Arc<Shared>,
    /// The chat's signaling session's client, to tell the others that this client stopped typing.
    typing_client: Client,
    /// The cache as last written, so the same is not written again.
    cache_written: Vec<u8>,
    /// The timeline changed since the cache was written: it is written at the next tick, at most every
    /// [`FLUSH_EVERY`], and as the view closes, rather than at each change (PRINCIPLES.md, 14).
    cache_due: bool,
    /// The reading place's message the cache was last written around, so a place told after it writes it again.
    cache_kept: Option<i64>,
    /// Dropped once the cache is written as the view closes: [`ConversationDriver::left`] waits for it too.
    closed: Option<tokio::sync::watch::Sender<()>>,
}

impl CommandTask {
    /// Writes the cache, when the timeline or the place the conversation was left at changed since it was last
    /// written: its runs within the bound, the one around that place kept (`Timeline::cached_runs`).
    fn write_cache(&mut self) {
        let token = self.chat.token();
        let keep = self.store.reading_place(&self.account, token).map(|place| place.message_id);
        // A place told since the last write (the view left, the app quitting) changes which run is kept, though the
        // timeline did not change.
        if !self.cache_due && keep == self.cache_kept {
            return;
        }
        self.cache_due = false;
        self.cache_kept = keep;
        let runs = self.chat.timeline().cached_runs(keep);
        let bytes = crate::files::timeline_cache(&runs);
        if bytes == self.cache_written {
            return;
        }
        match self.store.cache_timeline(&self.account, token, &runs) {
            Ok(()) => self.cache_written = bytes,
            Err(error) => log::warn!("the conversation's cache was not written: {error}"),
        }
    }

    fn tell(&self, event: ConversationEvent) {
        self.platform.tell(event, self.asker);
    }

    fn save_outbox(&self) {
        let _ = self.store.save_outbox(&self.account, self.chat.token(), self.chat.timeline().outbox());
    }

    async fn run(mut self) {
        let token = self.chat.token().to_string();
        let outbox = self.store.outbox(&self.account, &token);
        self.chat.timeline_mut().restore_outbox(outbox);
        let mut flush = tokio::time::interval(FLUSH_EVERY);
        // Previews asked for before their message was loaded from the server (the view shows the cache first), or
        // whose request failed: asked again once the timeline changes, rather than answered with nothing for good.
        let mut held_previews: Vec<i64> = Vec::new();
        // When the server answered the person's own changes to a message (a reaction, an edit, a deletion, a pin).
        let mut answered: HashMap<i64, Instant> = HashMap::new();
        let mut uploading: Option<Uploading> = None;
        // The view closed while a file was on its way: the task ends once it is sent.
        let mut closing = false;
        let mut typing_line = String::new();
        // The words of a failure told and not yet over: the connection's, or the lobby's holding the messages back.
        let mut connection_problem: Option<String> = None;
        // A gap not filled for want of the connection: the view asks again once the next tick says so, not at once (it
        // asks as each snapshot shows the gap, which would be a loop of failed requests while offline).
        let mut gap_held = false;
        loop {
            let upload_done = async {
                match uploading.as_mut() {
                    Some(current) => current.upload.as_mut().await,
                    None => std::future::pending().await,
                }
            };
            let typing_deadline = lock(&self.shared.typing).next_deadline();
            let typing_due = async {
                match typing_deadline {
                    Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
                    None => std::future::pending().await,
                }
            };
            enum Next {
                Work(Work),
                Uploaded(Result<(), talk_api::files::AttachFailure>),
                Flush,
                TypingDue,
            }
            let next = tokio::select! {
                work = self.commands.recv(), if !closing => match work { Some(work) => Next::Work(work), None => break },
                result = upload_done => Next::Uploaded(result),
                _ = flush.tick() => Next::Flush,
                _ = typing_due => Next::TypingDue,
            };
            let mut changed = true;
            let mut filled_gap = false;
            let result: Result<(), Failure> = match next {
                Next::Uploaded(result) => {
                    let current = uploading.take().expect("an upload finished");
                    let posted = result.is_ok();
                    let outcome = self.chat.finish_upload(&current.reference_id, result);
                    self.files.release(&current.source);
                    if posted {
                        self.platform.file_sent(&current.source);
                    }
                    match outcome {
                        SendOutcome::Failed { reason, .. } => Err(self.not_sent(Action::SendFile, &reason)),
                        // Posted: the queue waits for its echo.
                        _ => Ok(()),
                    }
                }
                Next::Flush => {
                    self.write_cache();
                    if std::mem::take(&mut gap_held) {
                        let mut current = snapshot(self.chat.timeline());
                        current.filled_gap = true;
                        self.tell(ConversationEvent::Timeline(current));
                    }
                    let unloaded = self.chat.timeline().newest_seen().is_none() && connection_problem.is_some();
                    let result = if unloaded {
                        // Opened without the server, or in the lobby: its messages are asked for again until they come.
                        self.person(Command::LoadLatest, &mut changed, &mut answered, &mut held_previews, &mut uploading).await
                    } else if self.chat.timeline().outbox().is_empty() {
                        changed = false;
                        if connection_problem.is_some() {
                            // Nothing to send to find out: the conversation is asked for, so a failure told goes
                            // once the server answers, without waiting for the messages' wait to give up.
                            if self.client.conversation(self.chat.token()).await.is_ok() {
                                // The store fetches it on its clock, and the views follow.
                                self.refetch();
                                if let Some(text) = connection_problem.take() {
                                    self.tell(ConversationEvent::ProblemOver(text));
                                }
                            }
                        }
                        Ok(())
                    } else {
                        self.send_all(&mut uploading).await
                    };
                    if result.is_ok() && changed {
                        if let Some(text) = connection_problem.take() {
                            self.tell(ConversationEvent::ProblemOver(text));
                            if unloaded {
                                // The lobby may have opened: the view follows the conversation at once.
                                self.refetch();
                            }
                        }
                    }
                    result
                }
                Next::TypingDue | Next::Work(Work::TypingChanged) => {
                    changed = false;
                    let (_, stop) = lock(&self.shared.typing).expire(Instant::now());
                    if stop {
                        self.stop_typing();
                    }
                    Ok(())
                }
                Next::Work(Work::Typing { session, typing }) => {
                    changed = false;
                    lock(&self.shared.typing).heard(&session, typing, Instant::now());
                    Ok(())
                }
                Next::Work(Work::Reachable) => {
                    changed = false;
                    if let Some(text) = connection_problem.take() {
                        self.tell(ConversationEvent::ProblemOver(text));
                    }
                    Ok(())
                }
                Next::Work(Work::Gone) => {
                    changed = false;
                    self.tell(ConversationEvent::Gone);
                    // The store's fetch of it says whether it went (a 404 takes it out of the list).
                    self.refetch();
                    Ok(())
                }
                Next::Work(Work::Close) => {
                    self.write_cache();
                    self.closed = None;
                    if uploading.is_none() {
                        break;
                    }
                    closing = true;
                    changed = false;
                    Ok(())
                }
                Next::Work(Work::Apply { page, received }) => {
                    // A page that came before the answer to one of the person's own changes waited here behind it,
                    // and has the message as it was: the answer stays (`Timeline::apply_new_keeping`). Pages come in
                    // the order they arrived, so answers older than this one matter to none after it.
                    let keep: BTreeSet<i64> = answered.iter().filter(|(_, at)| **at > received).map(|(id, _)| *id).collect();
                    answered.retain(|_, at| *at > received);
                    let unconfirmed = self.chat.timeline().unconfirmed().len();
                    let applied = self.chat.timeline_mut().apply_new_keeping(page, &keep);
                    self.chat.told_echoes(unconfirmed);
                    // A page may bring only a new common read, which changes one's own messages' marks.
                    changed = !applied.is_empty();
                    Ok(())
                }
                Next::Work(Work::Person(command, view)) => {
                    self.asker = Some(view);
                    filled_gap = matches!(command, Command::FillGap { .. });
                    self.person(command, &mut changed, &mut answered, &mut held_previews, &mut uploading).await
                }
            };
            if filled_gap && result.as_ref().is_err_and(|failure| failure.kind.is_some_and(Kind::is_connection)) {
                filled_gap = false;
                gap_held = true;
            }
            {
                // Only forward: the waiting task may be ahead with pages still queued here.
                let mut cursor = lock(&self.cursor);
                cursor.0 = match (cursor.0, self.chat.timeline().newest_seen()) {
                    (Some(known), Some(seen)) => Some(known.max(seen)),
                    (known, seen) => known.or(seen),
                };
                cursor.1 = self.chat.timeline().last_common_read();
            }
            self.save_outbox();
            match result {
                Err(Failure { kind: Some(Kind::SignedOut), .. }) => {
                    self.tell(ConversationEvent::SignedOut);
                    break;
                }
                Err(Failure { text, kind }) => {
                    // A failure of the connection, or the lobby holding the messages back, is told once, until it
                    // is over (the outbox and the messages are tried every few seconds meanwhile).
                    let lingers = kind.is_some_and(|kind| kind.is_connection() || kind == Kind::Lobby);
                    let again = lingers && connection_problem.as_ref() == Some(&text);
                    if !again {
                        self.tell(ConversationEvent::Problem(text.clone()));
                    }
                    if lingers {
                        // One lingering failure gives way to another (the connection back, into the lobby).
                        if let Some(over) = connection_problem.replace(text).filter(|_| !again) {
                            self.tell(ConversationEvent::ProblemOver(over));
                        }
                    } else if let Some(over) = connection_problem.take() {
                        // The server answered, if only to refuse.
                        self.tell(ConversationEvent::ProblemOver(over));
                    }
                    if kind.is_some_and(Kind::is_refusal) && !again {
                        self.refetch();
                    }
                }
                Ok(()) => {}
            }
            if changed && !held_previews.is_empty() {
                for id in std::mem::take(&mut held_previews) {
                    if self.chat.timeline().message(id).is_none() {
                        held_previews.push(id);
                        continue;
                    }
                    // A failure now waits for the next change again.
                    match self.chat.preview_for(id).await {
                        Ok(state) => self.tell(ConversationEvent::Preview { id, state }),
                        Err(_) => held_previews.push(id),
                    }
                }
            }
            if changed {
                let mut current = snapshot(self.chat.timeline());
                current.filled_gap = filled_gap;
                self.cache_due = true;
                self.tell(ConversationEvent::Timeline(current));
            }
            // Who types, in words: after a change too, as a typing session's name may come with a message.
            let line = self.typing_line();
            if line != typing_line {
                typing_line = line.clone();
                self.tell(ConversationEvent::Typing(line));
            }
            self.asker = None;
            if closing && uploading.is_none() {
                break;
            }
        }
    }

    /// The line for who types now: each session by its user's name as their newest message gives it.
    fn typing_line(&self) -> String {
        let sessions: Vec<String> = lock(&self.shared.typing).sessions().cloned().collect();
        if sessions.is_empty() {
            return String::new();
        }
        let users = lock(&self.shared.signaling).sessions.clone();
        let items = items_of(self.chat.timeline());
        let display_name = |user: &str| {
            items.iter().rev().find_map(|item| match item {
                Item::Message(message) if message.actor_id == user && !message.actor_display_name.is_empty() => Some(message.actor_display_name.clone()),
                _ => None,
            })
        };
        let names: Vec<String> = sessions
            .iter()
            .map(|session| crate::typing::name(users.iter().find(|(known, _)| known == session).map(|(_, user)| user.as_str()), display_name))
            .collect();
        crate::typing::line(&names)
    }

    /// A message or file the outbox marked failed, with its reason (`failure::why`'s words, shown after "Not sent:"):
    /// the sentence to tell. The conversation is fetched again, as the refusal may be the person's permissions
    /// changing while it is open.
    fn not_sent(&self, action: Action, reason: &str) -> Failure {
        self.refetch();
        fill(tr("{failed}: {why}."), &[("failed", &action.failed()), ("why", &reason)]).into()
    }

    /// The conversation is stale after the server refused something for what the person may do there: the store
    /// fetches it alone, and every view follows what it says now ([`ConversationEvent::Changed`]).
    fn refetch(&self) {
        self.platform.stale();
    }

    fn stop_typing(&self) {
        tell_typing(&Handle::current(), &self.shared, &self.typing_client, self.chat.token(), false);
    }

    async fn person(
        &mut self,
        command: Command,
        changed: &mut bool,
        answered: &mut HashMap<i64, Instant>,
        held_previews: &mut Vec<i64>,
        uploading: &mut Option<Uploading>,
    ) -> Result<(), Failure> {
        match command {
            Command::LoadLatest => match self.chat.load_latest(PAGE).await {
                Err(error) if error.status() == Some(404) => {
                    self.tell(ConversationEvent::Gone);
                    // The store's fetch of it says whether it went (a 404 takes it out of the list).
                    self.refetch();
                    Ok(())
                }
                other => other.map(|_| ()).map_err(|error| Failure::of(Action::LoadMessages, &error)),
            },
            Command::LoadOlder => self.chat.load_older(PAGE).await.map(|_| ()).map_err(|error| Failure::of(Action::LoadMessages, &error)),
            Command::Reveal { id } => {
                let found = match self.chat.timeline().folded_into(id) {
                    Some(thread) => self.chat.set_thread_open(thread, true).await.map(|_| Some(true)),
                    None => match self.chat.load_around(id, AROUND).await {
                        Ok(Some(_)) => match self.chat.timeline().folded_into(id) {
                            // Loaded, and in a thread whose first message came with it: opened under it.
                            Some(thread) => self.chat.set_thread_open(thread, true).await.map(|_| Some(true)),
                            None => Ok(Some(self.chat.timeline().message(id).is_some())),
                        },
                        other => other.map(|_| None),
                    },
                };
                // The snapshot goes first, so the view has the message's row when it hears.
                self.tell(ConversationEvent::Timeline(snapshot(self.chat.timeline())));
                *changed = false;
                match found {
                    Ok(found) => {
                        self.tell(ConversationEvent::Revealed { id, found });
                        Ok(())
                    }
                    // Not loaded: it opens where it would without a gap (the browser, for a search hit).
                    Err(error) => {
                        self.tell(ConversationEvent::Revealed { id, found: None });
                        Err(Failure::of(Action::ShowMessage, &error))
                    }
                }
            }
            Command::OpenThread { id, open } => self.chat.set_thread_open(id, open).await.map(|_| ()).map_err(|error| Failure::of(Action::ShowThread, &error)),
            Command::FillGap { gap, edge } => self.chat.fill_gap(gap, edge, PAGE).await.map(|_| ()).map_err(|error| Failure::of(Action::LoadMessages, &error)),
            Command::SendText { text, reply_to, reply_from } => {
                let reference_id = self.chat.queue_text(&text, reply_to, false);
                if let Some(token) = reply_from {
                    self.chat.timeline_mut().set_reply_from(&reference_id, token);
                }
                // Kept on disk before anything goes out, so a crash or Quit loses nothing (PRINCIPLES.md, 1).
                self.save_outbox();
                self.tell(ConversationEvent::Timeline(snapshot(self.chat.timeline())));
                let sent = self.send_all(uploading).await;
                // Writing in a conversation reads it (the view jumps to the foot as it sends).
                if let Ok(Some(marker)) = self.chat.mark_read().await {
                    self.platform.read_by_writing(marker);
                }
                sent
            }
            Command::SendFile { source, name, reply_to, reply_from } => {
                let (platform, files) = (self.platform.clone(), self.files.clone());
                let prepared = tokio::task::spawn_blocking(move || platform.prepare_file(&source, &name, files.as_ref()))
                    .await
                    .map_err(|error| {
                        log::warn!("preparing a file failed: {error}");
                        Failure::from(format!("{}.", Action::SendFile.failed()))
                    })?;
                let reference_id = self.chat.queue_file(&prepared.name, &prepared.source, prepared.size, None, reply_to);
                if let Some(token) = reply_from {
                    self.chat.timeline_mut().set_reply_from(&reference_id, token);
                }
                self.save_outbox();
                self.tell(ConversationEvent::Timeline(snapshot(self.chat.timeline())));
                self.send_all(uploading).await
            }
            Command::SendVoiceMessage { source, name, reply_to, reply_from } => {
                let size = self.files.open(&source).ok().and_then(|path| std::fs::metadata(path).ok()).map(|metadata| metadata.len());
                self.files.release(&source);
                let reference_id = self.chat.queue_voice_message(&name, &source, size, reply_to);
                if let Some(token) = reply_from {
                    self.chat.timeline_mut().set_reply_from(&reference_id, token);
                }
                self.save_outbox();
                self.tell(ConversationEvent::Timeline(snapshot(self.chat.timeline())));
                self.send_all(uploading).await
            }
            Command::Edit { id, text } => match self.chat.edit(id, &text).await {
                Ok(_) => {
                    answered.insert(id, Instant::now());
                    Ok(())
                }
                Err(error @ talk_api::Error::Unauthorized { .. }) => Err(Failure::of(Action::Edit, &error)),
                Err(error) => {
                    let kind = Kind::of(&error);
                    self.tell(ConversationEvent::EditFailed { id, text, reason: crate::failure::why(Action::Edit, &error) });
                    if kind.is_refusal() {
                        self.refetch();
                    }
                    Ok(())
                }
            },
            Command::Delete { id } => self
                .chat
                .delete(id)
                .await
                .map(|_| {
                    answered.insert(id, Instant::now());
                })
                .map_err(|error| Failure::of(Action::Delete, &error)),
            Command::React { id, emoji } => self
                .chat
                .toggle_reaction(id, &emoji)
                .await
                .map(|_| {
                    answered.insert(id, Instant::now());
                })
                .map_err(|error| Failure::of(Action::React, &error)),
            Command::Pin { id, pinned } => {
                let result = if pinned { self.chat.pin(id, None).await } else { self.chat.unpin(id).await };
                if result.is_ok() {
                    answered.insert(id, Instant::now());
                    // Translators: toasts after pinning a message at the top of a conversation for every participant,
                    // or unpinning it.
                    self.tell(ConversationEvent::Done(if pinned { tr("Pinned for everyone") } else { tr("Unpinned") }));
                }
                result.map(|_| ()).map_err(|error| Failure::of(if pinned { Action::Pin } else { Action::Unpin }, &error))
            }
            Command::Retry { reference_id } => {
                self.chat.timeline_mut().retry(&reference_id);
                self.save_outbox();
                self.send_all(uploading).await
            }
            Command::Discard { reference_id } => {
                self.chat.timeline_mut().discard(&reference_id);
                Ok(())
            }
            Command::TakeBack { reference_id } => match self.chat.timeline_mut().take_back(&reference_id) {
                Some(Outgoing { content: OutgoingContent::Text(text), reply_to, reply_from, .. }) => {
                    self.tell(ConversationEvent::TakenBack { text, reply_to, reply_from });
                    Ok(())
                }
                // It left meanwhile: it is the server's now, and edited as a message once it shows.
                _ => Err(tr("The message was sent already").to_string().into()),
            },
            Command::Preview { id } => {
                *changed = false;
                if self.chat.timeline().message(id).is_none() {
                    held_previews.push(id);
                } else {
                    match self.chat.preview_for(id).await {
                        Ok(state) => self.tell(ConversationEvent::Preview { id, state }),
                        Err(_) => held_previews.push(id),
                    }
                }
                Ok(())
            }
        }
    }

    /// Sends the queue in order (texts, and files read through their references) until it is empty or waits on
    /// something. The outbox is on disk before each send, with the message about to go marked as sending, so a crash
    /// in the middle comes back unconfirmed and is settled by its echo, never sent twice blindly. A file's upload is
    /// started into `uploading`, and runs beside the other commands; nothing after it leaves meanwhile.
    async fn send_all(&mut self, uploading: &mut Option<Uploading>) -> Result<(), Failure> {
        let token = self.chat.token().to_string();
        loop {
            let mut saved = self.chat.timeline().outbox().to_vec();
            if let Some(next) = self.chat.timeline().next_to_send() {
                if let Some(entry) = saved.iter_mut().find(|outgoing| outgoing.reference_id == next.reference_id) {
                    entry.state = OutgoingState::Sending;
                }
            }
            let _ = self.store.save_outbox(&self.account, &token, &saved);
            let outcome = self.chat.send_next().await.map_err(|error| Failure::of(Action::Send, &error));
            self.save_outbox();
            match outcome? {
                SendOutcome::Sent { .. } => continue,
                SendOutcome::Failed { reason, .. } => return Err(self.not_sent(Action::Send, &reason)),
                // One upload at a time; the queue does not offer another while one is on its way.
                SendOutcome::NeedsFile { .. } if uploading.is_some() => return Ok(()),
                SendOutcome::NeedsFile { reference_id, source } => {
                    // Streamed in chunks, never held whole, with its progress told.
                    let (file, size) = match crate::session::open_file(self.files.as_ref(), &source).await {
                        Ok(opened) => opened,
                        Err(error) => {
                            // Translators: why a file was not sent, after "Not sent:".
                            let why = tr("the file cannot be read on this computer");
                            self.chat.timeline_mut().set_state(&reference_id, OutgoingState::Failed { reason: why.to_string() });
                            self.save_outbox();
                            self.files.release(&source);
                            log::warn!("a queued file cannot be read: {error}");
                            return Err(fill(tr("{failed}: {why}."), &[("failed", &Action::SendFile.failed()), ("why", &why)]).into());
                        }
                    };
                    let upload = match self.chat.begin_upload(&reference_id) {
                        Ok(upload) => upload,
                        Err(outcome) => {
                            self.save_outbox();
                            self.files.release(&source);
                            return match outcome {
                                SendOutcome::Failed { reason, .. } => Err(self.not_sent(Action::SendFile, &reason)),
                                _ => Ok(()),
                            };
                        }
                    };
                    // Shown as sending first, so its row has the progress bar the upload fills.
                    self.tell(ConversationEvent::Timeline(snapshot(self.chat.timeline())));
                    let platform = self.platform.clone();
                    let progress_reference = reference_id.clone();
                    let progress = move |transfer: talk_api::files::Transfer| {
                        platform.event(ConversationEvent::Progress { reference_id: progress_reference.clone(), done: transfer.done, total: transfer.total.unwrap_or(size) });
                    };
                    *uploading = Some(Uploading { reference_id, source, upload: Box::pin(upload.run(file, size, progress)) });
                    return Ok(());
                }
                _ => return Ok(()),
            }
        }
    }
}

/// How long a failed wait for new messages pauses before the next, while the network is up.
const WAIT_RETRY: Duration = Duration::from_secs(3);
/// The same while the platform says the network is down: asked again at once when it comes back, and meanwhile
/// seldom, in case the platform is wrong (a server on the local network).
const WAIT_RETRY_OFFLINE: Duration = Duration::from_secs(30);

/// Waits for new messages while the conversation is open, and hands them to the command task. When the network comes
/// back, the wait in flight is given up for a new one at once: begun before, it may hang on a connection that went
/// with the network until its deadline (the wait and 15 seconds).
async fn wait_for_messages(
    client: Client,
    token: String,
    commands: tokio::sync::mpsc::UnboundedSender<Work>,
    cursor: Arc<Mutex<(Option<i64>, Option<i64>)>>,
    alive: Arc<AtomicBool>,
    shared: Arc<Shared>,
    mut network: crate::driver::NetworkWatch,
) {
    // Whether the last wait failed: the next answer means the connection is back.
    let mut failing = false;
    while alive.load(Ordering::Relaxed) {
        let (after, read) = *lock(&cursor);
        let Some(after) = after else {
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        };
        let wait = lock(&shared.chat_wait).take_next();
        let answer = tokio::select! {
            answer = client.wait_for_messages(&token, after, read, wait, 100) => answer,
            // The window showed again: this wait is given up for one that answers at once.
            _ = shared.wake.notified() => continue,
            _ = network.back() => continue,
        };
        match answer {
            Ok(page) => {
                if std::mem::take(&mut failing) && commands.send(Work::Reachable).is_err() {
                    break;
                }
                let empty = page.messages.is_empty() && page.last_common_read.is_none();
                // The cursor moves here too, so a busy command task (an upload) does not make this ask again for the
                // same page.
                let newest = page.messages.iter().map(|message| message.id).chain(page.last_given).max();
                if let Some(newest) = newest {
                    let mut cursor = lock(&cursor);
                    cursor.0 = Some(cursor.0.map_or(newest, |known| known.max(newest)));
                }
                if !empty && commands.send(Work::Apply { page, received: Instant::now() }).is_err() {
                    break;
                }
            }
            // Signed out on the server: the account's driver says so; this stops asking.
            Err(error) if error.status() == Some(401) => break,
            // Deleted, or the account removed from it: the view hears, and this stops asking.
            Err(error) if error.status() == Some(404) => {
                let _ = commands.send(Work::Gone);
                break;
            }
            Err(_) => {
                failing = true;
                let pause = if network.is_up() { WAIT_RETRY } else { WAIT_RETRY_OFFLINE };
                tokio::select! {
                    _ = tokio::time::sleep(pause) => {}
                    _ = network.back() => {}
                    _ = shared.wake.notified() => {}
                }
            }
        }
    }
}

/// How the chat's signaling session hears that its conversation closed: `alive` turned off, and `closing` told so a
/// wait ends at once. Dropped when the session has left, which [`ConversationDriver::left`] waits for.
struct Stop {
    alive: Arc<AtomicBool>,
    closing: Arc<tokio::sync::Notify>,
    _signaling_on: tokio::sync::watch::Sender<()>,
}

impl Stop {
    fn open(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    /// `work`'s output, or None when the conversation closes first (or has closed).
    async fn unless_closed<T>(&self, work: impl std::future::Future<Output = T>) -> Option<T> {
        unless_closed(&self.closing, work).await
    }
}

async fn unless_closed<T>(closing: &tokio::sync::Notify, work: impl std::future::Future<Output = T>) -> Option<T> {
    tokio::select! {
        biased;
        _ = closing.notified() => {
            // Kept for the next wait, which ends at once too.
            closing.notify_one();
            None
        }
        output = work => Some(output),
    }
}

/// The ticket of the chat's signaling session's writes (`talk_api::ticket`): joining and leaving the conversation for
/// it, and typing messages over the internal signaling.
const CHAT_SIGNALING: talk_api::IntentTicket = talk_api::IntentTicket::protocol(talk_api::ProtocolWrite::ChatSignaling);

/// The chat's signaling session while the conversation is open, for typing: joins the conversation with a Nextcloud
/// session of its own, follows who is there, and hands typing messages to the command task. Taken over or gone, it
/// joins again after a while; closed, it leaves.
async fn typing_signaling(client: Client, token: String, stop: Stop, shared: Arc<Shared>, commands: tokio::sync::mpsc::UnboundedSender<Work>) {
    use talk_api::signaling::{InternalSignal, Signal};
    let Some(Ok(settings)) = stop.unless_closed(client.signaling_settings(&token)).await else { return };
    if settings.is_external() {
        return typing_over_hpb(client, token, settings, stop, shared, commands).await;
    }
    while stop.open() {
        let Ok(joined) = client.join_conversation(&CHAT_SIGNALING, &token, false).await else {
            stop.unless_closed(tokio::time::sleep(Duration::from_secs(30))).await;
            continue;
        };
        lock(&shared.signaling).own = Some(joined.session_id.clone());
        shared.state_changed.notify_one();
        while stop.open() {
            let Some(polled) = stop.unless_closed(client.poll_signaling(&token)).await else { break };
            match polled {
                Ok(signals) => {
                    for signal in signals {
                        match signal {
                            InternalSignal::UsersInRoom(sessions) => {
                                lock(&shared.signaling).sessions = sessions.into_iter().map(|session| (session.session_id, session.user_id)).collect();
                            }
                            InternalSignal::Message(message) => {
                                let typing = match message.signal() {
                                    Signal::StartedTyping => true,
                                    Signal::StoppedTyping => false,
                                    _ => continue,
                                };
                                if let Some(session) = message.from {
                                    let _ = commands.send(Work::Typing { session, typing });
                                }
                            }
                        }
                    }
                }
                Err(error) if matches!(error.status(), Some(404) | Some(409)) => break,
                Err(_) => {
                    stop.unless_closed(tokio::time::sleep(Duration::from_secs(3))).await;
                }
            }
        }
        lock(&shared.signaling).own = None;
        if stop.open() {
            stop.unless_closed(tokio::time::sleep(Duration::from_secs(10))).await;
        }
    }
    let _ = client.leave_conversation(&CHAT_SIGNALING, &token).await;
}

/// The same over the HPB: its room's joins and leaves say who is there, and typing travels over its connection.
async fn typing_over_hpb(
    client: Client,
    token: String,
    settings: talk_api::signaling::SignalingSettings,
    stop: Stop,
    shared: Arc<Shared>,
    commands: tokio::sync::mpsc::UnboundedSender<Work>,
) {
    use talk_api::hpb::{self, HpbEvent};
    use talk_api::signaling::Signal;
    while stop.open() {
        let connected = match client.join_conversation(&CHAT_SIGNALING, &token, false).await {
            Ok(joined) => hpb::connect(&client, &settings, &token, &joined.session_id).await.ok(),
            Err(_) => None,
        };
        let Some((session, sender, mut events)) = connected else {
            stop.unless_closed(tokio::time::sleep(Duration::from_secs(30))).await;
            continue;
        };
        {
            let mut signaling = lock(&shared.signaling);
            signaling.own = Some(session.session_id.clone());
            signaling.hpb = Some(sender.clone());
            signaling.sessions.clear();
        }
        shared.state_changed.notify_one();
        while stop.open() {
            let Some(next) = stop.unless_closed(events.next()).await else { break };
            match next {
                Ok(HpbEvent::RoomJoined(sessions)) => {
                    let mut signaling = lock(&shared.signaling);
                    for (session, user) in sessions {
                        if !signaling.sessions.iter().any(|(known, _)| *known == session) {
                            signaling.sessions.push((session, user.unwrap_or_default()));
                        }
                    }
                }
                Ok(HpbEvent::RoomLeft(sessions)) => lock(&shared.signaling).sessions.retain(|(known, _)| !sessions.contains(known)),
                Ok(HpbEvent::Message { from, message, .. }) => {
                    let typing = match message.signal() {
                        Signal::StartedTyping => true,
                        Signal::StoppedTyping => false,
                        _ => continue,
                    };
                    let _ = commands.send(Work::Typing { session: from, typing });
                }
                Ok(HpbEvent::Closed { .. }) | Err(_) => break,
                Ok(_) => {}
            }
        }
        {
            let mut signaling = lock(&shared.signaling);
            signaling.own = None;
            signaling.hpb = None;
        }
        let _ = sender.bye().await;
        if stop.open() {
            stop.unless_closed(tokio::time::sleep(Duration::from_secs(10))).await;
        }
    }
    let _ = client.leave_conversation(&CHAT_SIGNALING, &token).await;
}

/// Keeps the signaling session's state (`set_session_state`) to whether the person is looking ([`crate::attention`]).
/// Each session the signaling joins starts active, and is told again. Wakes only when the session or the looking
/// changes, or when a window without the focus has its minute up.
async fn session_state(client: Client, token: String, alive: Arc<AtomicBool>, closing: Arc<tokio::sync::Notify>, shared: Arc<Shared>) {
    let mut told: Option<(String, bool)> = None;
    while alive.load(Ordering::Relaxed) {
        let (wanted, look_again) = {
            let signaling = lock(&shared.signaling);
            let now = Instant::now();
            (signaling.own.clone().map(|session| (session, signaling.attention.active(now))), signaling.attention.turns_inactive_at(now))
        };
        match wanted {
            Some(wanted) if told.as_ref() != Some(&wanted) => {
                // A new session starts active: nothing to say until the person looks away.
                let fresh = told.as_ref().is_none_or(|(session, _)| *session != wanted.0);
                if (fresh && wanted.1) || client.set_session_state(&IntentTicket::protocol(talk_api::ProtocolWrite::SessionState), &token, wanted.1).await.is_ok() {
                    told = Some(wanted);
                } else {
                    unless_closed(&closing, tokio::time::sleep(Duration::from_secs(10))).await;
                }
            }
            _ => {
                let changed = async {
                    match look_again {
                        Some(at) => {
                            tokio::select! {
                                _ = shared.state_changed.notified() => {}
                                _ = tokio::time::sleep_until(tokio::time::Instant::from_std(at)) => {}
                            }
                        }
                        None => shared.state_changed.notified().await,
                    }
                };
                if unless_closed(&closing, changed).await.is_none() {
                    break;
                }
            }
        }
    }
}
