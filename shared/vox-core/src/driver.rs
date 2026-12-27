//! The account while it runs (ARCHITECTURE.md, "The account's driver"): connecting and connecting again, the
//! conversation list and its refreshes on Client Push's events and timers, the notifications to post and withdraw,
//! the calls that ring, the status heartbeat, this client's call and its leaves not yet confirmed, and what was done
//! here that a later list must not undo. Every platform's app runs on it, so they behave alike.
//!
//! **The shape.** [`AccountDriver`] takes inputs (the platform's: the network came or went, the window is in use, a
//! conversation opened; the person's: Retry, Mark as Read, a status), does the requests on a tokio runtime the
//! platform gives it, and tells the platform what changed through [`AccountPlatform::event`], from the runtime's
//! threads: the platform takes each event to its own thread and renders from the driver's state
//! ([`AccountDriver::list`], [`AccountDriver::session`]). The rules are the pure parts': [`crate::store::account_list`],
//! [`crate::connection`], [`crate::updates`], [`crate::notifications`], [`crate::store::calls`], [`crate::presence`] and
//! [`crate::calls`].
//!
//! **What stays the platform's** (ARCHITECTURE.md, "Native first on the Mac"): how a notification, a ring, a banner
//! and a status look and sound; the network's state (GIO's monitor, `NWPathMonitor`); whether the window is in use;
//! the person's choices about alerts ([`AccountPlatform::alerting`]); where the credential is kept.
//!
//! The driver holds its state behind one lock, never held across a request nor while an event is told, so a platform
//! may call back into it from [`AccountPlatform::event`].

use crate::account::{Account, CredentialStore};
use crate::store::account_list::AccountList;
use crate::store::open::OpenView;
use crate::store::read::{Held, Kept, Reading};
use crate::store::Gesture;
use crate::store::intents::{Lane, Queue, Queued};
use crate::store::refresh::Refresh;
use crate::store::{AccountKey, Action, Clock, ConversationKey, Intent, IntentId, Origin};
use crate::calls::{AccountCalls, Generation, LeaveFailure};
use crate::connection::{Banner, Connection};
use crate::conversations::ConversationList;
use crate::notifications::{posting, Alerting, Posting};
use crate::store::notifications::Inbox;
use crate::presence::Heartbeat;
use crate::store::app::AppStore;
use crate::store::calls::{CallEffect, CallManager, CallsChanges, CallsFeed, HoldStart, RingChange, RingLook, Rings, Source, Swap};
use crate::sounds::RING_CHECK_SECONDS;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use talk_api::capabilities::{Capabilities, TalkCapabilities};
use talk_api::chat::Message;
use talk_api::conversations::Conversation;
use talk_api::user_status::StatusType;
use talk_api::{Client, ConsequenceRule, Credentials, IntentTicket, PresentedCertificate, ProtocolWrite, TrustedCertificate};
use tokio::runtime::Handle;
use tokio::sync::watch;

/// A signed-in account, ready to use.
#[derive(Clone)]
pub struct Session {
    pub account: Account,
    pub client: Client,
    pub capabilities: Capabilities,
    /// Whether the network is up, as the platform says ([`AccountDriver::network_changed`]).
    pub network: NetworkWatch,
}

/// Whether the platform says the network is up, for what waits on the server (the open conversation's wait for new
/// messages) to ask again at once when it comes back, rather than on a connection that went with it. Always up where
/// nobody reports it (`Default`).
#[derive(Clone, Debug, Default)]
pub struct NetworkWatch(Option<watch::Receiver<bool>>);

impl NetworkWatch {
    pub fn is_up(&self) -> bool {
        self.0.as_ref().is_none_or(|network| *network.borrow())
    }

    /// Done when the network comes back after this watch saw it down, or was cloned while it was; never where nobody
    /// reports it. Cancel-safe.
    pub async fn back(&mut self) {
        let Some(network) = self.0.as_mut() else { return std::future::pending().await };
        loop {
            if network.changed().await.is_err() {
                return std::future::pending().await;
            }
            if *network.borrow_and_update() {
                return;
            }
        }
    }
}

impl Session {
    /// Talk's capabilities. Every session has them: connecting refuses a server that does not give Talk to the account
    /// (an admin turned it off, or limited it to groups the person is not in), and capabilities fetched again without
    /// it keep the session's ([`AccountDriver::capabilities_now`]).
    pub fn talk(&self) -> TalkCapabilities {
        self.capabilities.talk.clone().expect("connecting refuses a server without Talk")
    }

    /// The capabilities that apply in `conversation` (`allowed::ConversationCapabilities`): what `allowed::Here` and
    /// the palette work out what may be done there from.
    pub fn capabilities(&self, conversation: &Conversation) -> crate::allowed::ConversationCapabilities {
        crate::allowed::ConversationCapabilities::of(&self.talk(), conversation)
    }
}

/// What the driver tells the platform.
#[derive(Clone, Debug)]
pub enum AccountEvent {
    /// Connected: [`AccountDriver::session`] has the session. The list and the notifications follow.
    Connected,
    /// No credential is kept for the account, or the store could not give it: the person signs in.
    SignInNeeded,
    /// The credential could not be kept (the store's words): signed in for now, and asked again at the next start.
    CredentialNotKept { reason: String },
    /// Connecting failed; the banner says why, and it is tried again by itself.
    ConnectFailed,
    /// Connecting stopped at a certificate the system does not trust: ask the person, and
    /// [`AccountDriver::trust_certificate`] if they trust it. Not tried again until then.
    UntrustedCertificate(Box<PresentedCertificate>),
    /// The list's request was refused at a certificate while signed in (it changed since it was trusted).
    ListCertificateUntrusted(Box<PresentedCertificate>),
    /// The push server's certificate is not trusted: ask, and [`AccountDriver::connect_push_again`] once trusted.
    PushCertificateUntrusted(Box<PresentedCertificate>),
    /// The connection's banner changed: what it says, or `None` to hide it.
    Banner(Option<Banner>),
    /// The list changed. `removed`: conversations gone; `call_over`: this client's call, over as the list says.
    ListUpdated { removed: Vec<String>, call_over: Option<Generation> },
    /// The server no longer accepts the app password: everything stopped, and the account needs signing in again.
    SignedOutByServer,
    /// Notifications to post, and whether the message sound plays.
    Post(Posting),
    /// Notifications to take off the desktop, by the server's ids.
    Withdraw(Vec<i64>),
    /// The calls' state changed (rings, missed calls): take it ([`AccountDriver::take_calls`]) and draw what it says.
    /// Told once until it is taken.
    Calls,
    /// The account's status, as the server has it now. `offered`: whether the server has statuses at all (its
    /// user_status app is on); without them `status`, `message` and `icon` (the message's emoji) are none.
    OwnStatus { status: Option<StatusType>, message: Option<String>, icon: Option<String>, offered: bool },
    /// A leave told again at a refresh was answered; `notice`: what to tell the person, once.
    LeaveAnswered { generation: Generation, notice: Option<&'static str> },
    /// Vox Nubis's default for Talk's Unarchive on New Messages, All Messages, was just given on the account, as its
    /// first list came in with nothing archived (SPEC.md, "Archived conversations"): tell the person once, with the
    /// way to the setting.
    UnarchiveDefaultGiven,
    /// The default is due, but the account has archived conversations, so its Off is likely chosen: nothing was
    /// changed; ask the person once, All Messages or Off (each through the app's own way of choosing the setting).
    UnarchiveDefaultAsk,
    /// Intents ended: take their outcomes ([`AccountDriver::take_outcomes`]) and say each failure (docs/store.md, 7.1).
    /// Told once until they are taken.
    Intents,
}

/// What only the platform knows, and where the driver's events go.
pub trait AccountPlatform: Send + Sync + 'static {
    /// Something changed. Called on the driver's runtime: take it to the platform's own thread.
    fn event(&self, event: AccountEvent);
    /// What the person chose about alerts, read as a notification or a call comes.
    fn alerting(&self) -> Alerting;
    /// Whether Vox Nubis's default for Talk's Unarchive on New Messages (All Messages) is still to be settled on the
    /// account `key`, whose setting is `unarchive`: the platform's settings decide
    /// (`Settings::unarchive_default_due`). Never, where a platform keeps no settings.
    fn unarchive_default_due(&self, _key: &str, _unarchive: Option<talk_api::settings::Unarchive>) -> bool {
        false
    }
    /// The default was settled on the account `key` (given, or asked about): kept, so it is not settled again
    /// (`Settings::unarchive_default_given`).
    fn unarchive_default_given(&self, _key: &str) {}
}

/// How long telling the server that this client left a call may take before it counts as unconfirmed.
pub const LEAVE_DEADLINE: Duration = Duration::from_secs(8);

/// The ticket of the leave of a call as the app quits (`talk_api::ticket`, a protocol write).
pub const LEAVE_ON_QUIT: IntentTicket = IntentTicket::protocol(ProtocolWrite::LeaveCallOnQuit);

/// How long [`AccountDriver::ready_session`] waits at most for connecting and the first list: an ordinary request's
/// deadline, which each of them has.
pub const READY_WAIT: Duration = talk_api::REQUEST_TIMEOUT;

/// How often the cached list is written at most while it changes (docs/store.md, 6.3): once a second, so a burst of
/// lists, fetches and answers is one write (PRINCIPLES.md, 14).
pub const KEEP_LIST_EVERY: Duration = Duration::from_secs(1);

/// How long a new call's check waits at most for each answer ([`AccountDriver::check_ring`]: the chat, for who started
/// it, and the server), or a ring for the chat to say who stopped it ([`AccountDriver::stop_is_the_accounts`]), and how
/// many of the chat's newest messages are read for it.
const CALLER_WAIT: Duration = Duration::from_secs(3);

/// How long an alert about a conversation the list lacks waits at most for that conversation, fetched alone, to be
/// titled with its name ([`AccountDriver::post_unlisted`]).
const UNLISTED_WAIT: Duration = Duration::from_secs(1);
const CALLER_MESSAGES: u32 = 20;

/// How long one wait on a ringing conversation's chat lasts ([`AccountDriver::follow_ring_chat`]); another follows
/// while it rings.
const RING_WAIT: Duration = Duration::from_secs(30);

/// The client to ask whether a call still rings, where the server answers it (`call-notification-state-api`).
/// Marks a conversation stale for the planner (`store::refresh`): the open one is due at once, others gather for a
/// quarter second. The caller plans after letting the state go (`AccountDriver::plan_refresh`).
fn mark_stale(state: &mut State, key: ConversationKey) {
    let at_once = state.list.open() == Some(key.token.as_str());
    state.refresh.mark(key, at_once, Instant::now());
}

/// The account of `state`: signed in, or read back at the start before it connects.
fn state_key(state: &State) -> Option<AccountKey> {
    state.session.as_ref().map(|session| AccountKey::of(&session.account)).or_else(|| state.kept_account.clone())
}

fn ring_client(state: &State) -> Option<Client> {
    state.session.as_ref().filter(|session| session.talk().has("call-notification-state-api")).map(|session| session.client.clone())
}

/// Where calls ring from now (`store::calls::Source`): the server's call notifications where its notifications app
/// answers, as Talk's own clients ring; the list elsewhere, and while the notifications cannot be read.
fn ring_source(state: &State) -> Source {
    match &state.session {
        Some(session) if session.capabilities.notifications && !state.notifications_failing => Source::Notifications,
        _ => Source::List,
    }
}

/// The rings changed: the missed calls' effects kept for the platform's take, and [`AccountEvent::Calls`] where none
/// is outstanding.
fn calls_changed(state: &mut State, changes: impl IntoIterator<Item = RingChange>) -> Option<AccountEvent> {
    let effects: Vec<CallEffect> = changes.into_iter().filter_map(|change| CallEffect::of(&change)).collect();
    state.calls_feed.changed(effects).then_some(AccountEvent::Calls)
}

/// A leave's answer: confirmed, or why not. The server no longer knowing the session (404) is as good as confirmed:
/// it does not count this client in the call.
pub fn leave_outcome(answer: Result<talk_api::Result<()>, tokio::time::error::Elapsed>) -> Result<(), LeaveFailure> {
    match answer {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) if error.status() == Some(404) => Ok(()),
        Ok(Err(error)) => Err(LeaveFailure::of(&error)),
        Err(_) => Err(LeaveFailure::NoAnswer),
    }
}

struct State {
    session: Option<Session>,
    /// What connecting tries, kept for trying again.
    pending: Option<(Account, Credentials)>,
    /// A start or a try at connecting is under way: what waits for the session ([`AccountDriver::ready_session`])
    /// waits for its outcome.
    connecting: bool,
    /// The first list of this session has been answered (or failed): the list then holds the account's
    /// conversations.
    listed: bool,
    /// The default for Unarchive on New Messages was looked at in this session, with its first list in
    /// ([`AccountDriver::settle_unarchive_default`]).
    unarchive_looked: bool,
    list: AccountList,
    inbox: Inbox,
    fetching_notifications: bool,
    notifications_again: bool,
    /// The notifications' last fetch failed (no notifications app answers, or the server could not be reached):
    /// calls ring from the list meanwhile ([`ring_source`]).
    notifications_failing: bool,
    rings: Rings,
    /// What the platform was given of the rings, and the missed calls' effects it has not taken.
    calls_feed: CallsFeed,
    connection: Connection,
    heartbeat: Heartbeat,
    in_use: bool,
    /// The conversation shown beside a call (the call window's chat), while it shows: looked at, in use or not.
    beside: Option<String>,
    /// Client Push's network input, while signed in.
    network: Option<crate::updates::Network>,
    own_status: Option<StatusType>,
    /// Statuses and capabilities asked for so far: only the latest answer is kept, so one fetched before a change
    /// does not put the old one back.
    status_asked: u64,
    capabilities_asked: u64,
    /// The messages scheduled from this app, followed until Talk posts them (`send_later::ScheduledHere`).
    scheduled_here: crate::send_later::ScheduledHere,
    /// The intents queued and on their way, with what waits for each one's outcome.
    intents: Queue<Waiter>,
    /// An intent found the server out of reach: those that went so wait until the server answers again (D5).
    offline: bool,
    /// Why each intent waiting for the server last failed, said if it waits too long (`store::intents::OFFLINE_LIMIT`).
    offline_errors: HashMap<IntentId, talk_api::Error>,
    /// The conversations to fetch alone (`store::refresh`).
    refresh: Refresh,
    /// The list's feeds, woken as the list changes.
    watchers: Vec<std::sync::Weak<dyn Fn() + Send + Sync>>,
    /// The conversations as the cached list last kept them ([`AccountDriver::keep_with`]), so only what changed is
    /// written; and whether a write is due.
    kept: HashMap<String, Conversation>,
    keeping: bool,
    /// The read state as the disk last kept it, so only what changed is written.
    kept_reads: HashMap<String, Kept>,
    /// The pins of the conversations open in a view (`store::open`).
    pins: crate::store::open::OpenPins,
    /// The participants of the conversations open in a view, where one wants them (`store::participants`).
    participants: crate::store::participants::OpenParticipants,
    /// What each open conversation's views were last told of it ([`AccountDriver::open_view`]), to tell them only
    /// when it changes ([`ConversationEvent::Changed`](crate::conversation::ConversationEvent::Changed)).
    told_views: HashMap<String, Option<OpenView>>,
    /// The account read back at the start (`AccountDriver::restore`), before it connects: a message written then is
    /// kept in its outbox under it.
    kept_account: Option<AccountKey>,
    /// The account whose outboxes kept on disk are in the queue (`AccountDriver::restore_outboxes`): before they are,
    /// writing a conversation's outbox reads them in first, so a message queued in the first moments of a start never
    /// writes over those kept from before.
    outboxes_restored: Option<String>,
    /// The server's own name from its theming, as connecting last read it: where the account's label starts
    /// (`accounts::labels`).
    server_name: Option<String>,
    /// Files whose upload broke off on the way, by reference id, and how often (`sending::UPLOAD_RETRIES`).
    upload_retries: HashMap<String, u32>,
    /// The intents' outcomes not yet taken (`AccountDriver::take_outcomes`), and whether the platform was told.
    outcomes: Vec<crate::store::IntentOutcome>,
    outcomes_told: bool,
    /// The messages lanes are to be tried again shortly (`driver::messages`, `TRY_AGAIN_EVERY`).
    trying_again: bool,
    /// Each conversation's threads, the pages views want, and renames and levels set here (`store::threads`).
    threads: crate::store::threads::Threads,
}

/// What waits for an intent's outcome ([`AccountDriver::act_and_wait`]).
type Waiter = tokio::sync::oneshot::Sender<talk_api::Result<Acted>>;

/// An intent's outcome, answered.
#[derive(Clone, Debug, Default)]
pub struct Acted {
    /// The conversation as the server answered it, where the answer carries it (a new one-to-one's).
    pub conversation: Option<Conversation>,
    /// A message's id, once the server has it.
    pub message: Option<i64>,
    /// A message that waits for the server, or for its echo to be looked for: it goes by itself, kept in the outbox.
    pub waiting: bool,
    /// A message refused before anything was asked (longer than the server takes, attachments not allowed): the words
    /// shown after "Not sent:"; it stays in the outbox, failed.
    pub not_sent: Option<String>,
    /// The thread as the server answered it: a rename's, a level's.
    pub thread: Option<talk_api::threads::ThreadInfo>,
}

/// Sends an intent's request, with its ticket: the conversation where the answer carries it, or the thread.
async fn send(client: &Client, intent: &Intent) -> talk_api::Result<Acted> {
    let ticket = intent.ticket();
    match &intent.action {
        Action::RenameThread { conversation, thread, title } => {
            return client.rename_thread(&ticket, &conversation.token, *thread, title).await.map(|info| Acted { thread: Some(info), ..Acted::default() });
        }
        Action::SetThreadLevel { conversation, thread, level } => {
            return client.set_thread_notification_level(&ticket, &conversation.token, *thread, *level).await.map(|info| Acted { thread: Some(info), ..Acted::default() });
        }
        _ => {}
    }
    send_for_conversation(client, intent, ticket).await.map(|conversation| Acted { conversation, ..Acted::default() })
}

/// [`send`] for the intents whose answer is the conversation, where it carries it.
async fn send_for_conversation(client: &Client, intent: &Intent, ticket: IntentTicket) -> talk_api::Result<Option<Conversation>> {
    match &intent.action {
        Action::SetFavorite { conversation, favorite } => client.set_favorite(&ticket, &conversation.token, *favorite).await.map(|()| None),
        Action::SetArchived { conversation, archived } => client.set_archived(&ticket, &conversation.token, *archived).await.map(Some),
        Action::SetImportant { conversation, important } => client.set_important(&ticket, &conversation.token, *important).await.map(Some),
        Action::SetSensitive { conversation, sensitive } => client.set_sensitive(&ticket, &conversation.token, *sensitive).await.map(Some),
        Action::SetNotificationLevel { conversation, level } => client.set_notification_level(&ticket, &conversation.token, *level).await.map(Some),
        Action::SetCallNotifications { conversation, on } => client.set_call_notifications(&ticket, &conversation.token, *on).await.map(Some),
        Action::SetTags { conversation, tag_ids } => client.assign_tags(&ticket, &conversation.token, tag_ids).await.map(Some),
        Action::MarkRead { conversation, up_to: crate::store::intents::NEWEST } => client.mark_read_to_newest(&ticket, &conversation.token).await,
        Action::MarkRead { conversation, up_to } => client.mark_read(&ticket, &conversation.token, *up_to).await,
        Action::MoveReadMarker { conversation, to } | Action::MarkUnreadFrom { conversation, to, .. } => client.mark_read(&ticket, &conversation.token, *to).await,
        Action::MarkUnread { conversation } => client.mark_unread(&ticket, &conversation.token).await,
        Action::HidePin { conversation, message } => client.hide_pinned_message(&ticket, &conversation.token, *message).await.map(|()| None),
        Action::Leave { conversation } => client.remove_self(&ticket, &conversation.token).await.map(|()| None),
        Action::DeleteConversation { conversation } => client.delete_conversation(&ticket, &conversation.token).await.map(|()| None),
        Action::StartOneToOne { user_id, .. } => {
            let new = talk_api::conversations::NewConversation {
                room_type: talk_api::conversations::ConversationType::OneToOne,
                invite: Some(user_id.clone()),
                room_name: None,
            };
            client.create_conversation(&ticket, &new).await.map(Some)
        }
        Action::Send { .. } | Action::EditMessage { .. } | Action::DeleteMessage { .. } | Action::React { .. } => {
            unreachable!("the messages lane is `driver::messages`'s")
        }
        Action::SetStatus { status, .. } => client.set_status(&ticket, *status).await.map(|_| None),
        Action::SetStatusMessage { message: Some(message), .. } => client.set_custom_status_message(&ticket, None, message, None).await.map(|_| None),
        Action::SetStatusMessage { message: None, .. } => client.clear_status_message(&ticket).await.map(|()| None),
        Action::SetWholeStatus { status, message, .. } => {
            use crate::store::in_call::KeptMessage;
            client.set_status(&ticket, *status).await?;
            match message {
                KeptMessage::None => client.clear_status_message(&ticket).await,
                KeptMessage::Predefined { id, clear_at } => client.set_predefined_status_message(&ticket, id, *clear_at).await.map(|_| ()),
                KeptMessage::Custom { icon, text, clear_at } => client.set_custom_status_message(&ticket, icon.as_deref(), text, *clear_at).await.map(|_| ()),
            }
            .map(|()| None)
        }
        Action::SetTalkSetting { setting, .. } => client.set_talk_setting(&ticket, setting.clone()).await.map(|()| None),
        Action::RenameThread { .. } | Action::SetThreadLevel { .. } => Ok(None),
    }
}

struct Inner {
    runtime: Handle,
    platform: Arc<dyn AccountPlatform>,
    credentials: Arc<dyn CredentialStore>,
    user_agent: String,
    state: Mutex<State>,
    /// Each sign-in's number: its loops and late answers end when it changes.
    signin: watch::Sender<u64>,
    /// Whether the network is up, as the platform last said: each session's [`NetworkWatch`].
    network: watch::Sender<bool>,
    /// Bumped when connecting comes to an outcome, the first list comes, or the account signs out: what waits in
    /// [`AccountDriver::ready_session`] looks again.
    progress: watch::Sender<u64>,
    /// The account's files, where the store keeps what it keeps ([`AccountDriver::keep_with`]).
    files: std::sync::OnceLock<crate::files::AccountFiles>,
    /// The conversations open in the platform's views, told when their read state changes
    /// ([`AccountDriver::watch_views`]).
    views: std::sync::OnceLock<crate::conversation::OpenConversations>,
    /// The app's store above the accounts: this client's calls (`store::calls::CallManager`). Locked after `state`,
    /// never before it.
    app: Arc<AppStore>,
    /// Where the outbox's files are read from, once the platform gives it ([`AccountDriver::read_files_with`]).
    file_references: Mutex<Option<Arc<dyn crate::session::FileReferences>>>,
    /// Taken while a conversation's outbox is written or the outboxes are read back, so the disk follows the queue in
    /// order (`driver::messages`). Taken before `state`, never after it.
    outbox_writes: Mutex<()>,
}

/// The account's store as the open conversations' drivers tell it (`conversation::ConversationStore`), without
/// keeping the account's driver alive.
struct StoreLink(std::sync::Weak<Inner>);

impl StoreLink {
    fn driver(&self) -> Option<AccountDriver> {
        self.0.upgrade().map(|inner| AccountDriver { inner })
    }
}

impl crate::conversation::ConversationStore for StoreLink {
    fn held(&self, token: &str, snapshot: &crate::conversation::Snapshot) {
        let Some(driver) = self.driver() else { return };
        // A message whose echo the timeline holds is done, however it came.
        driver.echoes_held(token, &snapshot.items);
        if driver.timeline_held(token, &snapshot.items, snapshot.read_to, snapshot.cached) {
            driver.list_touched();
        } else {
            // A pin or an unpin in the timeline changes what the views draw, not the row.
            driver.follow_open_views();
        }
    }

    fn stale(&self, token: &str) {
        if let Some(driver) = self.driver() {
            driver.stale(token);
        }
    }

    fn send(&self, token: &str, gesture: Gesture, message: crate::store::NewMessage) -> bool {
        let Some(driver) = self.driver() else { return false };
        let Some(conversation) = driver.key(token) else { return false };
        driver.act(Origin::Person(gesture), Action::Send { conversation, message });
        true
    }

    fn change(&self, token: &str, change: crate::store::MessageChange) {
        let Some(driver) = self.driver() else { return };
        let Some(conversation) = driver.key(token) else { return };
        let action = match change {
            crate::store::MessageChange::Edit { message, text } => Action::EditMessage { conversation, message, text },
            crate::store::MessageChange::Delete { message } => Action::DeleteMessage { conversation, message },
            crate::store::MessageChange::React { message, emoji, on } => Action::React { conversation, message, emoji, on },
        };
        driver.act(Origin::Person(Gesture::Click), action);
    }

    fn retry(&self, token: &str, reference_id: &str) {
        if let Some(driver) = self.driver() {
            driver.retry_send(token, reference_id);
        }
    }

    fn discard(&self, token: &str, reference_id: &str) {
        if let Some(driver) = self.driver() {
            driver.discard_send(token, reference_id);
        }
    }

    fn take_back(&self, token: &str, reference_id: &str) -> Option<crate::timeline::Outgoing> {
        self.driver()?.take_back_send(token, reference_id)
    }

    fn pending(&self, token: &str) -> (Vec<crate::timeline::Outgoing>, Vec<crate::store::MessageChange>) {
        self.driver().map(|driver| driver.pending_in(token)).unwrap_or_default()
    }

    fn read_files_with(&self, files: Arc<dyn crate::session::FileReferences>) {
        if let Some(driver) = self.driver() {
            if driver.file_references_missing() {
                driver.read_files_with(files);
            }
        }
    }
}

/// The account while it runs. Cheap to clone: every clone is the same driver.
#[derive(Clone)]
pub struct AccountDriver {
    inner: Arc<Inner>,
}

/// A driver as the app's store knows it (`store::app::AppStore`): without keeping it alive.
#[derive(Clone)]
pub struct WeakDriver(std::sync::Weak<Inner>);

impl WeakDriver {
    pub fn upgrade(&self) -> Option<AccountDriver> {
        self.0.upgrade().map(|inner| AccountDriver { inner })
    }

    pub fn is_alive(&self) -> bool {
        self.0.strong_count() > 0
    }
}

impl AccountDriver {
    /// A driver for one account in an app store of its own (one account alone: tests, the contract tests).
    pub fn new(runtime: Handle, platform: Arc<dyn AccountPlatform>, credentials: Arc<dyn CredentialStore>, user_agent: &str) -> Self {
        Self::in_app(AppStore::new(), runtime, platform, credentials, user_agent)
    }

    /// A driver for one account in the app's store `app` (one per app run, above the accounts), not yet connected,
    /// doing its work on `runtime`, telling `platform`, and keeping the credential in `credentials`. It joins the app
    /// store's accounts once its account is known, and leaves as it signs out.
    pub fn in_app(app: Arc<AppStore>, runtime: Handle, platform: Arc<dyn AccountPlatform>, credentials: Arc<dyn CredentialStore>, user_agent: &str) -> Self {
        let state = State {
            session: None,
            pending: None,
            connecting: false,
            listed: false,
            unarchive_looked: false,
            list: AccountList::default(),
            inbox: Inbox::default(),
            fetching_notifications: false,
            notifications_again: false,
            notifications_failing: false,
            rings: Rings::default(),
            calls_feed: CallsFeed::default(),
            connection: Connection::default(),
            heartbeat: Heartbeat::new(Instant::now()),
            in_use: false,
            beside: None,
            network: None,
            own_status: None,
            status_asked: 0,
            capabilities_asked: 0,
            scheduled_here: Default::default(),
            intents: Queue::default(),
            offline: false,
            offline_errors: HashMap::new(),
            refresh: Refresh::default(),
            watchers: Vec::new(),
            kept: HashMap::new(),
            keeping: false,
            kept_reads: HashMap::new(),
            pins: Default::default(),
            participants: Default::default(),
            told_views: HashMap::new(),
            kept_account: None,
            outboxes_restored: None,
            upload_retries: HashMap::new(),
            outcomes: Vec::new(),
            outcomes_told: false,
            trying_again: false,
            threads: Default::default(),
            server_name: None,
        };
        let inner = Inner {
            runtime,
            platform,
            credentials,
            user_agent: user_agent.to_string(),
            state: Mutex::new(state),
            signin: watch::channel(0).0,
            network: watch::channel(true).0,
            progress: watch::channel(0).0,
            files: std::sync::OnceLock::new(),
            views: std::sync::OnceLock::new(),
            app,
            file_references: Mutex::new(None),
            outbox_writes: Mutex::new(()),
        };
        Self { inner: Arc::new(inner) }
    }

    /// Keeps what the store keeps in `files` (docs/store.md, 6): at a start, the cached list shows before the server
    /// answers and the messages scheduled here are followed again; while the account runs, the list is kept as it
    /// changes, at most once every [`KEEP_LIST_EVERY`], and each message scheduled here as it is scheduled. Given once,
    /// before the start; a driver without files keeps nothing.
    pub fn keep_with(&self, files: crate::files::AccountFiles) {
        let _ = self.inner.files.set(files);
    }

    fn files(&self) -> Option<crate::files::AccountFiles> {
        self.inner.files.get().cloned()
    }

    /// What the store kept for `account`, read back at a start (off the platform's thread: the first read may move
    /// today's files into the database): the cached list, shown until the first list replaces it, and the messages
    /// scheduled here. The platform and the list's feeds hear of the list.
    async fn restore(&self, account: &Account) {
        let Some(files) = self.files() else { return };
        let key = account.key();
        let read = tokio::task::spawn_blocking(move || (files.cached_list(&key), files.scheduled_here(&key), files.kept_reads(&key))).await;
        let Ok((listed, waiting, reads)) = read else { return };
        let restored = {
            let mut state = self.state();
            if state.session.is_some() {
                return;
            }
            state.scheduled_here.restore(waiting);
            state.kept_account = Some(AccountKey::of(account));
            state.kept_reads = reads.clone();
            state.list.restore_reads(reads);
            state.kept = listed.iter().map(|conversation| (conversation.token.clone(), conversation.clone())).collect();
            let count = listed.len();
            state.list.restore(listed).then_some(count)
        };
        self.join_app(account);
        let (driver, key) = (self.clone(), account.key());
        let _ = tokio::task::spawn_blocking(move || driver.restore_outboxes(&key)).await;
        if let Some(count) = restored {
            log::info!("the cached list shows {count} conversations until the server answers");
            self.tell(vec![AccountEvent::ListUpdated { removed: Vec::new(), call_over: None }]);
        }
    }

    /// Keeps the list as the server last said it, once [`KEEP_LIST_EVERY`] has passed: the conversations that changed
    /// since it was last kept, and those gone, in one batch, written off the runtime's threads.
    fn keep_list_soon(&self) {
        let Some(files) = self.files() else { return };
        if std::mem::replace(&mut self.state().keeping, true) {
            return;
        }
        let driver = self.clone();
        self.spawn(async move {
            tokio::time::sleep(KEEP_LIST_EVERY).await;
            let due = {
                let mut state = driver.state();
                state.keeping = false;
                // The session signed in now, whichever sign-in asked: signed out, nothing is kept.
                let Some(key) = state.session.as_ref().map(|session| session.account.key()) else { return };
                let state = &mut *state;
                // Kept sensitive where it shows so (an intent on its way, or its federated pair's), so the offline
                // search leaves its messages out at once.
                let changed: Vec<Conversation> = state
                    .list
                    .server_conversations()
                    .map(|conversation| {
                        let mut kept = conversation.clone();
                        kept.is_sensitive |= state.list.get(&conversation.token).is_some_and(|shown| shown.is_sensitive);
                        kept
                    })
                    .filter(|conversation| state.kept.get(&conversation.token) != Some(conversation))
                    .collect();
                let gone: Vec<String> = state.kept.keys().filter(|token| state.list.server(token).is_none()).cloned().collect();
                for conversation in &changed {
                    state.kept.insert(conversation.token.clone(), conversation.clone());
                }
                for token in &gone {
                    state.kept.remove(token);
                }
                // The read state of the threads, where it changed.
                let reads = state.list.reads().kept();
                let reads_changed: Vec<(String, Kept)> = reads.iter().filter(|(token, kept)| state.kept_reads.get(*token) != Some(*kept)).map(|(token, kept)| (token.clone(), kept.clone())).collect();
                let reads_gone: Vec<String> = state.kept_reads.keys().filter(|token| !reads.contains_key(*token)).cloned().collect();
                state.kept_reads = reads;
                // The threads' lists that changed (`store::threads`).
                let threads = state.threads.keep();
                let any = !changed.is_empty() || !gone.is_empty() || !reads_changed.is_empty() || !reads_gone.is_empty() || !threads.is_empty();
                any.then_some((key, changed, gone, reads_changed, reads_gone, threads))
            };
            let Some((key, changed, gone, reads_changed, reads_gone, threads)) = due else { return };
            let written = tokio::task::spawn_blocking(move || {
                let list = if changed.is_empty() && gone.is_empty() { Ok(()) } else { files.keep_list(&key, &changed, &gone) };
                let reads = if reads_changed.is_empty() && reads_gone.is_empty() { Ok(()) } else { files.keep_reads(&key, &reads_changed, &reads_gone) };
                if let Err(error) = if threads.is_empty() { Ok(()) } else { files.keep_threads(&key, &threads) } {
                    log::warn!("the threads were not kept: {error}");
                }
                (list, reads)
            })
            .await;
            if let Ok((list, reads)) = written {
                if let Err(error) = list {
                    log::warn!("the cached list was not kept: {error}");
                }
                if let Err(error) = reads {
                    log::warn!("what was seen of the threads was not kept: {error}");
                }
            }
        });
    }

    /// Keeps the messages scheduled here as they are now, at once: one scheduled is on disk before the app could
    /// close.
    fn keep_scheduled(&self) {
        let Some(files) = self.files() else { return };
        let (key, waiting) = {
            let state = self.state();
            let Some(key) = state.session.as_ref().map(|session| session.account.key()) else { return };
            (key, state.scheduled_here.waiting())
        };
        self.inner.runtime.spawn_blocking(move || {
            if let Err(error) = files.save_scheduled_here(&key, &waiting) {
                log::warn!("the messages scheduled here were not kept: {error}");
            }
        });
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.inner.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The app's call manager. Locked after the state where both are, never before it (`store::app`).
    fn app_calls(&self) -> MutexGuard<'_, CallManager> {
        self.inner.app.calls()
    }

    /// Whether `other` is this same driver (two handles on one account's driver).
    pub fn same(&self, other: &AccountDriver) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    /// The app's store above the accounts, which this driver is one account of.
    pub fn app(&self) -> Arc<AppStore> {
        self.inner.app.clone()
    }

    /// Joins the app's store as `account`'s driver: its key in the map, its actors one's own.
    fn join_app(&self, account: &Account) {
        self.inner.app.join(&AccountKey::of(account), &account.user_id, WeakDriver(Arc::downgrade(&self.inner)));
    }

    /// Whose messages are one's own, as this account's views ask (`store::identities`): its own user, and one's
    /// other accounts as federated actors.
    pub fn own(&self) -> crate::store::identities::Own {
        self.own_in(&self.state())
    }

    /// [`AccountDriver::own`] with the state held: the app's identities, and this account's user from its session
    /// where the app's store has not heard of it.
    fn own_in(&self, state: &State) -> crate::store::identities::Own {
        let Some(key) = state_key(state) else { return Default::default() };
        let mut own = self.inner.app.own(&key);
        if own.user_id.is_empty() {
            own.user_id = state.session.as_ref().map(|session| session.account.user_id.clone()).unwrap_or_default();
        }
        own
    }

    /// Whether the account's server takes `setting`: Unarchive on New Messages only where its Talk has it (25.0.6 and
    /// later), sharing one's read status and typing where Talk offers them.
    pub fn has_talk_setting(&self, setting: &talk_api::settings::TalkSetting) -> bool {
        use talk_api::settings::TalkSetting;
        let state = self.state();
        let Some(talk) = state.session.as_ref().and_then(|session| session.capabilities.talk.as_ref()) else { return false };
        match setting {
            TalkSetting::Unarchive(_) => talk.unarchive().is_some(),
            TalkSetting::ReadPrivacyPrivate(_) => talk.has("chat-read-status"),
            TalkSetting::TypingPrivacyPrivate(_) => talk.has("typing-privacy"),
            TalkSetting::AttachmentFolder(_) | TalkSetting::PlaySounds(_) => true,
        }
    }

    /// The conversation of this account whose call this client is in or joining, which never rings. A call on
    /// another account is not this account's conversation, whatever its token.
    fn calling(&self, state: &State) -> Option<String> {
        let account = state_key(state)?;
        self.app_calls().current_call().filter(|key| key.account == account).map(|key| key.token)
    }

    /// This account's federated copies that are quiet (`store::pairs`): another account's copy of the conversation
    /// shows, and speaks for it. Asked with no lock held: it reads every account's list.
    fn quiet_tokens(&self) -> std::collections::HashSet<String> {
        let Some(key) = self.account_key() else { return Default::default() };
        self.inner.app.quiet_tokens(&key)
    }

    fn tell(&self, events: Vec<AccountEvent>) {
        let mut list_changed = false;
        let mut back = false;
        // A federated pair's message alerts once, whichever copy's server tells it first (`AppStore::first_alert`):
        // each copy's server alerts what it alerts (the host its user's level, a proxy the mentions of its own
        // identity), and a later copy's alert of the same message is not posted.
        let key = if events.iter().any(|event| matches!(event, AccountEvent::Post(_))) { self.account_key() } else { None };
        // An account a Focus filter hides posts no banner (D52).
        let hidden = key.as_ref().is_some_and(|key| self.inner.app.hidden_by_focus(key));
        let pairs = key.as_ref().map(|_| self.inner.app.pairs()).filter(|pairs| !pairs.is_empty());
        let events = events.into_iter().filter_map(|event| match (event, &key, &pairs) {
            (AccountEvent::Post(_), _, _) if hidden => None,
            (AccountEvent::Post(mut posting), Some(key), Some(pairs)) => {
                posting.posted.retain(|posted| match (&posted.token, posted.message_id) {
                    (Some(token), Some(message)) => self.inner.app.first_alert(pairs, &key.conversation(token.as_str()), message),
                    _ => true,
                });
                (!posting.posted.is_empty()).then_some(AccountEvent::Post(posting))
            }
            (event, _, _) => Some(event),
        });
        for event in events {
            list_changed |= matches!(event, AccountEvent::ListUpdated { .. });
            // The banner goes: the server answers again after it could not be reached.
            back |= matches!(event, AccountEvent::Banner(None));
            self.inner.platform.event(event);
        }
        if list_changed {
            self.inner.app.sync_paired_sensitive();
            self.wake_watchers();
            self.keep_list_soon();
            self.follow_open_views();
        }
        if back {
            self.retry_threads();
            self.retry_participants();
        }
    }

    fn spawn(&self, work: impl std::future::Future<Output = ()> + Send + 'static) {
        self.inner.runtime.spawn(work);
    }

    fn signin(&self) -> u64 {
        *self.inner.signin.borrow()
    }

    /// The signed-in session, while there is one.
    pub fn session(&self) -> Option<Session> {
        self.state().session.clone()
    }

    /// The conversation list as it is now: a snapshot later changes leave alone.
    pub fn list(&self) -> Arc<ConversationList> {
        self.state().list.list()
    }

    pub fn conversation(&self, token: &str) -> Option<Conversation> {
        self.state().list.get(token).cloned()
    }

    /// Whether conversation `token` is sensitive by its own flag, not by its federated pair's
    /// (`AccountList::own_sensitive`).
    pub fn own_sensitive(&self, token: &str) -> bool {
        self.state().list.own_sensitive(token)
    }

    /// The copies of federated pairs this account's list shows sensitive because another copy is
    /// (`AppStore::sync_paired_sensitive`); the platform hears where a row changed.
    pub(crate) fn set_paired_sensitive(&self, tokens: std::collections::HashSet<String>) {
        let changed = self.state().list.set_paired_sensitive(tokens);
        if changed {
            self.list_touched();
        }
    }

    /// The account's summary (`store::summary`): the Dock's and the top bar's count, the newest conversation counted,
    /// and the menu bar item's badge, from the list as it shows, the rings and this client's call.
    pub fn summary(&self) -> crate::store::summary::AccountSummary {
        let state = self.state();
        let in_call = self.app_calls().current_call().is_some();
        crate::store::summary::summary(&state.list.list(), !state.rings.ringing().is_empty(), in_call)
    }

    /// The server's own name from its theming, once connected (`talk_api` `capabilities_named`): the platform keeps
    /// it with the account's settings, for its label before the next connection.
    pub fn server_name(&self) -> Option<String> {
        self.state().server_name.clone()
    }

    /// The account's status as last fetched.
    pub fn own_status(&self) -> Option<StatusType> {
        self.state().own_status
    }

    /// What the connection's banner says now.
    pub fn banner(&self) -> Option<Banner> {
        self.state().connection.banner()
    }

    // Connecting.

    /// Starts with the credential kept for `account`: connects, or [`AccountEvent::SignInNeeded`] when none is kept
    /// or the store cannot give it.
    pub fn start(&self, account: Account) {
        {
            // Its key at once, before the cache is read: a conversation of this account named in a notification's
            // action as the app starts finds this account, never the first.
            let mut state = self.state();
            state.connecting = true;
            state.kept_account = Some(AccountKey::of(&account));
        }
        let driver = self.clone();
        self.spawn(async move {
            driver.restore(&account).await;
            match driver.inner.credentials.load(&account.key()).await {
                Ok(Some(credentials)) => driver.connect(account, credentials),
                Ok(None) | Err(_) => {
                    driver.state().connecting = false;
                    driver.progressed();
                    driver.tell(vec![AccountEvent::SignInNeeded]);
                }
            }
        });
    }

    /// The session, once the connecting under way has come to an outcome and the session's first list is in, so
    /// what is asked right after a launch or a sign-in (a conversation opened from a notification, its details) goes
    /// to the server rather than failing as "not connected". At once where there is a session with its list, or
    /// where nothing is connecting (signed out, or waiting to try again after a failure, which the banner says);
    /// after [`READY_WAIT`] at most, with what there is then.
    pub async fn ready_session(&self) -> Option<Session> {
        let mut progress = self.inner.progress.subscribe();
        let wait = async {
            loop {
                {
                    let state = self.state();
                    match &state.session {
                        Some(session) if state.listed => return Some(session.clone()),
                        None if !state.connecting => return None,
                        _ => {}
                    }
                }
                if progress.changed().await.is_err() {
                    return self.session();
                }
            }
        };
        match tokio::time::timeout(READY_WAIT, wait).await {
            Ok(session) => session,
            Err(_) => self.session(),
        }
    }

    /// Whether there is a session and its first list is in: [`AccountDriver::ready_session`] answers at once.
    pub fn is_ready(&self) -> bool {
        let state = self.state();
        state.session.is_some() && state.listed
    }

    fn progressed(&self) {
        self.inner.progress.send_modify(|progress| *progress += 1);
    }

    /// Signed in (in the browser, or a lab session's credential): the credential is kept in the store, and the
    /// driver connects. Not kept, [`AccountEvent::CredentialNotKept`] says why; the session goes on.
    pub fn signed_in(&self, account: Account, credentials: Credentials) {
        let driver = self.clone();
        let (key, kept) = (account.key(), credentials.clone());
        self.spawn(async move {
            if let Err(reason) = driver.inner.credentials.save(&key, &kept).await {
                driver.tell(vec![AccountEvent::CredentialNotKept { reason }]);
            }
        });
        self.connect(account, credentials);
    }

    /// Connects with the account's credential: the session, then the list, the notifications, Client Push and the
    /// heartbeat. Failing, the banner says why and it is tried again (`connection`'s rules).
    pub fn connect(&self, account: Account, credentials: Credentials) {
        {
            let mut state = self.state();
            state.pending = Some((account.clone(), credentials.clone()));
            state.connecting = true;
        }
        let driver = self.clone();
        self.spawn(async move {
            let user_agent = driver.inner.user_agent.clone();
            let result = async {
                let client = driver.watching(account.client(credentials, &user_agent)?);
                let (capabilities, server_name) = client.capabilities_named().await?;
                driver.state().server_name = server_name;
                // Sign-in checked it; an admin may have turned Talk off for the account since. It connects once it is back.
                if capabilities.talk.is_none() {
                    log::warn!("the server does not give Talk to this account now: not connecting");
                    return Err(talk_api::Error::NotOffered { what: "Talk" });
                }
                let network = NetworkWatch(Some(driver.inner.network.subscribe()));
                Ok::<_, talk_api::Error>(Session { account, client, capabilities, network })
            }
            .await;
            driver.connected(result);
        });
    }

    fn connected(&self, result: talk_api::Result<Session>) {
        let mut events = Vec::new();
        match result {
            Ok(session) => {
                {
                    let mut state = self.state();
                    state.session = Some(session.clone());
                    state.connecting = false;
                    state.listed = false;
                    state.unarchive_looked = false;
                    state.list.signed_in();
                    // A message written before, or in an earlier sign-in, stays in the outbox; nothing else does.
                    state.intents = std::mem::take(&mut state.intents).carried_over();
                    state.kept_account = Some(AccountKey::of(&session.account));
                    state.offline = false;
                    state.offline_errors.clear();
                    state.refresh.clear();
                    state.fetching_notifications = false;
                    state.notifications_again = false;
                    state.connection.connected();
                    state.heartbeat = Heartbeat::new(Instant::now());
                }
                self.join_app(&session.account);
                self.inner.signin.send_modify(|signin| *signin += 1);
                self.progressed();
                self.tell(vec![AccountEvent::Connected]);
                let (driver, key) = (self.clone(), session.account.key());
                self.inner.runtime.spawn_blocking(move || {
                    driver.restore_outboxes(&key);
                    driver.run_message_lanes();
                });
                self.refresh();
                self.fetch_notifications();
                self.follow_updates(&session);
                self.keep_status_alive();
                return;
            }
            Err(talk_api::Error::UntrustedCertificate(certificate)) => {
                self.state().connecting = false;
                events.push(AccountEvent::UntrustedCertificate(certificate));
            }
            // The server refuses the kept app password (revoked elsewhere while the app was closed): said once, as
            // for a session it ends, the cached list gone with it, rather than tried again into Nextcloud's
            // brute-force throttle, which would slow every login from this address.
            Err(error) if error.status() == Some(401) => {
                log::info!("connecting: the server refuses the kept app password");
                let wake = Self::signed_out(&mut self.state());
                return self.tell_signed_out(None, wake);
            }
            Err(error) => {
                let mut state = self.state();
                state.connecting = false;
                if state.connection.failed(&error) {
                    events.push(AccountEvent::Banner(state.connection.banner()));
                }
                events.push(AccountEvent::ConnectFailed);
                let (attempt, wait) = state.connection.connect_failed();
                let driver = self.clone();
                self.spawn(async move {
                    tokio::time::sleep(wait).await;
                    let again = {
                        let mut state = driver.state();
                        if state.session.is_none() && state.connection.wait_over(attempt) { state.pending.clone() } else { None }
                    };
                    if let Some((account, credentials)) = again {
                        driver.connect(account, credentials);
                    }
                });
            }
        }
        self.progressed();
        self.tell(events);
    }

    /// The person trusted the certificate connecting stopped at: the account keeps it, and connecting goes on. The
    /// account as it is now, for the platform to keep.
    pub fn trust_certificate(&self, certificate: TrustedCertificate) -> Option<Account> {
        let (account, credentials) = {
            let mut state = self.state();
            let (account, _) = state.pending.as_mut()?;
            account.trust_certificate(certificate);
            state.pending.clone()?
        };
        self.connect(account.clone(), credentials);
        Some(account)
    }

    /// The network came or went (the platform's monitor). The banner says so at once; Client Push, the timers and the
    /// open conversation's wait for new messages follow; coming back connects at once where connecting had failed.
    /// Coming back, the account's requests take new connections first (`Client::reconnect`): one kept open from
    /// before may be gone without a word, and what is asked again at once would wait out its deadline on it.
    pub fn network_changed(&self, available: bool) {
        if available && !*self.inner.network.borrow() {
            let client = self.state().session.as_ref().map(|session| session.client.clone());
            if let Some(client) = client {
                client.reconnect();
            }
        }
        self.inner.network.send_if_modified(|up| std::mem::replace(up, available) != available);
        let (events, again) = {
            let mut state = self.state();
            if let Some(network) = &state.network {
                network.set_online(available);
            }
            if !state.connection.network_changed(available) {
                return;
            }
            let banner = state.connection.banner();
            let again = (available && state.session.is_none() && state.connection.has_trouble()).then(|| state.pending.clone()).flatten();
            if again.is_some() {
                state.connection.try_now();
            }
            (vec![AccountEvent::Banner(banner)], again)
        };
        self.tell(events);
        if let Some((account, credentials)) = again {
            self.connect(account, credentials);
        }
    }

    /// Retry, on the banner: the list and the notifications at once, or connecting again.
    pub fn retry(&self) {
        let again = {
            let mut state = self.state();
            if state.session.is_some() {
                None
            } else {
                let pending = state.pending.clone();
                if pending.is_some() {
                    state.connection.try_now();
                }
                Some(pending)
            }
        };
        match again {
            None => {
                self.refresh();
                self.fetch_notifications();
            }
            Some(Some((account, credentials))) => self.connect(account, credentials),
            Some(None) => {}
        }
    }

    /// The push server's certificate was trusted: Client Push connects at once.
    pub fn connect_push_again(&self) {
        if let Some(network) = &self.state().network {
            network.connect_again();
        }
    }

    /// Signs out here: everything stops, what the account had in memory goes, the app password is revoked on the
    /// server and the credential forgotten. The session that ended, for the platform to forget what it kept.
    pub fn sign_out(&self) -> Option<Session> {
        let session = {
            let mut state = self.state();
            state.pending = None;
            state.connecting = false;
            state.network = None;
            state.list = AccountList::default();
            state.inbox = Inbox::default();
            state.rings = Rings::default();
            state.notifications_failing = false;
            state.scheduled_here.clear();
            state.intents = Queue::default();
            state.kept_account = None;
            state.outboxes_restored = None;
            state.outcomes.clear();
            state.offline = false;
            state.offline_errors.clear();
            state.refresh.clear();
            state.kept.clear();
            // The rings went with the sign-in: what shows them goes.
            let wake = calls_changed(&mut state, []);
            (state.session.take(), wake)
        };
        let (session, wake) = session;
        if let Some(session) = &session {
            self.inner.app.leave(&AccountKey::of(&session.account));
        }
        self.tell(wake.into_iter().collect());
        self.inner.signin.send_modify(|signin| *signin += 1);
        self.progressed();
        if let Some(session) = &session {
            let (client, key, credentials) = (session.client.clone(), session.account.key(), self.inner.credentials.clone());
            self.spawn(async move {
                let _ = client.revoke_app_password(&IntentTicket::person()).await;
                let _ = credentials.delete(&key).await;
            });
        }
        session
    }

    /// Removes the account from this device (SPEC.md, "More than one account"): it signs out, its app password
    /// revoked where it is connected, its credential forgotten either way, and everything kept for it in `files`
    /// deleted, but for the names in `keep` should it be the last (`AccountFiles::forget`). The other accounts and
    /// theirs stay. True where the server was told.
    pub fn remove(&self, files: &crate::files::AccountFiles, keep: &[&str]) -> bool {
        let key = state_key(&self.state());
        // Read back at a start but never connected, it joined the app's store all the same.
        if let Some(key) = &key {
            self.inner.app.leave(key);
        }
        let told = self.sign_out().is_some();
        let Some(key) = key else { return told };
        if !told {
            let (credentials, kept) = (self.inner.credentials.clone(), key.as_str().to_string());
            self.spawn(async move {
                if let Err(error) = credentials.delete(&kept).await {
                    log::error!("the credential could not be forgotten: {error}");
                }
            });
        }
        if let Err(error) = files.forget(key.as_str(), keep) {
            log::error!("the account's files could not all be removed: {error}");
        }
        told
    }

    /// The server no longer accepts the app password (a 401, here or in a request the platform made): everything
    /// stops, and [`AccountEvent::SignedOutByServer`] says so, once, rather than retrying into Nextcloud's
    /// brute-force throttle.
    pub fn signed_out_by_server(&self) {
        let banner = {
            let mut state = self.state();
            let Some(gone) = state.session.take() else { return };
            self.inner.app.leave(&AccountKey::of(&gone.account));
            (state.connection.answered().then(|| state.connection.banner()), Self::signed_out(&mut state))
        };
        let (banner, wake) = banner;
        self.tell_signed_out(banner, wake);
    }

    /// What a sign-out by the server leaves of the account's state: nothing of the session, the list or what waits.
    fn signed_out(state: &mut State) -> Option<AccountEvent> {
        state.pending = None;
        state.connecting = false;
        state.network = None;
        // The list goes with the session, as at Sign Out: shown after the next sign-in (which may be another
        // account's), its rows would open conversations before that session is there.
        state.list = AccountList::default();
        state.inbox = Inbox::default();
        state.rings = Rings::default();
        state.notifications_failing = false;
        state.scheduled_here.clear();
        state.intents = Queue::default();
        state.offline = false;
        state.offline_errors.clear();
        state.refresh.clear();
        state.kept.clear();
        calls_changed(state, [])
    }

    fn tell_signed_out(&self, banner: Option<Option<Banner>>, wake: Option<AccountEvent>) {
        self.inner.signin.send_modify(|signin| *signin += 1);
        self.progressed();
        let mut events = vec![AccountEvent::SignedOutByServer];
        events.extend(wake);
        if let Some(banner) = banner {
            events.insert(0, AccountEvent::Banner(banner));
        }
        self.tell(events);
    }

    /// Whether the sign-in `signin` is still the current one.
    fn current(&self, signin: u64) -> bool {
        self.signin() == signin
    }

    /// Waits until the sign-in `signin` ends.
    fn ended(&self, signin: u64) -> impl std::future::Future<Output = ()> + Send + 'static {
        let mut receiver = self.inner.signin.subscribe();
        async move {
            while *receiver.borrow_and_update() == signin {
                if receiver.changed().await.is_err() {
                    return;
                }
            }
        }
    }

    // The list.

    /// Fetches the conversation list (incrementally, with a full list now and then): [`AccountEvent::ListUpdated`]
    /// once it is in. One at a time; asked for meanwhile, another follows.
    pub fn refresh(&self) {
        let (request, client) = {
            let mut state = self.state();
            let Some(client) = state.session.as_ref().map(|session| session.client.clone()) else { return };
            let Some(request) = state.list.request(crate::now_seconds()) else { return };
            (request, client)
        };
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move {
            let result = client.conversations(request.since).await;
            if !driver.current(signin) {
                return;
            }
            let again = driver.state().list.back();
            driver.list_answered(request, result);
            if again {
                driver.refresh();
            }
        });
    }

    /// Fetches the whole list, so a conversation left or deleted goes from it.
    pub fn refresh_fully(&self) {
        self.state().list.force_full_refresh();
        self.refresh();
    }

    fn list_answered(&self, request: crate::store::account_list::Request, result: talk_api::Result<talk_api::conversations::ConversationList>) {
        // The first list's answer, whatever it is, ends the wait for the session (`ready_session`); a failed one
        // leaves the list as it was, with the banner saying why.
        let first = !std::mem::replace(&mut self.state().listed, true);
        if first {
            self.progressed();
        }
        let fetched = match result {
            Ok(fetched) => fetched,
            Err(error) if error.status() == Some(401) => return self.signed_out_by_server(),
            Err(talk_api::Error::UntrustedCertificate(certificate)) => return self.tell(vec![AccountEvent::ListCertificateUntrusted(certificate)]),
            Err(error) => {
                let banner = {
                    let mut state = self.state();
                    state.connection.failed(&error).then(|| state.connection.banner())
                };
                if let Some(banner) = banner {
                    self.tell(vec![AccountEvent::Banner(banner)]);
                }
                return;
            }
        };
        let mut events = Vec::new();
        let mut unarchive_due = None;
        let (capabilities_changed, checks, retries, rises) = {
            let mut state = self.state();
            if state.connection.answered() {
                events.push(AccountEvent::Banner(state.connection.banner()));
            }
            let changes = state.list.answered(request, fetched);
            // A read marker moved elsewhere: the server drops the notifications it settles, unannounced.
            let rises = state.list.take_rises();
            let list = state.list.list();
            // The rings: each new call is checked before it rings (`ringing`, "The gate"); read off the list where
            // the call notifications do not ring them, and ended by it either way.
            let calling = self.calling(&state);
            let own_user = self.own_in(&state);
            let source = ring_source(&state);
            state.rings.set_source(source);
            let ring_changes = state.rings.list(list.all(), &own_user, calling.as_deref(), crate::now_seconds());
            let mut checks = Vec::new();
            let mut told = Vec::new();
            for change in ring_changes {
                match change {
                    RingChange::Check { conversation } => checks.push(conversation),
                    other => told.push(other),
                }
            }
            if !told.is_empty() {
                events.extend(calls_changed(&mut state, told));
            }
            // Unconfirmed leaves told again where the call is still on, forgotten where it is over.
            let has_call = |token: &str| list.get(token).map(|conversation| conversation.has_call);
            let (retries, call_over) = match state_key(&state) {
                Some(account) => {
                    let mut manager = self.app_calls();
                    let retries = manager.reconcile(&account, has_call);
                    (retries, manager.controls().list_answered(&account, request.sent(), has_call))
                }
                None => (Vec::new(), None),
            };
            events.push(AccountEvent::ListUpdated { removed: changes.removed, call_over });
            // The session's first list in: whether anything is archived settles the Unarchive default.
            if !std::mem::replace(&mut state.unarchive_looked, true) {
                let archived = list.all().any(|conversation| conversation.is_archived);
                unarchive_due = state.session.clone().map(|session| (session, archived));
            }
            (changes.capabilities_changed, checks, retries, rises)
        };
        if capabilities_changed {
            self.refresh_capabilities();
        }
        self.settle_read(&rises);
        if let Some(views) = self.inner.views.get() {
            for (token, _) in &rises {
                views.read_changed(token);
            }
        }
        // What was seen and not told (the connection was gone) goes now, and the intents that waited for the server.
        self.read_seen_everywhere();
        self.resume_intents();
        for (generation, token, client) in retries {
            let driver = self.clone();
            self.spawn(async move {
                let again = IntentTicket::protocol(ProtocolWrite::LeaveAgain);
                let outcome = AccountDriver::leave_call(&again, &client, &token).await;
                if outcome.is_ok() {
                    let _ = tokio::time::timeout(LEAVE_DEADLINE, client.leave_conversation(&again, &token)).await;
                }
                let notice = driver.leave_answered(generation, outcome);
                driver.tell(vec![AccountEvent::LeaveAnswered { generation, notice }]);
            });
        }
        self.refresh_own_status();
        self.tell(events);
        if let Some((session, archived)) = unarchive_due {
            self.settle_unarchive_default(&session, archived);
        }
        for conversation in checks {
            self.check_ring(conversation);
        }
        self.follow_scheduled();
    }

    /// Checks a new call before it rings (`ringing`, "The gate"), [`CALLER_WAIT`] at most for each answer: asks the
    /// server at once whether it rings for the account (`notification-state`, where the server has it), and reads
    /// the chat's newest messages where the list does not say who started the call, or where the server says stop
    /// (whether the account acted in this call). Then rings, named where the start was found, or holds it back. An
    /// answer that does not come is no reason to hold it back.
    fn check_ring(&self, mut conversation: Box<Conversation>) {
        let (client, asks, own_user) = {
            let state = self.state();
            let Some(session) = state.session.as_ref() else { return };
            (session.client.clone(), ring_client(&state), self.own_in(&state))
        };
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move {
            let token = conversation.token.clone();
            let history = || async { tokio::time::timeout(CALLER_WAIT, client.history(&token, None, CALLER_MESSAGES)).await.ok().and_then(Result::ok) };
            let asked = async {
                match &asks {
                    Some(asks) => tokio::time::timeout(CALLER_WAIT, asks.ringing(&token)).await.ok().and_then(Result::ok),
                    None => None,
                }
            };
            let needs_start = !crate::ringing::start_known(&conversation);
            let (answer, mut page) = tokio::join!(asked, async { if needs_start { history().await } else { None } });
            let stop = answer == Some(talk_api::ringing::Ringing::Stop);
            if stop && page.is_none() {
                page = history().await;
            }
            if let Some(start) = page.as_ref().and_then(|page| crate::ringing::call_start(&page.messages, conversation.call_start_time)) {
                conversation.last_message = Some(start.clone());
            }
            // A stop counts as the account's where the chat shows it acted, or cannot be read.
            let account_acted = stop && page.as_ref().is_none_or(|page| crate::ringing::stopped_by_the_account(&page.messages, &own_user, conversation.call_start_time));
            let ring = {
                let mut state = driver.state();
                if !driver.current(signin) {
                    return;
                }
                // What the list says now: this client joined meanwhile, say.
                if let Some(listed) = state.list.list().get(&token) {
                    conversation.participant_flags = listed.participant_flags;
                }
                let calling = driver.calling(&state);
                let change = state.rings.checked(&conversation, &own_user, answer, account_acted, calling.as_deref(), Instant::now());
                change.map(|change| calls_changed(&mut state, [change]))
            };
            let Some(wake) = ring else { return };
            driver.tell(wake.into_iter().collect());
            driver.watch_ring(token);
        });
    }

    /// A conversation a write outside the intents answered with (a room setting, a conversation made or found by a
    /// link): the server's snapshot as of now, newer than lists that left before. What was done here over it stays.
    /// The platform and the list's feeds hear.
    pub fn answer(&self, conversation: Conversation) {
        let token = conversation.token.clone();
        let rises = {
            let mut state = self.state();
            state.list.answer(conversation);
            state.list.take_rises()
        };
        self.list_touched();
        if !rises.is_empty() {
            self.settle_read(&rises);
            if let Some(views) = self.inner.views.get() {
                views.read_changed(&token);
            }
        }
    }

    /// The conversation open in the app (`None`: none is). Opening one reads it: the notifications about it to take
    /// off the desktop at once (the server's go as it is marked read, [`AccountDriver::read_seen`]). Its read state
    /// starts from its marker as the row shows it; a conversation no longer open or beside a call keeps only what was
    /// seen of its threads (`store::read`).
    pub fn set_open(&self, token: Option<&str>) -> Vec<i64> {
        let mut state = self.state();
        let before = state.list.open().map(str::to_string);
        state.list.set_open(token);
        let beside = state.beside.clone();
        Self::follow_views(&mut state, before, beside);
        token.map(|token| state.inbox.for_conversation(token)).unwrap_or_default()
    }

    /// The conversation shown beside a call, in the call window's chat (`None`: none shows), as the open one beside it
    /// (ARCHITECTURE.md, "One conversation in two places"): no notification alerts about it while it shows, whether its
    /// window is in use or not, as a call's window is watched; showing it takes its notifications off the desktop, as
    /// opening a conversation does. Its read state is the store's, one with the main window's where both show it.
    pub fn set_beside(&self, token: Option<&str>) -> Vec<i64> {
        let mut state = self.state();
        let before = state.beside.clone();
        state.beside = token.map(str::to_string);
        let open = state.list.open().map(str::to_string);
        Self::follow_views(&mut state, before, open);
        token.map(|token| state.inbox.for_conversation(token)).unwrap_or_default()
    }

    /// The read state follows the conversations the views show: `before`, the one a view showed until now, closes
    /// unless `other` (the other place) still shows it; the open and beside ones open, from the marker their row shows.
    fn follow_views(state: &mut State, before: Option<String>, other: Option<String>) {
        let showing: Vec<String> = [state.list.open().map(str::to_string), state.beside.clone()].into_iter().flatten().collect();
        if let Some(before) = before.filter(|before| !showing.contains(before) && other.as_ref() != Some(before)) {
            state.list.read_state(&before, |reads| reads.close(&before));
            state.pins.close(&before);
        }
        for token in showing {
            let Some(marker) = state.list.get(&token).map(|conversation| conversation.last_read_message) else { continue };
            state.list.read_state(&token, |reads| reads.open(&token, marker));
        }
    }

    /// Lets the driver tell the platform's views of a conversation that its read state changed
    /// (`ConversationEvent::ReadChanged`): the open conversations of this account. Given once, by the platform that
    /// opens them.
    pub fn watch_views(&self, views: crate::conversation::OpenConversations) {
        views.attach(Arc::new(StoreLink(Arc::downgrade(&self.inner))));
        let _ = self.inner.views.set(views);
    }

    /// What a view of the open conversation `token` draws (`store::open`): the conversation as the list shows it,
    /// what the person may do there and the pinned message for the bar. None while it is not in the list or signed
    /// out. Every view draws it again when told it changed (`ConversationEvent::Changed`).
    pub fn open_view(&self, token: &str) -> Option<OpenView> {
        Self::open_view_of(&self.state(), token)
    }

    fn open_view_of(state: &State, token: &str) -> Option<OpenView> {
        let session = state.session.as_ref()?;
        let conversation = state.list.get(token)?.clone();
        let here = crate::allowed::Here::of(&conversation, &session.capabilities(&conversation));
        let pin = state.pins.banner(token, conversation.hidden_pinned_id, crate::now_seconds()).cloned();
        let people = state.participants.view(token);
        Some(OpenView { conversation, here, pin, people })
    }

    /// A view of the open conversation `token` wants its participants (a group's header, the details' participants),
    /// and the bans where `bans`: fetched where none are known, the bans are new or what is known is older than
    /// `store::participants::FRESH`; from then on, fetched again after a membership notice or a change made here,
    /// while a view shows the conversation. They are drawn from [`AccountDriver::open_view`] (`people`), and every view
    /// hears when they change (`ConversationEvent::Changed`).
    pub fn want_participants(&self, token: &str, bans: bool) {
        let (fetch, read, account) = {
            let mut state = self.state();
            let state = &mut *state;
            let newest = state.list.get(token).and_then(|conversation| conversation.last_message.as_ref()).map_or(0, |message| message.id);
            let fetch = state.participants.want(token, bans, newest, Instant::now());
            (fetch, state.participants.read_cache(token), Self::account_now(state))
        };
        // What the disk kept shows until the server answers, and at a start without it.
        if let (true, Some(files), Some(account)) = (read, self.files(), account) {
            let (driver, token) = (self.clone(), token.to_string());
            self.spawn(async move {
                let read = tokio::task::spawn_blocking({
                    let token = token.clone();
                    move || files.cached_participants(&account, &token)
                })
                .await;
                let Ok(people) = read else { return };
                if driver.state().participants.cached(&token, people) {
                    driver.follow_open_views();
                }
            });
        }
        if fetch {
            self.fetch_participants(token);
        }
    }

    /// What views of the open conversation `token` draw of its participants (as [`AccountDriver::open_view`] has
    /// them), without the conversation; none while no view wants them.
    pub fn participants(&self, token: &str) -> Option<crate::store::participants::OpenPeople> {
        self.state().participants.view(token)
    }

    /// The account changed someone in `token` (promoted, removed, banned, permissions, people added): its participants
    /// are fetched again where a view wants them.
    pub fn participants_changed(&self, token: &str) {
        if self.state().participants.changed_here(token) {
            self.fetch_participants(token);
        }
    }

    /// The server answers again: the participants an open view wants whose fetch failed are fetched once more
    /// (`OpenParticipants::retry_failed`), so a view that said it could not reach the server fills in by itself.
    fn retry_participants(&self) {
        let tokens = {
            let mut state = self.state();
            if state.session.is_none() {
                return;
            }
            state.participants.retry_failed()
        };
        for token in tokens {
            self.fetch_participants(&token);
        }
    }

    /// Fetches the participants of an open conversation (and its bans where a view wants them); once in, its views
    /// follow. Another wanted meanwhile is made after it, and only its answer shows (`store::participants`).
    fn fetch_participants(&self, token: &str) {
        let (client, bans) = {
            let mut state = self.state();
            let Some(client) = state.session.as_ref().map(|session| session.client.clone()) else {
                state.participants.not_asked(token);
                return;
            };
            (client, state.participants.bans_wanted(token))
        };
        let (driver, signin, token) = (self.clone(), self.signin(), token.to_string());
        let kept = self.files().zip(Self::account_now(&self.state()));
        self.spawn(async move {
            let answer = match client.participants(&token, true).await {
                Ok(people) => {
                    let bans = if bans { client.bans(&token).await.ok() } else { None };
                    Ok((people, bans))
                }
                Err(error) => Err(crate::store::participants::Failed {
                    said: crate::failure::say(crate::failure::Action::ShowParticipants, &error),
                    briefly: crate::failure::briefly(&error),
                }),
            };
            if !driver.current(signin) {
                return;
            }
            // Kept for the next start; the bans are asked for again.
            if let (Ok((people, _)), Some((files, account))) = (&answer, kept) {
                let (token, people) = (token.clone(), people.clone());
                // Not waited for: the answer shows meanwhile.
                drop(tokio::task::spawn_blocking(move || {
                    if let Err(error) = files.keep_participants(&account, &token, &people) {
                        log::warn!("the participants were not kept: {error}");
                    }
                }));
            }
            let (changed, again) = driver.state().participants.fetched(&token, answer, Instant::now());
            if again {
                driver.fetch_participants(&token);
            }
            if changed {
                driver.follow_open_views();
            }
        });
    }

    /// The views of each open conversation hear that it changed in the store, where what they draw of it did
    /// ([`AccountDriver::open_view`]); a pin the store has not heard of has the pins asked for.
    fn follow_open_views(&self) {
        let Some(views) = self.inner.views.get() else { return };
        let tokens = views.tokens();
        let (changed, asks, people) = {
            let mut state = self.state();
            let state = &mut *state;
            state.told_views.retain(|token, _| tokens.contains(token));
            state.participants.retain(&tokens);
            state.threads.retain_pages(&tokens.iter().cloned().collect());
            let mut asks = Vec::new();
            let mut people = Vec::new();
            for token in &tokens {
                // Someone added, removed or promoted, from any device: the participants are fetched again.
                let last = state.list.get(token).and_then(|conversation| conversation.last_message.as_ref());
                if state.session.is_some() && state.participants.messages(token, last) {
                    people.push(token.clone());
                }
                let last_pinned = state.list.get(token).map(|conversation| conversation.last_pinned_id);
                if let (Some(last_pinned), true) = (last_pinned, state.session.is_some()) {
                    if state.pins.wants_list(token, last_pinned) {
                        asks.push(token.clone());
                    }
                }
            }
            let changed: Vec<String> = tokens
                .into_iter()
                .filter(|token| {
                    let now = Self::open_view_of(state, token);
                    // A view opened draws the store as it opens: told from its first change on.
                    state.told_views.insert(token.clone(), now.clone()).is_some_and(|before| before != now)
                })
                .collect();
            (changed, asks, people)
        };
        for token in changed {
            views.changed(&token);
        }
        for token in asks {
            self.ask_pins(&token);
        }
        for token in people {
            self.fetch_participants(&token);
        }
    }

    /// Asks for the server's pinned messages of an open conversation; once in, its views follow.
    fn ask_pins(&self, token: &str) {
        let Some(client) = self.state().session.as_ref().map(|session| session.client.clone()) else { return };
        let (driver, signin, token) = (self.clone(), self.signin(), token.to_string());
        self.spawn(async move {
            let listed = client.pinned_messages(&token, 10).await.ok();
            if !driver.current(signin) {
                return;
            }
            if driver.state().pins.listed(&token, listed) {
                driver.follow_open_views();
            }
        });
    }

    /// The views of `token` hear that its read state changed, the row follows, and the disk keeps it.
    fn read_changed(&self, token: &str, row_changed: bool) {
        if let Some(views) = self.inner.views.get() {
            views.read_changed(token);
        }
        if row_changed {
            self.list_touched();
        } else {
            self.keep_list_soon();
        }
    }

    /// What a view of the conversation draws of its read state (`store::read::Reading`): what was seen of its threads
    /// for the summaries, the jump button's count, the threads with new replies and their count, and whether Mark
    /// Unread from Here holds the marker.
    pub fn reading(&self, token: &str) -> Reading {
        self.state().list.reads().reading(token)
    }

    /// The replies from others not seen in a conversation's threads: its Threads count, open or not.
    pub fn thread_replies(&self, token: &str) -> u32 {
        self.state().list.reads().replies(token)
    }

    /// Every conversation's Threads count where it has one (`AccountDriver::thread_replies`), for the list's rows.
    pub fn threads_replies(&self) -> HashMap<String, u32> {
        self.state().list.reads().all_replies()
    }

    /// A view has these rows on screen while its window is in use (`store::read::Reads::saw`): `newest`, the newest
    /// message they stand for, `keys` their keys, `at_foot` whether the newest row shows. Every view of the
    /// conversation hears what changed. Nothing is sent: [`AccountDriver::read_seen`] sends the marker.
    pub fn saw(&self, token: &str, newest: i64, keys: &[&str], at_foot: bool) -> bool {
        let (changed, row_changed) = self.state().list.read_state(token, |reads| reads.saw(token, newest, keys, at_foot));
        if changed {
            self.read_changed(token, row_changed);
        }
        changed
    }

    /// A thread's own view shows it up to this reply: its replies up to it are seen, in every view and the row.
    pub fn saw_thread(&self, token: &str, root: i64, up_to: i64) -> bool {
        let (changed, row_changed) = self.state().list.read_state(token, |reads| reads.saw_thread(token, root, up_to));
        if changed {
            self.read_changed(token, row_changed);
        }
        changed
    }

    /// The read marker follows what the person has seen (SPEC.md, "The read marker"): the marker for it is sent as an
    /// intent of the person's (`Gesture::Seen`), where there is one to send; its notifications are dismissed as it
    /// goes. The views call it once what is on screen has settled.
    pub fn read_seen(&self, token: &str) {
        let action = {
            let mut state = self.state();
            let Some(key) = state.session.as_ref().map(|session| AccountKey::of(&session.account).conversation(token)) else { return };
            let Some(up_to) = state.list.reads().to_send(token) else { return };
            state.list.read_state(token, |reads| reads.asking(token, up_to));
            Action::MarkRead { conversation: key, up_to }
        };
        self.act(Origin::Person(Gesture::Seen), action);
    }

    /// Sends what was seen and not yet told in every conversation a view shows: the connection is back.
    fn read_seen_everywhere(&self) {
        let tokens: Vec<String> = {
            let state = self.state();
            [state.list.open().map(str::to_string), state.beside.clone()].into_iter().flatten().collect()
        };
        for token in tokens {
            self.read_seen(&token);
        }
    }

    /// Mark Unread from Here on `message`, with the "New Messages" line at `line` before it: the marker is held at
    /// once in every view, and goes back to the message before it on the server. The marker it moved back from, for
    /// Undo; refused, the line to draw again with the error.
    pub async fn mark_unread_from(&self, token: &str, message: i64, line: i64) -> Result<i64, (crate::failure::Failure, Option<i64>)> {
        let (key, moved) = {
            let mut state = self.state();
            let key = state.session.as_ref().map(|session| AccountKey::of(&session.account).conversation(token));
            let (moved, _) = state.list.read_state(token, |reads| reads.mark_unread_from(token, message, line));
            (key, moved)
        };
        let (Some(key), Some((to, before))) = (key, moved) else {
            return Err((crate::failure::Failure::from(crate::i18n::tr("The message is gone from the conversation").to_string()), self.unread_from_failed(token)));
        };
        self.read_changed(token, false);
        match self.act_and_wait(Origin::Person(Gesture::Menu), Action::MarkUnreadFrom { conversation: key, message, to }).await {
            Ok(_) => Ok(before),
            Err(error) => Err((crate::failure::Failure::of(crate::failure::Action::MarkUnread, &error), self.unread_from_failed(token))),
        }
    }

    fn unread_from_failed(&self, token: &str) -> Option<i64> {
        let (line, row_changed) = self.state().list.read_state(token, |reads| reads.unread_from_failed(token));
        self.read_changed(token, row_changed);
        line
    }

    /// Undo after Mark Unread from Here: the marker goes back to where it was, and what is on screen reads again. The
    /// line to draw it at; none where there is nothing to take back (the person wrote or came back since).
    pub fn undo_mark_unread(&self, token: &str) -> Option<i64> {
        let ((marker, line), key) = {
            let mut state = self.state();
            let key = state.session.as_ref().map(|session| AccountKey::of(&session.account).conversation(token))?;
            let (undo, _) = state.list.read_state(token, |reads| reads.take_undo(token));
            (undo?, key)
        };
        self.act(Origin::Person(Gesture::Undo), Action::MoveReadMarker { conversation: key, to: marker });
        self.read_changed(token, false);
        Some(line)
    }

    /// The person came back to the conversation, or wrote in it: what is on screen reads it again (the hold of Mark
    /// Unread from Here goes).
    pub fn came_back(&self, token: &str) {
        let ((), row_changed) = self.state().list.read_state(token, |reads| reads.release(token));
        self.read_changed(token, row_changed);
    }

    /// The open conversation's newest message: its row follows it. True when the row changed. It never unarchives
    /// the conversation, whoever wrote it: what the person sends from this app does ([`AccountDriver::wrote`]).
    pub fn timeline_newest(&self, token: &str, newest: &Message) -> bool {
        let changed = self.state().list.timeline_newest(token, newest);
        if changed {
            self.follow_scheduled();
        }
        changed
    }

    /// The session's client, telling this driver what the person writes from the app, through it or any of its
    /// clones (`talk_api::Writing`): every kind of send the apps have goes through it.
    fn watching(&self, client: Client) -> Client {
        let inner = Arc::downgrade(&self.inner);
        client.on_writing(move |writing| {
            if let Some(inner) = inner.upgrade() {
                AccountDriver { inner }.wrote(writing);
            }
        })
    }

    /// The person wrote into a conversation from the app (SPEC.md, "Archived conversations"): a message posted there
    /// unarchives it, whatever kind it was (text, a reply, a thread's, a file, a voice message, a location, a poll,
    /// a message passed on to it); one scheduled is followed until Talk posts it, which unarchives it then
    /// (`send_later::ScheduledHere`). Talk itself never unarchives on one's own messages; writing in an archived
    /// conversation says it is in use again, as in Signal and WhatsApp. What another client of the account sends
    /// does not: it never comes here.
    fn wrote(&self, writing: talk_api::Writing<'_>) {
        match writing {
            talk_api::Writing::Posted { token } => self.unarchive_after_writing(token),
            talk_api::Writing::Scheduled { token, id, send_at } => {
                self.state().scheduled_here.scheduled(token, id, send_at);
                self.keep_scheduled();
            }
            talk_api::Writing::Unscheduled { id, .. } => {
                self.state().scheduled_here.unscheduled(id);
                self.keep_scheduled();
            }
        }
    }

    /// Unarchives the conversation the person wrote in, where it is archived (`conversations::unarchives_after_writing`):
    /// an intent, a consequence of the writing, so the row comes back at once and a refusal fetches the
    /// conversation, which puts it back.
    fn unarchive_after_writing(&self, token: &str) {
        let Some(key) = self.key(token) else { return };
        let archived = self.state().list.get(token).is_some_and(crate::conversations::unarchives_after_writing);
        if archived {
            let origin = Origin::Consequence { of: None, rule: ConsequenceRule::UnarchiveAfterWriting };
            self.act(origin, Action::SetArchived { conversation: key, archived: false });
        }
    }

    /// Asks after the messages scheduled here whose time has passed in conversations that had activity since
    /// (`send_later::ScheduledHere::due`): one posted unarchives its conversation.
    fn follow_scheduled(&self) {
        let (due, client) = {
            let mut state = self.state();
            if state.scheduled_here.is_empty() {
                return;
            }
            let Some(client) = state.session.as_ref().map(|session| session.client.clone()) else { return };
            let state = &mut *state;
            let list = &state.list;
            let due = state.scheduled_here.due(crate::now_seconds(), |token| list.get(token).map(|conversation| conversation.last_activity));
            (due, client)
        };
        for token in due {
            let (driver, client, signin) = (self.clone(), client.clone(), self.signin());
            self.spawn(async move {
                let Ok(listed) = client.scheduled_messages(&token).await else { return };
                if !driver.current(signin) {
                    return;
                }
                let (posted, changed) = {
                    let mut state = driver.state();
                    let before = state.scheduled_here.waiting().len();
                    let posted = state.scheduled_here.listed(&token, &listed, crate::now_seconds());
                    (posted, state.scheduled_here.waiting().len() != before)
                };
                if changed {
                    driver.keep_scheduled();
                }
                if posted {
                    driver.unarchive_after_writing(&token);
                }
            });
        }
    }

    // The intents (ARCHITECTURE.md, "The store"): every change the person makes to a conversation's row, from either
    // app, goes through `act`. Its pending fields show at once (`Action::pending`), its request leaves in its lane's
    // turn with the intent's ticket, and its answer or refusal ends it; a refusal fetches that conversation alone,
    // never the whole list (docs/store.md, F5).

    /// The account signed in, by its key.
    pub fn account_key(&self) -> Option<AccountKey> {
        state_key(&self.state())
    }

    /// One of the signed-in account's conversations, by its key.
    pub fn key(&self, token: &str) -> Option<ConversationKey> {
        // A token never holds a space: one that does is a conversation's id (`ConversationKey::id`) whose account is
        // not here, and nothing is done in its name on this account's server.
        if token.contains(' ') {
            return None;
        }
        self.account_key().map(|account| account.conversation(token))
    }

    /// Queues an intent: what it changes shows at once, and it is sent in its turn. Its outcome goes to nobody (the
    /// list shows it); [`AccountDriver::act_and_wait`] waits for it.
    pub fn act(&self, origin: Origin, action: Action) -> IntentId {
        self.queue(origin, action, None)
    }

    /// Queues an intent and waits for its outcome: the server's answer (the conversation where it carries one; a new
    /// one-to-one's), or its refusal, whose words the caller shows. An intent a newer one replaced before it was sent
    /// ends as answered, with nothing.
    pub async fn act_and_wait(&self, origin: Origin, action: Action) -> talk_api::Result<Acted> {
        let what = action.what();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.queue(origin, action, Some(sender));
        // Dropped unanswered: signed out meanwhile.
        receiver.await.unwrap_or(Err(talk_api::Error::SignedOut { what }))
    }

    /// Queues an agent's intent that waits for the person's confirmation in the app (`Action::needs_confirmation`):
    /// nothing is sent until [`AccountDriver::confirm`] releases it, and [`AccountDriver::decline`] drops it unsent.
    /// Its number, and its outcome to wait for once released.
    pub fn act_held(&self, origin: Origin, action: Action) -> (IntentId, tokio::sync::oneshot::Receiver<talk_api::Result<Acted>>) {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let id = self.queue(origin, action, Some(sender));
        (id, receiver)
    }

    /// The person confirmed the intent awaiting it (Send in the app's dialog): it goes in its lane's turn. Whether it
    /// was waiting for that.
    pub fn confirm(&self, intent: IntentId) -> bool {
        let lane = {
            let mut state = self.state();
            if !state.intents.confirm(intent) {
                return false;
            }
            state.intents.get(intent).map(|queued| queued.intent.action.lane())
        };
        if let Some(lane) = lane {
            self.run_lane(lane);
        }
        true
    }

    /// The person declined the intent awaiting confirmation, or did not answer: it goes unsent, and what waits behind
    /// it in its lane goes on. Whether it was waiting.
    pub fn decline(&self, intent: IntentId) -> bool {
        let declined = self.state().intents.decline(intent);
        let Some(declined) = declined else { return false };
        self.run_lane(declined.intent.action.lane());
        true
    }

    fn queue(&self, origin: Origin, action: Action, waiter: Option<Waiter>) -> IntentId {
        let what = action.what();
        let mut threads_changed = None;
        let (intent, replaced, changed) = {
            let mut state = self.state();
            let state = &mut *state;
            let id = state.intents.next_id();
            // A message is kept in its outbox before the account connects, to go once it has; nothing else is.
            let kept = matches!(action, Action::Send { .. }) && state.kept_account.is_some();
            if state.session.is_none() && !kept {
                if let Some(waiter) = waiter {
                    let _ = waiter.send(Err(talk_api::Error::SignedOut { what }));
                }
                return id;
            }
            // Kept before the account connects: its caller hears now that it waits; it goes by itself once connected.
            let waiter = match waiter {
                Some(waiter) if state.session.is_none() => {
                    let _ = waiter.send(Ok(Acted { waiting: true, ..Acted::default() }));
                    None
                }
                waiter => waiter,
            };
            // A status on its way: an own status asked for before it is out of date when it answers.
            if matches!(action, Action::SetStatus { .. } | Action::SetStatusMessage { .. } | Action::SetWholeStatus { .. }) {
                state.status_asked += 1;
            }
            let (intent, replaced) = state.intents.push(Intent { id, origin, action }, waiter);
            let mut changed = state.list.change(&intent);
            if state.threads.change(&intent) {
                threads_changed = intent.action.conversation().map(|key| key.token.clone());
            }
            match &intent.action {
                // Marking unread or moving the marker by hand: the open conversation's read marks no longer hold.
                Action::MarkUnread { conversation } | Action::MoveReadMarker { conversation, .. } | Action::MarkUnreadFrom { conversation, .. } => {
                    changed |= state.list.forget_read_mark(&conversation.token);
                }
                _ => {}
            }
            (intent, replaced, changed)
        };
        for queued in replaced {
            if let Some(waiter) = queued.waiter {
                let _ = waiter.send(Ok(Acted::default()));
            }
        }
        if changed {
            self.list_touched();
        }
        if let (true, Some(key)) = (intent.action.is_message(), intent.action.conversation()) {
            // Shown at once in its timeline, and a message on disk before anything goes (PRINCIPLES.md, 1).
            let token = key.token.clone();
            self.lane_changed_now(&token);
        }
        if let Some(token) = threads_changed {
            self.threads_changed(&token);
        }
        self.run_lane(intent.action.lane());
        self.read_other_copies(&intent);
        self.mark_other_copies(&intent);
        intent.id
    }

    /// Marking a federated pair's copy sensitive, or not, marks its other copies so too, where their own flag
    /// differs (`store::pairs`): one conversation, sensitive once, whichever copy the person reads and writes as
    /// later. With no lock held, as [`AccountDriver::read_other_copies`].
    fn mark_other_copies(&self, intent: &Intent) {
        let Action::SetSensitive { conversation, sensitive } = &intent.action else { return };
        if matches!(intent.origin, Origin::Consequence { rule: ConsequenceRule::SensitivePairedCopy, .. }) {
            return;
        }
        let app = self.inner.app.clone();
        for other in app.pairs().others(conversation) {
            let Some(driver) = app.account(&other.account) else { continue };
            if driver.own_sensitive(&other.token) != *sensitive {
                driver.act(Origin::Consequence { of: Some(intent.id), rule: ConsequenceRule::SensitivePairedCopy }, Action::SetSensitive { conversation: other, sensitive: *sensitive });
            }
        }
    }

    /// A read of a federated pair's copy reads its other copies too (`store::pairs`), as far as each has not read
    /// that far: one conversation, read once. Message ids are the host's on every copy, so the marker is the same id.
    /// A copy whose server keeps no read marker (no `chat-read-marker`) is left. With no lock held: it asks the app's
    /// store, which reads every account's list.
    fn read_other_copies(&self, intent: &Intent) {
        let Action::MarkRead { conversation, up_to } = &intent.action else { return };
        if matches!(intent.origin, Origin::Consequence { rule: ConsequenceRule::ReadPairedCopy, .. }) {
            return;
        }
        let app = self.inner.app.clone();
        for other in app.pairs().others(conversation) {
            let Some(driver) = app.account(&other.account) else { continue };
            let Some(copy) = driver.conversation(&other.token) else { continue };
            // A read to the newest (from a proxy's copy) reads the host's copy up to its last message, which it names.
            let up_to = match copy.last_message.as_ref().map(|message| message.id).filter(|id| *id > 0) {
                Some(last) if *up_to == crate::store::intents::NEWEST => last,
                _ => *up_to,
            };
            if copy.last_read_message < up_to && driver.keeps_read_marker() {
                driver.act(Origin::Consequence { of: Some(intent.id), rule: ConsequenceRule::ReadPairedCopy }, Action::MarkRead { conversation: other, up_to });
            }
        }
    }

    /// Whether the account's server keeps a read marker (`chat-read-marker`), which Talk 25 keeps in a federated
    /// conversation too (it is not among its `features-local`).
    fn keeps_read_marker(&self) -> bool {
        let state = self.state();
        state.session.as_ref().and_then(|session| session.capabilities.talk.as_ref()).is_some_and(|talk| talk.has("chat-read-marker"))
    }

    /// Sends the intents of one lane, one at a time, in order, until none waits there. A conversation's messages lane
    /// is the outbox's (`driver::messages`).
    fn run_lane(&self, lane: Lane) {
        if let Lane::Messages(key) = lane {
            return self.run_messages(key, true);
        }
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move {
            loop {
                let (intent, sent, client) = {
                    let mut state = driver.state();
                    if !driver.current(signin) {
                        return;
                    }
                    // What found the server out of reach waits for it to answer again ([`AccountDriver::resume_intents`]).
                    if state.offline && state.intents.waits_for_server(&lane) {
                        return;
                    }
                    let Some(intent) = state.intents.next(&lane) else { return };
                    let Some(client) = state.session.as_ref().map(|session| session.client.clone()) else { return };
                    let sent = state.list.tick();
                    state.intents.sent(intent.id, sent);
                    state.list.intent_sent(&intent, sent);
                    state.threads.sent(&intent, sent);
                    (intent, sent, client)
                };
                let withdraw = if let Action::MarkRead { conversation, up_to } = &intent.action { driver.read_notifications(&conversation.token, *up_to) } else { Vec::new() };
                let result = send(&client, &intent).await;
                if !driver.current(signin) {
                    return;
                }
                driver.finish(intent, sent, result, withdraw);
            }
        });
    }

    /// The notifications about a conversation up to a message, read by the person's Mark as Read: taken off here and
    /// dismissed on the server, on every device (history and waiting never mark them read).
    fn read_notifications(&self, token: &str, up_to: i64) -> Vec<i64> {
        let (withdraw, client) = {
            let mut state = self.state();
            let withdraw = state.inbox.read_up_to(token, up_to);
            for id in &withdraw {
                state.inbox.dismissed(*id);
            }
            (withdraw, state.session.as_ref().map(|session| session.client.clone()))
        };
        if let (false, Some(client)) = (withdraw.is_empty(), client) {
            let ids = withdraw.clone();
            self.spawn(async move {
                for id in ids {
                    let _ = client.delete_notification(&IntentTicket::consequence(ConsequenceRule::DismissReadNotifications), id).await;
                }
            });
        }
        withdraw
    }

    /// An intent's request came back: answered, its answer is the server's word from then on; refused, its pending
    /// fields go and the conversation is fetched alone (docs/store.md, 3.4).
    fn finish(&self, intent: Intent, sent: Clock, result: talk_api::Result<Acted>, withdraw: Vec<i64>) {
        if matches!(&result, Err(error) if error.status() == Some(401)) {
            self.state().intents.finish(intent.id);
            return self.signed_out_by_server();
        }
        let result = match result {
            Err(error) if intent.action.waits_offline() && matches!(crate::failure::Kind::of(&error), crate::failure::Kind::Unreachable | crate::failure::Kind::Timeout) => {
                return self.wait_for_server(&intent, error);
            }
            other => other,
        };
        let mut removed = Vec::new();
        let mut read_changed = None;
        let (waiter, reply, rises) = {
            let mut state = self.state();
            let state = &mut *state;
            let waiter = state.intents.finish(intent.id).and_then(|queued| queued.waiter);
            let key = intent.action.conversation().cloned();
            let reply = match result {
                Ok(Acted { conversation: answer, thread, .. }) => {
                    if intent.action.is_thread() {
                        let finished = state.list.clock();
                        state.threads.answered(&intent, finished, thread.clone());
                    }
                    // The read state takes the marker the server took from here.
                    match &intent.action {
                        Action::MarkRead { conversation, up_to } => {
                            let token = conversation.token.clone();
                            // A read to the newest learns the id it read to from the answer (or, without one, from
                            // the conversation fetched alone).
                            let marker = if *up_to == crate::store::intents::NEWEST { answer.as_ref().map(|answered| answered.last_read_message) } else { Some(*up_to) };
                            match (marker, &key) {
                                (Some(marker), _) => {
                                    state.list.read_state(&token, |reads| reads.answered(&token, marker));
                                }
                                (None, Some(key)) => mark_stale(state, key.clone()),
                                (None, None) => {}
                            }
                            read_changed = Some(token);
                        }
                        Action::MarkUnreadFrom { conversation, to, .. } | Action::MoveReadMarker { conversation, to } => {
                            let token = conversation.token.clone();
                            state.list.read_state(&token, |reads| reads.moved_to(&token, *to));
                            read_changed = Some(token);
                        }
                        _ => {}
                    }
                    match (&intent.action, &key) {
                        (Action::Leave { .. } | Action::DeleteConversation { .. }, Some(key)) => {
                            state.list.gone(&key.token);
                            removed.push(key.token.clone());
                        }
                        _ => {
                            state.list.intent_answered(&intent, sent, answer.clone());
                        }
                    }
                    // Mark as Unread and moving the marker answer the conversation only with `federation-v1`: without
                    // it, the conversation is fetched alone, not the whole list.
                    if let (Action::MarkUnread { .. } | Action::MoveReadMarker { .. } | Action::MarkUnreadFrom { .. }, None, Some(key)) = (&intent.action, &answer, &key) {
                        mark_stale(state, key.clone());
                    }
                    Ok(Acted { conversation: answer, thread, ..Acted::default() })
                }
                Err(error) => {
                    state.list.intent_failed(&intent);
                    state.threads.failed(&intent);
                    // What was seen is asked for again with the next look, or once the connection is back.
                    if let Action::MarkRead { conversation, .. } = &intent.action {
                        let token = conversation.token.clone();
                        state.list.read_state(&token, |reads| reads.failed(&token));
                    }
                    if let Some(key) = key {
                        mark_stale(state, key);
                    }
                    Err(error)
                }
            };
            (waiter, reply, state.list.take_rises())
        };
        // Mark Read took the notifications it read off the desktop (and dismissed them on the server).
        if !withdraw.is_empty() {
            self.tell(vec![AccountEvent::Withdraw(withdraw.clone())]);
        }
        self.settle_read(&rises);
        if let Some(token) = read_changed {
            if let Some(views) = self.inner.views.get() {
                views.read_changed(&token);
            }
        }
        if let Err(error) = &reply {
            eprintln!("vox-nubis: {} failed: {}", intent.action.what(), crate::failure::redact(&error.to_string()));
        }
        match waiter {
            Some(waiter) => {
                let _ = waiter.send(reply);
            }
            None => self.feed_outcome(&intent, reply.as_ref().err()),
        }
        // A thread's views draw what the answer or the refusal left.
        if let (true, Some(key)) = (intent.action.is_thread(), intent.action.conversation()) {
            self.threads_changed(&key.token);
        }
        // The status as the server has it then, shown by the apps' status menus.
        if matches!(intent.action, Action::SetStatus { .. } | Action::SetStatusMessage { .. } | Action::SetWholeStatus { .. }) {
            self.refresh_own_status();
        }
        self.tell(vec![AccountEvent::ListUpdated { removed, call_over: None }]);
        self.plan_refresh();
    }

    /// The intent's request found the server out of reach: it waits, its fields still shown, until the server
    /// answers again ([`AccountDriver::resume_intents`]), and is dropped with `error`'s words if that takes longer
    /// than `OFFLINE_LIMIT` (D5), counted from the first time it found the server out of reach.
    fn wait_for_server(&self, intent: &Intent, error: talk_api::Error) {
        let (first, since) = {
            let mut state = self.state();
            let first = state.intents.get(intent.id).is_some_and(|queued| queued.offline_since.is_none());
            if !state.intents.wait_for_server(intent.id, Instant::now()) {
                return;
            }
            state.offline = true;
            state.offline_errors.insert(intent.id, error);
            (first, state.intents.get(intent.id).and_then(|queued| queued.offline_since))
        };
        log::info!("{} waits for the server", intent.action.what());
        // Its row takes the waiting look (`AccountDriver::waiting_for_server`).
        self.list_touched();
        if first {
            let (driver, signin) = (self.clone(), self.signin());
            self.spawn(async move {
                tokio::time::sleep(crate::store::intents::OFFLINE_LIMIT).await;
                if driver.current(signin) {
                    driver.expire_offline_at(Instant::now());
                }
            });
        } else if since.is_some_and(|since| since.elapsed() >= crate::store::intents::OFFLINE_LIMIT) {
            // Its timer ran while it was on its way again: the limit counts from the first time it found the server
            // out of reach, so it has waited long enough.
            self.expire_offline_at(Instant::now());
        }
    }

    /// The conversations with a change made here that waits for the server to be reached again (D5): their rows have
    /// the waiting look until it goes, or is dropped after `store::intents::OFFLINE_LIMIT`. The list's feeds hear when
    /// this changes. Before the account connects (a start offline), every conversation with a message kept from the
    /// last run waits so.
    pub fn waiting_for_server(&self) -> std::collections::HashSet<String> {
        let state = self.state();
        let mut waiting: std::collections::HashSet<String> = state.intents.conversations_waiting_for_server().into_iter().collect();
        if state.session.is_none() {
            let messages = state.intents.entries().iter().filter(|queued| queued.intent.action.new_message().is_some());
            waiting.extend(messages.filter_map(|queued| queued.intent.action.conversation().map(|key| key.token.clone())));
        }
        waiting
    }

    /// The server answers again: the intents that waited for it go, in their lanes' order.
    fn resume_intents(&self) {
        let lanes = {
            let mut state = self.state();
            if !std::mem::take(&mut state.offline) {
                return;
            }
            state.intents.lanes_waiting()
        };
        for lane in lanes {
            self.run_lane(lane);
        }
    }

    /// The intents that waited for the server too long go unsent: their fields show the server's values again, and
    /// what waits for each hears why it failed.
    fn expire_offline_at(&self, now: Instant) {
        let ended: Vec<(Queued<Waiter>, Option<talk_api::Error>)> = {
            let mut state = self.state();
            let state = &mut *state;
            let expired = state.intents.expired(now);
            expired
                .into_iter()
                .map(|queued| {
                    state.list.intent_failed(&queued.intent);
                    state.threads.failed(&queued.intent);
                    if let Action::MarkRead { conversation, .. } = &queued.intent.action {
                        let token = conversation.token.clone();
                        state.list.read_state(&token, |reads| reads.failed(&token));
                    }
                    let error = state.offline_errors.remove(&queued.intent.id);
                    (queued, error)
                })
                .collect()
        };
        if ended.is_empty() {
            return;
        }
        for (queued, error) in ended {
            log::info!("{} waited too long for the server", queued.intent.action.what());
            if let (true, Some(key)) = (queued.intent.action.is_thread(), queued.intent.action.conversation()) {
                self.threads_changed(&key.token);
            }
            let what = queued.intent.action.what();
            let error = error.unwrap_or(talk_api::Error::SignedOut { what });
            if let (true, Some(key)) = (queued.intent.action.is_message(), queued.intent.action.conversation()) {
                // An edit, a deletion or a reaction: the server's message shows again.
                let token = key.token.clone();
                self.lane_changed_now(&token);
            }
            match queued.waiter {
                Some(waiter) => {
                    let _ = waiter.send(Err(error));
                }
                None if queued.intent.action.is_message() => {
                    // Said once: in the conversation where it is open, else in the feed.
                    let words = crate::failure::say(queued.intent.action.failure_action(), &error);
                    let event = crate::conversation::ConversationEvent::Problem(words.clone());
                    self.say_failure(&queued.intent, event, words, Some(crate::failure::Kind::of(&error)));
                }
                None => self.feed_outcome(&queued.intent, Some(&error)),
            }
        }
        self.list_touched();
    }

    // Targeted refresh (`store::refresh`).

    /// The conversation is stale: it is fetched alone, rather than wait for the next list (a refusal elsewhere, a
    /// conversation the server said changed).
    pub fn stale(&self, token: &str) {
        let Some(key) = self.key(token) else { return };
        mark_stale(&mut self.state(), key);
        self.plan_refresh();
    }

    /// Fetches what is stale and due (`store::refresh::Refresh::plan`): each conversation alone while they are few,
    /// one list where they are more; and sets the timer for marks still gathering.
    fn plan_refresh(&self) {
        let (plan, client) = {
            let mut state = self.state();
            let Some(client) = state.session.as_ref().map(|session| session.client.clone()) else { return };
            (state.refresh.plan(Instant::now()), client)
        };
        if let Some(at) = plan.wake {
            let (driver, signin) = (self.clone(), self.signin());
            self.spawn(async move {
                tokio::time::sleep_until(tokio::time::Instant::from_std(at)).await;
                if !driver.current(signin) {
                    return;
                }
                driver.state().refresh.woke(at);
                driver.plan_refresh();
            });
        }
        if plan.list {
            self.refresh();
        }
        for key in plan.rooms {
            let (driver, client, signin) = (self.clone(), client.clone(), self.signin());
            let sent = self.state().list.tick();
            self.spawn(async move {
                let result = client.conversation(&key.token).await;
                if !driver.current(signin) {
                    return;
                }
                driver.fetched_alone(&key, sent, result);
            });
        }
    }

    fn fetched_alone(&self, key: &ConversationKey, sent: Clock, result: talk_api::Result<Conversation>) {
        self.take_fetched(key, sent, result, true);
    }

    /// A conversation fetched for something that waits on it (an alert's title), outside the planner.
    fn fetched_unplanned(&self, key: &ConversationKey, sent: Clock, result: talk_api::Result<Conversation>) {
        self.take_fetched(key, sent, result, false);
    }

    fn take_fetched(&self, key: &ConversationKey, sent: Clock, result: talk_api::Result<Conversation>, planned: bool) {
        let answer = match result {
            Ok(conversation) => Some(Some(conversation)),
            Err(error) if error.status() == Some(401) => return self.signed_out_by_server(),
            // Gone: deleted, or the account removed from it.
            Err(error) if error.status() == Some(404) => Some(None),
            // Not answered: the next list brings it.
            Err(_) => None,
        };
        let (changed, again, rises, checks, told) = {
            let mut state = self.state();
            let state = &mut *state;
            let changed = answer.map(|answer| (answer.is_none(), state.list.fetched_alone(&key.token, sent, answer)));
            let rises = state.list.take_rises();
            // The rings' list rules for it alone: a call's start checked before it rings, its end stopping the ring.
            let (mut checks, mut told) = (Vec::new(), None);
            if let Some(conversation) = state.list.get(&key.token).cloned() {
                let calling = self.calling(state);
                let own_user = self.own_in(state);
                let mut others = Vec::new();
                for change in state.rings.fetched_alone(&conversation, &own_user, calling.as_deref(), crate::now_seconds()) {
                    match change {
                        RingChange::Check { conversation } => checks.push(conversation),
                        other => others.push(other),
                    }
                }
                if !others.is_empty() {
                    told = calls_changed(state, others);
                }
            }
            (changed, planned && state.refresh.back(key, Instant::now()), rises, checks, told)
        };
        if let Some((gone, true)) = changed {
            let removed = if gone { vec![key.token.clone()] } else { Vec::new() };
            self.tell(vec![AccountEvent::ListUpdated { removed, call_over: None }]);
        }
        if let Some(event) = told {
            self.tell(vec![event]);
        }
        for conversation in checks {
            self.check_ring(conversation);
        }
        if !rises.is_empty() {
            self.settle_read(&rises);
            if let Some(views) = self.inner.views.get() {
                views.read_changed(&key.token);
            }
        }
        if again {
            self.plan_refresh();
        }
    }

    /// Read markers rose in a snapshot (a list, a conversation fetched alone, an answer): the notifications about
    /// messages up to them leave the desktop at once, and the notifications are fetched again, so the server's list
    /// confirms it (docs/store.md, 4.5). Talk drops a chat notification at or before the marker as its list is next
    /// read, but keeps a reaction's; a call's goes with its ring.
    fn settle_read(&self, rises: &[(String, i64)]) {
        if rises.is_empty() {
            return;
        }
        let settled = self.state().inbox.settled_by_read(rises);
        if settled.is_empty() {
            return;
        }
        self.tell(vec![AccountEvent::Withdraw(settled)]);
        self.fetch_notifications();
    }

    /// The open conversation's timeline changed (a snapshot's `items`; `newest`, the newest message the server gave,
    /// none before it gave anything; `cached`: as kept on this device, not yet from the server): the read state takes
    /// what it needs of it (`store::read::Held`), its row follows the newest message, and those new since the last look
    /// mark the conversation stale where they change it (`store::refresh::arrival_marks_stale`: a system message that
    /// changes it, or someone else's message while it is archived), so it is fetched at once. True when the row
    /// changed.
    pub fn timeline_held(&self, token: &str, items: &[crate::rows::Item], newest: Option<i64>, cached: bool) -> bool {
        let held: Vec<&Message> = crate::rows::held_messages(items).collect();
        let (marked, read_changed, row_changed, people) = {
            let mut state = self.state();
            let state = &mut *state;
            match state.session.as_ref() {
                Some(session) => {
                    let key = AccountKey::of(&session.account).conversation(token);
                    let own = self.own_in(state);
                    let listed = state.list.get(token).cloned();
                    // Looked at before the row follows them, so the list's own last message is the one it fetched.
                    let marked = !cached && state.refresh.arrived(&key, listed.as_ref(), held.iter().copied(), &own, true, Instant::now());
                    let facts = Held::of(items, &own, newest);
                    let (read_changed, row_changed) = state.list.read_state(token, |reads| reads.held(token, facts));
                    // The pin and unpin notices, for the pin the views draw (`open_view`); the cache's are older than
                    // what the server's list says.
                    if !cached {
                        state.pins.held(token, items);
                    }
                    // A membership notice in the timeline fetches the participants again, where a view wants them.
                    let people = !cached && state.participants.messages(token, held.iter().copied());
                    (marked, read_changed, row_changed, people)
                }
                None => (false, false, false, false),
            }
        };
        if people {
            self.fetch_participants(token);
        }
        self.threads_timeline(token, &held, cached);
        // The views take what they draw of it after this, from their own snapshot (`AccountDriver::reading`).
        if read_changed {
            self.keep_list_soon();
        }
        let changed = row_changed | held.iter().max_by_key(|message| message.id).is_some_and(|newest| self.timeline_newest(token, newest));
        if marked {
            self.plan_refresh();
        }
        changed
    }

    /// Messages read in a chat that is not a view's (the ring's wait): those that change the conversation mark it
    /// stale, as the open timeline's do (`store::refresh::arrival_marks_stale`).
    fn chat_arrived(&self, token: &str, messages: &[Message]) {
        let marked = {
            let mut state = self.state();
            let state = &mut *state;
            let Some(session) = state.session.as_ref() else { return };
            let key = AccountKey::of(&session.account).conversation(token);
            let own = self.own_in(state);
            let listed = state.list.get(token).cloned();
            let at_once = state.list.open() == Some(token);
            state.refresh.arrived(&key, listed.as_ref(), messages, &own, at_once, Instant::now())
        };
        if marked {
            self.plan_refresh();
        }
    }

    // What the person may do.

    /// The capabilities that apply in `conversation`: the account's, narrowed for a federated one
    /// (`allowed::ConversationCapabilities`). None while signed out.
    pub fn capabilities_for(&self, conversation: &Conversation) -> Option<crate::allowed::ConversationCapabilities> {
        self.state().session.as_ref().map(|session| session.capabilities(conversation))
    }

    /// What the person may do in the conversation `key` now: the store's conversation with its own capabilities, the
    /// only way the apps work it out (docs/store.md, 9).
    pub fn here(&self, key: &ConversationKey) -> Option<crate::allowed::Here> {
        let state = self.state();
        let session = state.session.as_ref().filter(|session| AccountKey::of(&session.account) == key.account)?;
        let conversation = state.list.get(&key.token)?;
        Some(crate::allowed::Here::of(conversation, &session.capabilities(conversation)))
    }

    // The list's feeds.

    /// Wakes `watcher` each time the list changes (a feed: `store::feed::ListFeed::wake`), while it lives.
    pub fn watch_list(&self, watcher: std::sync::Weak<dyn Fn() + Send + Sync>) {
        self.state().watchers.push(watcher);
    }

    /// Something a row shows changed outside the store (a draft, a message sent): the platform and the list's feeds
    /// hear, as after any change of the list.
    pub fn list_touched(&self) {
        self.tell(vec![AccountEvent::ListUpdated { removed: Vec::new(), call_over: None }]);
    }

    fn wake_watchers(&self) {
        let watchers: Vec<Arc<dyn Fn() + Send + Sync>> = {
            let mut state = self.state();
            state.watchers.retain(|watcher| watcher.strong_count() > 0);
            state.watchers.iter().filter_map(std::sync::Weak::upgrade).collect()
        };
        for watcher in watchers {
            watcher();
        }
        self.inner.app.wake_watchers();
    }

    // Notifications.

    /// The window came into use or went out of it: notifications about the conversation open in a window in use do
    /// not alert, and the heartbeat counts it.
    /// Coming back into use, the list is fetched whole when the last full list is a minute old, so a conversation
    /// deleted elsewhere leaves it as the person looks (`AccountList::coming_back`).
    pub fn set_in_use(&self, in_use: bool) {
        let (beat, full) = {
            let mut state = self.state();
            let returned = in_use && !state.in_use;
            state.in_use = in_use;
            let full = returned && state.session.is_some() && state.list.coming_back(crate::now_seconds());
            (state.heartbeat.in_use(in_use, Instant::now()) && state.session.is_some(), full)
        };
        if beat {
            self.beat();
        }
        if full {
            self.refresh();
        }
    }

    /// Fetches the notifications: new ones are posted, and those gone from the server (read or dismissed on another
    /// device) are withdrawn. One fetch at a time; asked for meanwhile, another follows.
    pub fn fetch_notifications(&self) {
        let (etag, client) = {
            let mut state = self.state();
            let Some(client) = state.session.as_ref().map(|session| session.client.clone()) else { return };
            if state.fetching_notifications {
                state.notifications_again = true;
                return;
            }
            state.fetching_notifications = true;
            (state.inbox.etag().map(str::to_string), client)
        };
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move {
            let result = client.notifications(etag.as_deref()).await;
            let alerting = driver.inner.platform.alerting();
            let mut events = Vec::new();
            let mut checks = Vec::new();
            let mut unlisted = Vec::new();
            let mut unlisted_alerts = None;
            let again = {
                let mut state = driver.state();
                state.fetching_notifications = false;
                let again = std::mem::take(&mut state.notifications_again);
                if !driver.current(signin) {
                    return;
                }
                match result {
                    Ok(page) => {
                        // Not about a conversation the person is looking at: open in a window in use, or shown beside
                        // a call.
                        let open = state.list.open().filter(|_| state.in_use).map(str::to_string);
                        let looking_at: Vec<String> = open.into_iter().chain(state.beside.clone()).collect();
                        let looking_at: Vec<&str> = looking_at.iter().map(String::as_str).collect();
                        let mut changes = state.inbox.apply_looking(page, &looking_at);
                        let list = state.list.list();
                        // An alert about a conversation the list lacks (added to it as the message came) waits for
                        // that conversation, fetched alone, so it is titled with its name (`post_unlisted`).
                        let (alert, waiting): (Vec<i64>, Vec<i64>) = changes.alert.iter().partition(|id| {
                            state.inbox.get(**id).and_then(|notification| notification.talk_target()).is_none_or(|target| list.get(&target.token).is_some())
                        });
                        changes.alert = alert;
                        let waiting_for: Vec<String> = waiting.iter().filter_map(|id| state.inbox.get(*id)?.talk_target().map(|target| target.token)).collect();
                        if !waiting.is_empty() {
                            unlisted_alerts = Some((waiting, waiting_for.clone()));
                        }
                        // The conversations the diff names are fetched alone (docs/store.md, 4.2); one a call or an
                        // alert waits for is fetched for it (`ring_unlisted`, `post_unlisted`).
                        let mut fetched_for: Vec<String> = changes.rings.iter().filter(|notice| list.get(&notice.token).is_none()).map(|notice| notice.token.clone()).collect();
                        fetched_for.extend(waiting_for);
                        if let Some(account) = state.session.as_ref().map(|session| AccountKey::of(&session.account)) {
                            for token in changes.stale.iter().filter(|token| !fetched_for.contains(token)) {
                                mark_stale(&mut state, account.conversation(token));
                            }
                        }
                        let posted = posting(&state.inbox, &changes.alert, &list, &alerting, state.own_status);
                        if !changes.withdraw.is_empty() {
                            events.push(AccountEvent::Withdraw(changes.withdraw));
                        }
                        if !posted.posted.is_empty() {
                            events.push(AccountEvent::Post(posted));
                        }
                        // The call notifications (docs/store.md, 8.2): one gone stops its ring, answered elsewhere;
                        // a new one rings, once checked, where rings come from them.
                        state.notifications_failing = false;
                        let source = ring_source(&state);
                        state.rings.set_source(source);
                        let gone: Vec<RingChange> = changes.calls_gone.iter().filter_map(|token| state.rings.call_gone(token)).collect();
                        if !gone.is_empty() {
                            events.extend(calls_changed(&mut state, gone));
                        }
                        if source == Source::Notifications {
                            let (own_user, calling) = (driver.own_in(&state), driver.calling(&state));
                            for notice in changes.rings {
                                let Some(conversation) = list.get(&notice.token) else {
                                    unlisted.push(notice);
                                    continue;
                                };
                                let call = if conversation.has_call { conversation.call_start_time } else { notice.at.unwrap_or_else(crate::now_seconds) };
                                if let Some(RingChange::Check { conversation }) = state.rings.notified(conversation, call, &own_user, calling.as_deref(), crate::now_seconds()) {
                                    checks.push(conversation);
                                }
                            }
                        }
                    }
                    Err(error) if error.status() == Some(401) => {
                        drop(state);
                        driver.signed_out_by_server();
                        return;
                    }
                    Err(_) => state.notifications_failing = true,
                }
                again
            };
            driver.tell(events);
            driver.plan_refresh();
            for conversation in checks {
                driver.check_ring(conversation);
            }
            for notice in unlisted {
                driver.ring_unlisted(notice);
            }
            if let Some((alerts, tokens)) = unlisted_alerts {
                driver.post_unlisted(alerts, tokens);
            }
            if again {
                driver.fetch_notifications();
            }
        });
    }

    /// Alerts about conversations the list does not have yet (added to them as the message came): each conversation
    /// fetched alone, [`UNLISTED_WAIT`] at most, into the list, and then the alerts posted, titled with its name. One
    /// not fetched in time posts with the server's words.
    fn post_unlisted(&self, alerts: Vec<i64>, mut tokens: Vec<String>) {
        let Some(client) = self.state().session.as_ref().map(|session| session.client.clone()) else { return };
        tokens.sort();
        tokens.dedup();
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move {
            for token in tokens {
                let sent = driver.state().list.tick();
                let fetched = tokio::time::timeout(UNLISTED_WAIT, client.conversation(&token)).await;
                if !driver.current(signin) {
                    return;
                }
                if let Ok(result) = fetched {
                    if let Some(key) = driver.key(&token) {
                        driver.fetched_unplanned(&key, sent, result);
                    }
                }
            }
            let alerting = driver.inner.platform.alerting();
            let posted = {
                let state = driver.state();
                let list = state.list.list();
                posting(&state.inbox, &alerts, &list, &alerting, state.own_status)
            };
            if !posted.posted.is_empty() {
                driver.tell(vec![AccountEvent::Post(posted)]);
            }
        });
    }

    /// A call notification for a conversation the list does not have yet (added to it as the call started): fetched
    /// alone, [`CALLER_WAIT`] at most, into the list, and then rung as any other.
    fn ring_unlisted(&self, notice: crate::store::notifications::CallNotice) {
        let Some(client) = self.state().session.as_ref().map(|session| session.client.clone()) else { return };
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move {
            let Ok(Ok(conversation)) = tokio::time::timeout(CALLER_WAIT, client.conversation(&notice.token)).await else { return };
            if !driver.current(signin) {
                return;
            }
            driver.answer(conversation.clone());
            let check = {
                let mut state = driver.state();
                let (own_user, calling) = (driver.own_in(&state), driver.calling(&state));
                let call = if conversation.has_call { conversation.call_start_time } else { notice.at.unwrap_or_else(crate::now_seconds) };
                state.rings.notified(&conversation, call, &own_user, calling.as_deref(), crate::now_seconds())
            };
            if let Some(RingChange::Check { conversation }) = check {
                driver.check_ring(conversation);
            }
        });
    }

    /// Follows Client Push and the timers (`updates`) while this sign-in lasts.
    fn follow_updates(&self, session: &Session) {
        let mut updates = crate::updates::Updates::new(session.client.clone(), &session.capabilities);
        let network = updates.network();
        let signin = self.signin();
        {
            let mut state = self.state();
            network.set_online(!state.connection.network_down());
            state.network = Some(network);
        }
        let mut untrusted = updates.untrusted_certificate();
        let driver = self.clone();
        let ended = self.ended(signin);
        self.spawn(async move {
            tokio::pin!(ended);
            loop {
                tokio::select! {
                    _ = &mut ended => break,
                    changed = untrusted.changed() => {
                        if changed.is_err() {
                            break;
                        }
                        let certificate = untrusted.borrow_and_update().clone();
                        if let Some(certificate) = certificate {
                            driver.tell(vec![AccountEvent::PushCertificateUntrusted(Box::new(certificate))]);
                        }
                    }
                    fetch = updates.next() => {
                        if !driver.current(signin) {
                            break;
                        }
                        if fetch.notifications {
                            driver.fetch_notifications();
                        }
                        if fetch.conversations {
                            driver.refresh();
                        }
                    }
                }
            }
        });
    }

    // Calls that ring.

    /// While the call in `token` rings: rung out after a while, or stopped as the server says, asked every
    /// [`RING_CHECK_SECONDS`] and at once when the chat says something of the call ([`AccountDriver::follow_ring_chat`]).
    fn watch_ring(&self, token: String) {
        self.follow_ring_chat(token.clone());
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(RING_CHECK_SECONDS)).await;
                let client = {
                    let mut state = driver.state();
                    if !driver.current(signin) || !state.rings.is_ringing(&token) {
                        return;
                    }
                    if let Some(change) = state.rings.rang_out(&token, Instant::now()) {
                        drop(state);
                        driver.tell_ring(change);
                        return;
                    }
                    ring_client(&state)
                };
                let Some(client) = client else { continue };
                if driver.ask_ring(&client, &token).await {
                    return;
                }
            }
        });
    }

    /// While the call in `token` rings, waits on its chat: Talk writes a call's end and a join from another device
    /// there at once, where Client Push says nothing (`ringing`, "How the end is heard"). A message about the call
    /// has the server asked at once; a failed wait leaves it to the timed check.
    fn follow_ring_chat(&self, token: String) {
        let (driver, signin) = (self.clone(), self.signin());
        self.spawn(async move {
            let Some(mut after) = driver.state().list.list().get(&token).and_then(|conversation| conversation.last_message.as_ref().map(|message| message.id)).filter(|id| *id > 0) else {
                return;
            };
            loop {
                let client = {
                    let state = driver.state();
                    if !driver.current(signin) || !state.rings.is_ringing(&token) {
                        return;
                    }
                    ring_client(&state)
                };
                let Some(client) = client else { return };
                let page = match client.wait_for_messages(&token, after, None, RING_WAIT, 20).await {
                    Ok(page) => page,
                    Err(_) => {
                        tokio::time::sleep(Duration::from_secs(RING_CHECK_SECONDS)).await;
                        continue;
                    }
                };
                after = page.messages.iter().map(|message| message.id).max().unwrap_or(after).max(after);
                driver.chat_arrived(&token, &page.messages);
                if page.messages.iter().any(crate::ringing::about_the_call) && driver.ask_ring(&client, &token).await {
                    return;
                }
            }
        });
    }

    /// Asks the server whether the call in `token` still rings, and stops it where it says not: whether it stopped.
    /// The conversation is fetched alone, so its row no longer shows a call that ended. A stop the account did
    /// not cause in this call (a session an earlier run left in a call, [`crate::ringing::stopped_by_the_account`])
    /// leaves it ringing; the chat is read for it, [`CALLER_WAIT`] at most, and a failed read believes the stop.
    async fn ask_ring(&self, client: &Client, token: &str) -> bool {
        let Ok(answer) = client.ringing(token).await else { return false };
        if answer == talk_api::ringing::Ringing::Stop && !self.stop_is_the_accounts(client, token).await {
            return false;
        }
        let change = self.state().rings.server_said(token, answer);
        let Some(change) = change else { return false };
        self.tell_ring(change);
        self.stale(token);
        true
    }

    /// Whether the server's stop for the call ringing in `token` is the account's: it started, joined or left this
    /// call ([`crate::ringing::stopped_by_the_account`]). Believed where the chat cannot be read.
    async fn stop_is_the_accounts(&self, client: &Client, token: &str) -> bool {
        let (own, call_start_time) = {
            let state = self.state();
            if state.session.is_none() {
                return true;
            }
            let list = state.list.list();
            let Some(conversation) = list.get(token) else { return true };
            (self.own_in(&state), conversation.call_start_time)
        };
        match tokio::time::timeout(CALLER_WAIT, client.history(token, None, CALLER_MESSAGES)).await {
            Ok(Ok(page)) => crate::ringing::stopped_by_the_account(&page.messages, &own, call_start_time),
            _ => true,
        }
    }

    fn tell_ring(&self, change: RingChange) {
        let wake = calls_changed(&mut self.state(), [change]);
        self.tell(wake.into_iter().collect());
    }

    /// Decline (a person's call) or Dismiss (a group's), in its notification, dialog or panel: the call stops ringing
    /// here, and only here (Talk has no state for it). Whether it rang. What shows it goes at the platform's next take.
    pub fn decline_call(&self, token: &str) -> bool {
        let (rang, wake) = {
            let mut state = self.state();
            let rang = state.rings.stop(token);
            (rang, calls_changed(&mut state, []))
        };
        self.tell(wake.into_iter().collect());
        rang
    }

    /// Starts, joins or answers the call in `token` (`before_joining`: the sheet before joining comes first): this
    /// client's call ([`crate::calls::CallControls::start`]), its ring answered and a missed call one could join done with, so
    /// what shows them goes at the platform's next take ([`CallEffect::MissedJoined`]).
    pub fn start_call(&self, token: &str, before_joining: bool) -> crate::calls::Start {
        self.answering(token, |manager, key| HoldStart { start: manager.controls().start(key, before_joining), held: None }).start
    }

    /// Hold & Answer, from a call ringing as call waiting (docs/store.md, 8.4): the call this client is in, where it is
    /// up and none is held, goes on hold (still connected; its window mutes it), and the call in `token` starts beside
    /// it, its ring answered as [`AccountDriver::start_call`]'s is. Otherwise as `start_call`, End & Answer.
    pub fn answer_holding(&self, token: &str, before_joining: bool) -> HoldStart {
        let answered = self.answering(token, |manager, key| manager.answer_holding(key, before_joining));
        if answered.held.is_some() {
            self.hold_changed();
        }
        answered
    }

    /// The call on hold changed (held, resumed, over): the rows that mark it are drawn again, as for a change of the
    /// list (`AppStore::watch_list`). After the call manager's lock is let go, as the watchers may read it.
    fn hold_changed(&self) {
        self.inner.app.wake_watchers();
    }

    fn answering(&self, token: &str, start: impl FnOnce(&mut CallManager, &ConversationKey) -> HoldStart) -> HoldStart {
        let (started, wake) = {
            let mut state = self.state();
            let missed = state.rings.missed_goes_on(token);
            state.rings.forget_missed(token);
            state.rings.stop(token);
            let key = state_key(&state).unwrap_or_else(|| AccountKey::from_kept("")).conversation(token);
            let started = start(&mut self.app_calls(), &key);
            let effects = missed.then(|| CallEffect::MissedJoined { token: token.to_string() });
            (started, state.calls_feed.changed(effects).then_some(AccountEvent::Calls))
        };
        self.tell(wake.into_iter().collect());
        started
    }

    /// Resume (the call window's, beside "On hold: …"): the call on hold is this client's call again, and the current
    /// one, where one is up, goes on hold in its place ([`CallManager::resume`]); none when nothing is held or the
    /// current call is on its way in. The other accounts show the resumed call (In a Call on Every Account).
    pub fn resume_held(&self) -> Option<Swap> {
        let swap = self.app_calls().resume()?;
        let app = self.app();
        self.spawn(app.call_began(swap.resumed.0.clone()));
        self.hold_changed();
        Some(swap)
    }

    /// The call on hold, on any account: its conversation and generation.
    pub fn held_call(&self) -> Option<(ConversationKey, Generation)> {
        self.app_calls().held()
    }

    /// The call on hold of `generation` is over (hung up from its window, or ended by the others): nothing is held.
    /// Whether it was the held call. Its leave goes as any call's ([`AccountDriver::leaving`]).
    pub fn held_over(&self, generation: Generation) -> bool {
        let over = self.app_calls().held_over(generation);
        if over {
            self.hold_changed();
        }
        over
    }

    /// How a call ringing in `token` shows now: as a ring, or as call waiting with what it offers.
    pub fn ring_look(&self, token: &str) -> RingLook {
        let key = self.account_key().unwrap_or_else(|| AccountKey::from_kept("")).conversation(token);
        self.app_calls().ring_look(&key)
    }

    /// What changed of the calls' state since the last take ([`AccountEvent::Calls`]): rings stopped, missed calls to
    /// post, replace or take away, and rings started, each with whether it rings aloud (the person's choice and the
    /// account's status, read now) and whether it waits behind this client's call.
    pub fn take_calls(&self) -> CallsChanges {
        let alerting = self.inner.platform.alerting();
        let quiet = self.quiet_tokens();
        let mut state = self.state();
        let status = state.own_status;
        let account = state_key(&state).unwrap_or_else(|| AccountKey::from_kept(""));
        let manager = self.app_calls();
        let State { calls_feed, rings, .. } = &mut *state;
        calls_feed.take(rings, &quiet, |conversation| (alerting.rings(status, conversation.is_important), manager.ring_look(&account.conversation(&conversation.token))))
    }

    /// The missed call of a call that rang out is done with (opened from its notification, which the desktop takes
    /// away): its end posts nothing.
    pub fn forget_missed(&self, token: &str) {
        self.state().rings.forget_missed(token);
    }

    /// Whether the call in `token` rang out here unanswered and goes on: its missed call's Join still joins it.
    pub fn missed_goes_on(&self, token: &str) -> bool {
        self.state().rings.missed_goes_on(token)
    }

    /// The conversations whose calls ring, but a federated pair's quiet copies (`store::pairs`): its shown copy
    /// rings for it.
    pub fn ringing(&self) -> Vec<String> {
        let quiet = self.quiet_tokens();
        let mut ringing = self.state().rings.ringing();
        ringing.retain(|token| !quiet.contains(token));
        ringing
    }

    // This client's call.

    /// This client's calls as this account's views ask them, by token ([`AccountCalls`] over the controls in the
    /// app's call manager, keyed by conversation across accounts): one at a time, whichever view and account started
    /// it.
    pub fn calls<Answer>(&self, with: impl FnOnce(&mut AccountCalls) -> Answer) -> Answer {
        let account = self.account_key().unwrap_or_else(|| AccountKey::from_kept(""));
        let mut manager = self.app_calls();
        with(&mut manager.account_calls(account))
    }

    /// The server took the join of the call of `generation` and the call is up: lists that leave from now on know
    /// of it, so one that says the conversation has no call ends it ([`crate::calls::CallControls::joined`]). False when the call
    /// was hung up or replaced meanwhile: the call that arrived must then be left.
    pub fn call_joined(&self, generation: Generation) -> bool {
        let now = self.state().list.clock();
        let (joined, key) = {
            let mut manager = self.app_calls();
            let joined = manager.controls().joined(generation, now);
            (joined, manager.controls().current().map(|(key, _, _)| key.clone()))
        };
        // In a call on every account: the other accounts show it too (`store::in_call`).
        if let (true, Some(key)) = (joined, key) {
            let app = self.app();
            self.spawn(app.call_began(key));
        }
        joined
    }

    /// A leave of the call of `generation` in `token` goes to the server over the call's own session (`client`),
    /// kept until the server confirms, so an unconfirmed leave is told again at the next refresh.
    pub fn leaving(&self, generation: Generation, token: &str, client: Client, over_hpb: bool) {
        let key = self.account_key().unwrap_or_else(|| AccountKey::from_kept("")).conversation(token);
        let held = {
            let mut manager = self.app_calls();
            manager.leaving(generation, &key, client, over_hpb);
            manager.held().filter(|(_, held)| *held != generation)
        };
        match held {
            // A call on hold goes on: the other accounts show it in place of the one left.
            Some((held, _)) => self.spawn(self.app().call_began(held)),
            // The other accounts shown in this call get their earlier status back.
            None => self.spawn(self.app().call_ended(key)),
        }
    }

    /// Tells the server this client left the call in `token` over the call's own session, within [`LEAVE_DEADLINE`]
    /// ([`AccountDriver::leaving`] first). Give the outcome to [`AccountDriver::leave_answered`].
    pub async fn leave_call(ticket: &IntentTicket, client: &Client, token: &str) -> Result<(), LeaveFailure> {
        leave_outcome(tokio::time::timeout(LEAVE_DEADLINE, client.leave_call(ticket, token, false)).await)
    }

    /// Talk's answer to the call's own leave (`vox_call::call::Call::leave_answered`), within [`LEAVE_DEADLINE`]: the
    /// one leave sent, as a second beside it would have Talk post "left the call" twice. A call that had ended
    /// already answers nothing; its leave of the conversation took the session out, and the server is told directly,
    /// which it answers as confirmed. Give the outcome to [`AccountDriver::leave_answered`].
    pub async fn leave_through_call(ticket: &IntentTicket, client: &Client, token: &str, answer: tokio::sync::oneshot::Receiver<talk_api::Result<()>>) -> Result<(), LeaveFailure> {
        match tokio::time::timeout(LEAVE_DEADLINE, answer).await {
            Ok(Ok(answer)) => leave_outcome(Ok(answer)),
            Ok(Err(_)) => Self::leave_call(ticket, client, token).await,
            Err(elapsed) => leave_outcome(Err(elapsed)),
        }
    }

    /// A leave was answered: confirmed, or tried again at each refresh while the call is on. What to tell the person,
    /// at most once per leave. The list follows at once, for the call as the server has it now.
    pub fn leave_answered(&self, generation: Generation, outcome: Result<(), LeaveFailure>) -> Option<&'static str> {
        let notice = {
            let mut manager = self.app_calls();
            match outcome {
                Ok(()) => {
                    manager.left(generation);
                    None
                }
                Err(failure) => manager.controls().leave_failed(generation, failure),
            }
        };
        self.refresh();
        notice
    }

    // The account's status.

    /// The heartbeat, while this sign-in lasts.
    fn keep_status_alive(&self) {
        let (driver, signin) = (self.clone(), self.signin());
        let ended = self.ended(signin);
        self.spawn(async move {
            tokio::pin!(ended);
            let mut every = tokio::time::interval(crate::presence::EVERY);
            every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    _ = &mut ended => break,
                    _ = every.tick() => driver.beat(),
                }
            }
        });
    }

    fn beat(&self) {
        let (active, client) = {
            let mut state = self.state();
            let Some(session) = state.session.as_ref() else { return };
            // A server without statuses is not asked, every few minutes, for what it does not have.
            if session.capabilities.user_status.is_none() {
                return;
            }
            let client = session.client.clone();
            (state.heartbeat.beat(Instant::now()), client)
        };
        let driver = self.clone();
        self.spawn(async move {
            let _ = client.status_heartbeat(&IntentTicket::protocol(ProtocolWrite::StatusHeartbeat), active).await;
            driver.refresh_own_status();
        });
    }

    /// Whether the server has statuses: its user_status app is on (capability `user_status`). Assumed while not
    /// connected, so nothing is taken away before the server said so.
    pub fn statuses_offered(&self) -> bool {
        self.state().session.as_ref().is_none_or(|session| session.capabilities.user_status.is_some())
    }

    /// Fetches the account's status, set elsewhere too: [`AccountEvent::OwnStatus`]. A server without statuses is
    /// not asked; the event says it has none.
    pub fn refresh_own_status(&self) {
        let (asked, client, offered) = {
            let mut state = self.state();
            let Some(session) = state.session.as_ref() else { return };
            let (client, offered) = (session.client.clone(), session.capabilities.user_status.is_some());
            state.status_asked += 1;
            (state.status_asked, client, offered)
        };
        let driver = self.clone();
        self.spawn(async move {
            let answer = if offered { client.own_status().await } else { Err(talk_api::Error::NotOffered { what: "one's status" }) };
            let (status, offered) = match answer {
                Ok(status) => (status, true),
                // The app was turned off since the capabilities were read.
                Err(talk_api::Error::NotOffered { .. }) => (None, false),
                Err(error) => {
                    eprintln!("vox-nubis: the status was not read: {}", crate::failure::redact(&error.to_string()));
                    return;
                }
            };
            let message = status.as_ref().and_then(|status| status.message.clone());
            let icon = status.as_ref().and_then(|status| status.icon.clone()).filter(|icon| !icon.is_empty());
            let status = status.map(|status| status.status);
            {
                let mut state = driver.state();
                if state.status_asked != asked {
                    return;
                }
                state.own_status = status;
            }
            driver.tell(vec![AccountEvent::OwnStatus { status, message, icon, offered }]);
        });
    }

    /// Fetches the capabilities again and waits for them (a setting of the account's changed, which they carry):
    /// Talk's part as the session has it then, or none where not connected or not answered.
    pub async fn capabilities_now(&self) -> Option<TalkCapabilities> {
        let (asked, client) = {
            let mut state = self.state();
            let client = state.session.as_ref()?.client.clone();
            state.capabilities_asked += 1;
            (state.capabilities_asked, client)
        };
        let capabilities = client.capabilities().await.ok()?;
        let mut state = self.state();
        // Without Talk (turned off meanwhile) the session keeps what it has: it never lacks Talk's capabilities.
        if state.capabilities_asked == asked && capabilities.talk.is_some() {
            if let Some(session) = state.session.as_mut() {
                session.capabilities = capabilities;
            }
        }
        state.session.as_ref().and_then(|session| session.capabilities.talk.clone())
    }

    /// Vox Nubis's default for Talk's Unarchive on New Messages, All Messages (SPEC.md, "Archived conversations"),
    /// settled once per account as its first list comes in, where the platform says it is still due
    /// ([`crate::settings::UnarchiveDefault`]): with nothing archived it is given, the capabilities, which carry the
    /// setting, fetched again after, so Preferences show it, and the person told
    /// ([`AccountEvent::UnarchiveDefaultGiven`]); failing, it is tried at the next connection. With archived
    /// conversations nothing changes, and the person is asked ([`AccountEvent::UnarchiveDefaultAsk`]), once.
    fn settle_unarchive_default(&self, session: &Session, archived: bool) {
        use crate::settings::UnarchiveDefault;
        let key = session.account.key();
        let unarchive = session.capabilities.talk.as_ref().and_then(TalkCapabilities::unarchive);
        match UnarchiveDefault::decide(self.inner.platform.unarchive_default_due(&key, unarchive), archived) {
            UnarchiveDefault::Leave => return,
            UnarchiveDefault::Ask => {
                self.inner.platform.unarchive_default_given(&key);
                self.tell(vec![AccountEvent::UnarchiveDefaultAsk]);
                return;
            }
            UnarchiveDefault::Give => {}
        }
        let (driver, client) = (self.clone(), session.client.clone());
        self.spawn(async move {
            let always = talk_api::settings::TalkSetting::Unarchive(talk_api::settings::Unarchive::Always);
            if client.set_talk_setting(&IntentTicket::protocol(ProtocolWrite::UnarchiveDefault), always).await.is_ok() {
                driver.inner.platform.unarchive_default_given(&key);
                driver.capabilities_now().await;
                driver.tell(vec![AccountEvent::UnarchiveDefaultGiven]);
            }
        });
    }

    /// Fetches the capabilities again (a setting changed); the session has them once in.
    pub fn refresh_capabilities(&self) {
        let (asked, client) = {
            let mut state = self.state();
            let Some(client) = state.session.as_ref().map(|session| session.client.clone()) else { return };
            state.capabilities_asked += 1;
            (state.capabilities_asked, client)
        };
        let driver = self.clone();
        self.spawn(async move {
            let Ok(capabilities) = client.capabilities().await else { return };
            let mut state = driver.state();
            if state.capabilities_asked == asked {
                if let Some(session) = state.session.as_mut() {
                    session.capabilities = capabilities;
                }
            }
        });
    }
}

mod messages;
pub use messages::TRY_AGAIN_EVERY;

#[cfg(test)]
mod replay;
mod threads;

#[cfg(test)]
impl AccountDriver {
    /// Signs the driver in with `session` (its client watched, as connecting does) and these conversations, for
    /// tests elsewhere in the core that need the intents' queue (`mcp::act`).
    pub(crate) fn signed_in_for_test(&self, mut session: Session, conversations: Vec<Conversation>) {
        session.client = self.watching(session.client.clone());
        let account = session.account.clone();
        {
            let mut state = self.state();
            state.session = Some(session);
            state.listed = true;
            for conversation in conversations {
                state.list.answer(conversation);
            }
        }
        self.join_app(&account);
    }
}

#[cfg(test)]
mod accounts;

#[cfg(test)]
mod tests {
    use super::*;

    use crate::account::MemoryCredentials;

    #[test]
    fn a_leave_the_server_no_longer_knows_is_confirmed() {
        let status = |status: u16| Ok(Err(talk_api::Error::Status { what: "a test", status, message: None }));
        assert_eq!(leave_outcome(Ok(Ok(()))), Ok(()));
        assert_eq!(leave_outcome(status(404)), Ok(()));
        assert_eq!(leave_outcome(status(500)), Err(LeaveFailure::Refused));
    }

    /// A server that answers every request 404 and counts them.
    async fn counting_server() -> (String, Arc<std::sync::atomic::AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = count.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 4096];
                let _ = socket.read(&mut request).await;
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
            }
        });
        (address, count)
    }

    #[tokio::test]
    async fn the_calls_own_leave_is_the_one_sent_and_an_ended_call_is_told_directly() {
        let (server, asked) = counting_server().await;
        let client = Client::new(&server, "test").unwrap().signed_in(talk_api::Credentials { login_name: "alice".into(), app_password: "none".into() });
        let answered = |answer: talk_api::Result<()>| {
            let (sender, receiver) = tokio::sync::oneshot::channel();
            sender.send(answer).unwrap();
            receiver
        };
        assert_eq!(AccountDriver::leave_through_call(&IntentTicket::person(), &client, "room", answered(Ok(()))).await, Ok(()));
        let refused = talk_api::Error::Status { what: "a test", status: 500, message: None };
        assert_eq!(AccountDriver::leave_through_call(&IntentTicket::person(), &client, "room", answered(Err(refused))).await, Err(LeaveFailure::Refused));
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 0, "the call's answer stands for the leave");
        let (sender, ended) = tokio::sync::oneshot::channel::<talk_api::Result<()>>();
        drop(sender);
        assert_eq!(AccountDriver::leave_through_call(&IntentTicket::person(), &client, "room", ended).await, Ok(()), "404: the session is gone");
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    /// A server that notes each request's method and path, answers a message for any message posted, the
    /// conversation unarchived for an unarchive, `scheduled` for the scheduled messages, and 404 for the rest.
    async fn noting_server(scheduled: serde_json::Value) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let noted = Arc::new(Mutex::new(Vec::new()));
        let noting = noted.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 8192];
                let read = socket.read(&mut request).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&request[..read]);
                let line = head.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                noting.lock().unwrap().push(line.clone());
                let message = serde_json::json!({ "id": 9, "token": "t", "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "timestamp": 9, "message": "Hi", "systemMessage": "", "messageType": "comment" });
                let unarchived = serde_json::json!({ "id": 1, "token": "t", "type": 2, "displayName": "t", "participantType": 3, "lastActivity": 9, "isArchived": false, "isSensitive": true });
                let (status, data) = match line.as_str() {
                    "POST /ocs/v2.php/apps/spreed/api/v1/chat/t" => (201, message),
                    "DELETE /ocs/v2.php/apps/spreed/api/v4/room/t/archive" => (200, unarchived),
                    "GET /ocs/v2.php/apps/spreed/api/v1/chat/t/schedule" => (200, scheduled.clone()),
                    _ => (404, serde_json::json!({})),
                };
                let body = serde_json::json!({ "ocs": { "meta": { "status": "ok", "statuscode": status }, "data": data } }).to_string();
                let answer = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        (address, noted)
    }

    /// A driver signed in as ann at `server` (its client watched, as connecting makes it), with an archived sensitive
    /// conversation `t` in its list: Talk gives such a conversation no last message.
    fn driver_with_archived_sensitive(server: &str) -> (AccountDriver, Client) {
        let driver = AccountDriver::new(Handle::current(), Arc::new(Recorder(Mutex::new(Vec::new()))), Arc::new(MemoryCredentials::default()), "test");
        let client = driver.watching(Client::new(server, "test").unwrap().signed_in(talk_api::Credentials { login_name: "ann".into(), app_password: "none".into() }));
        let server_version = talk_api::capabilities::ServerVersion { major: 35, minor: 0, micro: 0, string: "35.0.0".into() };
        let capabilities = Capabilities { server: server_version, talk: None, reference_api: false, push: None, user_status: None, notifications: false };
        let account = Account { server: server.into(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        let archived: Conversation = serde_json::from_value(serde_json::json!({
            "id": 1, "token": "t", "type": 2, "displayName": "t", "participantType": 3, "lastActivity": 5, "isArchived": true, "isSensitive": true
        }))
        .unwrap();
        {
            let mut state = driver.state();
            state.session = Some(Session { account, client: client.clone(), capabilities, network: NetworkWatch::default() });
            state.list.answer(archived);
        }
        (driver, client)
    }

    fn own_message(id: i64) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": "ann", "actorDisplayName": "Ann", "timestamp": 100 + id,
            "message": "Mine", "systemMessage": "", "messageType": "comment"
        }))
        .unwrap()
    }

    /// Long enough for the requests a step started, the planner's quarter second (`store::refresh::GATHER`) among them.
    async fn settle() {
        tokio::time::sleep(crate::store::refresh::GATHER + Duration::from_millis(300)).await;
    }

    #[tokio::test]
    async fn writing_from_the_app_unarchives_and_what_the_timeline_shows_never_does() {
        let (server, noted) = noting_server(serde_json::json!([])).await;
        let (driver, client) = driver_with_archived_sensitive(&server);
        let archived = || driver.list().get("t").unwrap().is_archived;
        // Opened with one's own message newest, and again after a list refresh put the last message back to none; and
        // a message of one's own written in another client, arriving in the open timeline.
        driver.timeline_newest("t", &own_message(4));
        let refreshed = Conversation { last_message: None, ..driver.list().get("t").unwrap().clone() };
        driver.answer(refreshed);
        driver.timeline_newest("t", &own_message(4));
        driver.timeline_newest("t", &own_message(6));
        settle().await;
        assert!(archived(), "stays archived");
        assert!(noted.lock().unwrap().is_empty(), "nothing asked of the server");
        // A message sent from the app, through any clone of the session's client.
        client.fresh_session().send_message(&IntentTicket::person(), "t", &talk_api::chat::SendMessage { message: "Hi".into(), ..Default::default() }).await.unwrap();
        assert!(!archived(), "back in the list at once");
        settle().await;
        assert_eq!(*noted.lock().unwrap(), ["POST /ocs/v2.php/apps/spreed/api/v1/chat/t", "DELETE /ocs/v2.php/apps/spreed/api/v4/room/t/archive"]);
        assert!(!archived(), "the server's answer");
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_message_scheduled_from_the_app_unarchives_once_talk_posted_it() {
        let (server, noted) = noting_server(serde_json::json!([])).await;
        let (driver, client) = driver_with_archived_sensitive(&server);
        let send_at = crate::now_seconds() - 1;
        client.wrote(talk_api::Writing::Scheduled { token: "t", id: "77", send_at });
        driver.timeline_newest("t", &own_message(4));
        settle().await;
        assert!(noted.lock().unwrap().is_empty(), "the conversation had no activity since its time");
        // Talk posts it: the conversation's activity moves past its time (the open timeline's newest message here).
        let mut posted = own_message(8);
        posted.timestamp = send_at + 5;
        driver.timeline_newest("t", &posted);
        settle().await;
        assert_eq!(*noted.lock().unwrap(), ["GET /ocs/v2.php/apps/spreed/api/v1/chat/t/schedule", "DELETE /ocs/v2.php/apps/spreed/api/v4/room/t/archive"]);
        assert!(!driver.list().get("t").unwrap().is_archived);
        driver.sign_out();
    }

    /// A platform on which the Unarchive default is due until settled, noting the events.
    struct Unsettled {
        events: Mutex<Vec<String>>,
        settled: Mutex<Vec<String>>,
    }

    impl AccountPlatform for Unsettled {
        fn event(&self, event: AccountEvent) {
            self.events.lock().unwrap().push(format!("{event:?}"));
        }
        fn alerting(&self) -> Alerting {
            Alerting::default()
        }
        fn unarchive_default_due(&self, key: &str, _unarchive: Option<talk_api::settings::Unarchive>) -> bool {
            !self.settled.lock().unwrap().iter().any(|settled| settled == key)
        }
        fn unarchive_default_given(&self, key: &str) {
            self.settled.lock().unwrap().push(key.to_string());
        }
    }

    /// A server whose conversation list has one conversation, archived or not, that takes a Talk setting, and notes
    /// what is asked of it (method and path, without the query).
    async fn listing_server(archived: bool) -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        let noted = Arc::new(Mutex::new(Vec::new()));
        let noting = noted.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 8192];
                let read = socket.read(&mut request).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&request[..read]);
                let line = head.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                let line = line.split('?').next().unwrap_or_default().to_string();
                noting.lock().unwrap().push(line.clone());
                let conversation = serde_json::json!({ "id": 1, "token": "t", "type": 2, "displayName": "t", "participantType": 3, "lastActivity": 5, "isArchived": archived });
                let (status, data) = match line.as_str() {
                    "GET /ocs/v2.php/apps/spreed/api/v4/room" => (200, serde_json::json!([conversation])),
                    "POST /ocs/v2.php/apps/spreed/api/v1/settings/user" => (200, serde_json::json!([])),
                    _ => (404, serde_json::json!({})),
                };
                let body = serde_json::json!({ "ocs": { "meta": { "status": "ok", "statuscode": status }, "data": data } }).to_string();
                let answer = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        (address, noted)
    }

    /// The Unarchive default as the first list comes in with `archived`: what was asked of the server, and the events
    /// about it, after a first list and a second.
    async fn unarchive_default_with(archived: bool) -> (Vec<String>, Vec<String>) {
        let (server, noted) = listing_server(archived).await;
        let platform = Arc::new(Unsettled { events: Mutex::new(Vec::new()), settled: Mutex::new(Vec::new()) });
        let driver = AccountDriver::new(Handle::current(), platform.clone(), Arc::new(MemoryCredentials::default()), "test");
        let client = driver.watching(Client::new(&server, "test").unwrap().signed_in(talk_api::Credentials { login_name: "ann".into(), app_password: "none".into() }));
        let server_version = talk_api::capabilities::ServerVersion { major: 35, minor: 0, micro: 0, string: "35.0.0".into() };
        let capabilities = Capabilities { server: server_version, talk: None, reference_api: false, push: None, user_status: None, notifications: false };
        let account = Account { server: server.clone(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        driver.state().session = Some(Session { account, client, capabilities, network: NetworkWatch::default() });
        driver.refresh();
        settle().await;
        driver.refresh_fully();
        settle().await;
        let asked: Vec<String> = noted.lock().unwrap().iter().filter(|line| line.contains("/settings/user")).cloned().collect();
        let events: Vec<String> = platform.events.lock().unwrap().iter().filter(|event| event.starts_with("Unarchive")).cloned().collect();
        assert_eq!(platform.settled.lock().unwrap().len(), 1, "settled once");
        driver.sign_out();
        (asked, events)
    }

    #[tokio::test]
    async fn the_unarchive_default_is_given_where_nothing_is_archived_and_asked_about_where_something_is() {
        let (asked, events) = unarchive_default_with(false).await;
        assert_eq!(asked, ["POST /ocs/v2.php/apps/spreed/api/v1/settings/user"], "set to All Messages, once");
        assert_eq!(events, ["UnarchiveDefaultGiven"]);
        let (asked, events) = unarchive_default_with(true).await;
        assert!(asked.is_empty(), "with an archive in use, nothing changed");
        assert_eq!(events, ["UnarchiveDefaultAsk"]);
    }

    /// A server that notes each request (method and path, query left out) in `log`, and answers what `answer` gives
    /// for it: a status and the OCS data.
    async fn scripted_server(log: Arc<Mutex<Vec<String>>>, answer: fn(&str) -> (u16, serde_json::Value)) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            use tokio::io::{AsyncReadExt, AsyncWriteExt};
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 8192];
                let read = socket.read(&mut request).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&request[..read]);
                let line = head.lines().next().unwrap_or_default().split(' ').take(2).collect::<Vec<_>>().join(" ");
                let line = line.split('?').next().unwrap_or_default().to_string();
                log.lock().unwrap().push(line.clone());
                let (status, data) = answer(&line);
                let body = serde_json::json!({ "ocs": { "meta": { "status": "ok", "statuscode": status }, "data": data } }).to_string();
                let answer = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        address
    }

    /// A platform that notes each event in the log the server notes its requests in.
    struct Noting(Arc<Mutex<Vec<String>>>);

    impl AccountPlatform for Noting {
        fn event(&self, event: AccountEvent) {
            let name = format!("{event:?}");
            self.0.lock().unwrap().push(format!("event {}", name.split([' ', '(', '{']).next().unwrap_or_default()));
        }
        fn alerting(&self) -> Alerting {
            Alerting::default()
        }
    }

    fn ring_message(id: i64, system: &str, actor: &str) -> serde_json::Value {
        serde_json::json!({ "id": id, "token": "x", "actorType": "users", "actorId": actor, "actorDisplayName": actor, "timestamp": 100 + id,
            "message": "", "messageParameters": [], "systemMessage": system, "messageType": "system" })
    }

    fn call_conversation(token: &str, call: bool, last: Option<serde_json::Value>) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3, "lastActivity": 1, "hasCall": call,
            "callStartTime": 100, "notificationLevel": 1, "notificationCalls": 1, "lastMessage": last
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn the_ring_is_checked_before_it_is_told() {
        // "mine": the list says someone joined, the chat shows ann started it. "ben": the list shows Ben started it,
        // the server says ring.
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                "GET /ocs/v2.php/apps/spreed/api/v4/call/mine/notification-state" => (200, serde_json::json!(null)),
                "GET /ocs/v2.php/apps/spreed/api/v4/call/ben/notification-state" => (200, serde_json::json!(null)),
                "GET /ocs/v2.php/apps/spreed/api/v1/chat/mine" => (200, serde_json::json!([ring_message(2, "call_joined", "ben"), ring_message(1, "call_started", "ann")])),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let driver = AccountDriver::new(Handle::current(), Arc::new(Noting(log.clone())), Arc::new(MemoryCredentials::default()), "test");
        let client = Client::new(&server, "test").unwrap().signed_in(talk_api::Credentials { login_name: "ann".into(), app_password: "none".into() });
        let server_version = talk_api::capabilities::ServerVersion { major: 35, minor: 0, micro: 0, string: "35.0.0".into() };
        let talk = TalkCapabilities {
            version: "21.0.0".into(),
            features: ["call-notification-state-api".to_string()].into(),
            chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::json!({}),
        };
        let capabilities = Capabilities { server: server_version, talk: Some(talk), reference_api: false, push: None, user_status: None, notifications: false };
        let account = Account { server: server.clone(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        driver.state().session = Some(Session { account, client, capabilities, network: NetworkWatch::default() });
        let answered = |conversations: Vec<Conversation>| {
            let request = driver.state().list.request(crate::now_seconds()).unwrap();
            driver.state().list.back();
            driver.list_answered(request, Ok(talk_api::conversations::ConversationList { conversations, talk_hash: None, modified_before: None }));
        };
        answered(vec![call_conversation("mine", false, None), call_conversation("ben", false, None)]);
        log.lock().unwrap().clear();
        answered(vec![call_conversation("mine", true, Some(ring_message(2, "call_joined", "ben"))), call_conversation("ben", true, Some(ring_message(1, "call_started", "ben")))]);
        let deadline = Instant::now() + Duration::from_secs(5);
        while !log.lock().unwrap().iter().any(|line| line == "event Calls") && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        settle().await;
        let log = log.lock().unwrap().clone();
        let at = |what: &str| log.iter().position(|line| line == what).unwrap_or_else(|| panic!("no {what} in {log:?}"));
        assert!(at("GET /ocs/v2.php/apps/spreed/api/v4/call/ben/notification-state") < at("event Calls"), "asked at once, before it rings: {log:?}");
        assert_eq!(log.iter().filter(|line| *line == "event Calls").count(), 1, "one wake until the app takes: {log:?}");
        assert!(log.contains(&"GET /ocs/v2.php/apps/spreed/api/v1/chat/mine".to_string()), "the chat read for who started it");
        assert!(!log[..at("event Calls")].contains(&"GET /ocs/v2.php/apps/spreed/api/v1/chat/ben".to_string()), "the list said who started it (the wait on its chat follows the ring)");
        assert_eq!(driver.ringing(), ["ben"], "ann's own call does not ring");
        let taken = driver.take_calls();
        assert_eq!(taken.started.iter().map(|ring| ring.token.as_str()).collect::<Vec<_>>(), ["ben"]);
        driver.sign_out();
    }

    #[tokio::test]
    async fn the_call_notification_rings_and_its_going_stops_the_ring_at_once() {
        // Ben calls: the list knows the call, its call notification rings it; Ann joins on her phone, and Talk
        // processes the notification.
        static GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        fn answer(line: &str) -> (u16, serde_json::Value) {
            let call = serde_json::json!({ "notification_id": 5, "app": "spreed", "user": "ann", "datetime": "2026-12-25T15:04:19+00:00",
                "object_type": "call", "object_id": "ben", "shouldNotify": true });
            match line {
                "GET /ocs/v2.php/apps/notifications/api/v2/notifications" if GONE.load(std::sync::atomic::Ordering::Relaxed) => (200, serde_json::json!([])),
                "GET /ocs/v2.php/apps/notifications/api/v2/notifications" => (200, serde_json::json!([call])),
                "GET /ocs/v2.php/apps/spreed/api/v4/call/ben/notification-state" => (200, serde_json::json!(null)),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let driver = signed_in(&server, Arc::new(Noting(log.clone())));
        {
            let mut state = driver.state();
            let session = state.session.as_mut().unwrap();
            session.capabilities.notifications = true;
            session.capabilities.talk = Some(TalkCapabilities {
                version: "21.0.0".into(),
                features: ["call-notification-state-api".to_string()].into(),
                chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
                attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
                config: serde_json::json!({}),
            });
            state.inbox.apply(talk_api::notifications::NotificationsPage::Changed { notifications: Vec::new(), etag: None }, None);
        }
        listed(&driver, vec![call_conversation("ben", false, None)]);
        listed(&driver, vec![call_conversation("ben", true, Some(ring_message(1, "call_started", "ben")))]);
        settle().await;
        assert!(!log.lock().unwrap().iter().any(|line| line.starts_with("GET /ocs/v2.php/apps/spreed/api/v4/call/ben")), "the list rings nothing here");
        let rang = || log.lock().unwrap().iter().any(|line| line == "event Calls");
        driver.fetch_notifications();
        let deadline = Instant::now() + Duration::from_secs(5);
        while !rang() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(rang(), "the call notification rings: {:?}", log.lock().unwrap());
        assert_eq!(driver.ringing(), ["ben"]);
        assert_eq!(driver.take_calls().started.len(), 1);
        log.lock().unwrap().clear();
        GONE.store(true, std::sync::atomic::Ordering::Relaxed);
        driver.fetch_notifications();
        settle().await;
        assert!(rang(), "gone from the server: answered elsewhere");
        assert!(driver.ringing().is_empty());
        assert_eq!(driver.take_calls().stopped, ["ben"]);
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_list_with_a_newer_read_marker_fetches_the_notifications() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                "GET /ocs/v2.php/apps/notifications/api/v2/notifications" => (200, serde_json::json!([])),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let driver = AccountDriver::new(Handle::current(), Arc::new(Noting(log.clone())), Arc::new(MemoryCredentials::default()), "test");
        let client = Client::new(&server, "test").unwrap().signed_in(talk_api::Credentials { login_name: "ann".into(), app_password: "none".into() });
        let server_version = talk_api::capabilities::ServerVersion { major: 35, minor: 0, micro: 0, string: "35.0.0".into() };
        let capabilities = Capabilities { server: server_version, talk: None, reference_api: false, push: None, user_status: None, notifications: false };
        let account = Account { server: server.clone(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        let chat = |id: i64, message: i64| -> talk_api::notifications::Notification {
            serde_json::from_value(serde_json::json!({
                "notification_id": id, "app": "spreed", "user": "ann", "datetime": "2026-12-25T15:04:19+00:00", "object_type": "chat",
                "object_id": format!("t/{message}"), "shouldNotify": true
            }))
            .unwrap()
        };
        {
            let mut state = driver.state();
            state.session = Some(Session { account, client, capabilities, network: NetworkWatch::default() });
            state.inbox.apply(talk_api::notifications::NotificationsPage::Changed { notifications: vec![chat(1, 11), chat(2, 12)], etag: None }, None);
        }
        let read_to = |marker: i64| -> Conversation {
            serde_json::from_value(serde_json::json!({
                "id": 1, "token": "t", "type": 2, "displayName": "t", "participantType": 3, "lastActivity": 1, "lastReadMessage": marker
            }))
            .unwrap()
        };
        let answered = |conversations: Vec<Conversation>| {
            let request = driver.state().list.request(crate::now_seconds()).unwrap();
            driver.state().list.back();
            driver.list_answered(request, Ok(talk_api::conversations::ConversationList { conversations, talk_hash: None, modified_before: None }));
        };
        let fetches = || log.lock().unwrap().iter().filter(|line| *line == "GET /ocs/v2.php/apps/notifications/api/v2/notifications").count();
        answered(vec![read_to(10)]);
        answered(vec![read_to(10)]);
        settle().await;
        assert_eq!(fetches(), 0, "nothing moved");
        // Read on another device up to 11: the notification about 11 is settled, and the list is fetched at once.
        answered(vec![read_to(11)]);
        settle().await;
        assert_eq!(fetches(), 1);
        assert!(log.lock().unwrap().contains(&"event Withdraw".to_string()), "gone from the server: withdrawn here");
        driver.sign_out();
    }

    /// A driver signed in as Ann against `server`, its events noted by `platform`.
    fn signed_in(server: &str, platform: Arc<dyn AccountPlatform>) -> AccountDriver {
        let driver = AccountDriver::new(Handle::current(), platform, Arc::new(MemoryCredentials::default()), "test");
        let client = Client::new(server, "test").unwrap().signed_in(talk_api::Credentials { login_name: "ann".into(), app_password: "none".into() });
        let server_version = talk_api::capabilities::ServerVersion { major: 35, minor: 0, micro: 0, string: "35.0.0".into() };
        let capabilities = Capabilities { server: server_version, talk: None, reference_api: false, push: None, user_status: None, notifications: false };
        let account = Account { server: server.to_string(), login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        driver.state().session = Some(Session { account, client, capabilities, network: NetworkWatch::default() });
        driver
    }

    fn listed(driver: &AccountDriver, conversations: Vec<Conversation>) {
        let request = driver.state().list.request(crate::now_seconds()).unwrap();
        driver.state().list.back();
        driver.list_answered(request, Ok(talk_api::conversations::ConversationList { conversations, talk_hash: None, modified_before: None }));
    }

    fn read_to(token: &str, marker: i64, unread: u32, last: i64) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3, "lastActivity": 1, "lastReadMessage": marker,
            "unreadMessages": unread,
            "lastMessage": { "id": last, "token": token, "actorType": "users", "actorId": "ben", "actorDisplayName": "Ben", "timestamp": last,
                "message": "Hi", "systemMessage": "", "messageType": "comment" }
        }))
        .unwrap()
    }

    /// Talk's notification `id` about `object_id`; `kind` "reaction" and "mention" make it one of those.
    fn notification(id: i64, object_type: &str, object_id: &str, kind: &str) -> talk_api::notifications::Notification {
        let subject = if kind == "reaction" { serde_json::json!({ "reaction": { "type": "highlight", "id": "1", "name": "+1" } }) } else { serde_json::json!({}) };
        let message = if kind == "mention" { serde_json::json!({ "mention-user1": { "type": "user", "id": "ann", "name": "Ann" } }) } else { serde_json::json!({}) };
        serde_json::from_value(serde_json::json!({
            "notification_id": id, "app": "spreed", "user": "ann", "datetime": "2026-12-25T15:04:19+00:00", "object_type": object_type,
            "object_id": object_id, "subjectRichParameters": subject, "messageRichParameters": message, "shouldNotify": true
        }))
        .unwrap()
    }

    /// The room `t` as the server gives it alone, read up to `marker` of 5.
    fn room(marker: i64) -> serde_json::Value {
        serde_json::json!({ "id": 1, "token": "t", "type": 2, "displayName": "t", "participantType": 3, "lastActivity": 1, "lastReadMessage": marker,
            "unreadMessages": (5 - marker).max(0) })
    }

    /// Ben's messages 4 and 5 in "t", as a snapshot's items.
    fn bens(token: &str, ids: std::ops::RangeInclusive<i64>) -> Vec<crate::rows::Item> {
        ids.map(|id| {
            let message: Message = serde_json::from_value(serde_json::json!({
                "id": id, "token": token, "actorType": "users", "actorId": "ben", "timestamp": id, "messageType": "comment", "systemMessage": "", "message": "x"
            }))
            .unwrap();
            crate::rows::Item::Message(Box::new(message))
        })
        .collect()
    }

    #[tokio::test]
    async fn a_read_marker_moved_elsewhere_withdraws_its_notifications_not_reactions_or_calls() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                "GET /ocs/v2.php/apps/notifications/api/v2/notifications" => (200, serde_json::json!([])),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = signed_in(&server, recorder.clone());
        driver.state().inbox.apply(
            talk_api::notifications::NotificationsPage::Changed {
                notifications: vec![
                    notification(1, "chat", "t/11", "chat"),
                    notification(2, "chat", "t/12", "mention"),
                    notification(3, "chat", "t/10", "reaction"),
                    notification(4, "call", "t", "call"),
                    notification(5, "chat", "u/11", "chat"),
                ],
                etag: None,
            },
            None,
        );
        listed(&driver, vec![read_to("t", 10, 2, 12), read_to("u", 10, 1, 11)]);
        settle().await;
        recorder.0.lock().unwrap().clear();
        // Read on another device up to 12: the message and the mention leave the desktop at once; the reaction, the
        // call and the other conversation's stay. The notifications are fetched again to confirm it.
        listed(&driver, vec![read_to("t", 12, 0, 12), read_to("u", 10, 1, 11)]);
        settle().await;
        let events = recorder.0.lock().unwrap().clone();
        assert!(events.contains(&"Withdraw([1, 2])".to_string()), "{events:?}");
        assert!(log.lock().unwrap().contains(&"GET /ocs/v2.php/apps/notifications/api/v2/notifications".to_string()));
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_room_fetch_with_a_higher_marker_withdraws_too() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                "GET /ocs/v2.php/apps/spreed/api/v4/room/t" => (200, serde_json::json!({ "id": 1, "token": "t", "type": 2, "displayName": "t", "participantType": 3,
                    "lastActivity": 1, "lastReadMessage": 11, "unreadMessages": 0 })),
                "GET /ocs/v2.php/apps/notifications/api/v2/notifications" => (200, serde_json::json!([])),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = signed_in(&server, recorder.clone());
        driver.state().inbox.apply(talk_api::notifications::NotificationsPage::Changed { notifications: vec![notification(1, "chat", "t/11", "chat")], etag: None }, None);
        listed(&driver, vec![read_to("t", 10, 1, 11)]);
        settle().await;
        driver.stale("t");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !recorder.0.lock().unwrap().iter().any(|event| event == "Withdraw([1])") && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(recorder.0.lock().unwrap().contains(&"Withdraw([1])".to_string()), "a conversation fetched alone settles it too");
        driver.sign_out();
    }

    const ROOMS: &str = "GET /ocs/v2.php/apps/spreed/api/v4/room";
    const NOTIFICATIONS: &str = "GET /ocs/v2.php/apps/notifications/api/v2/notifications";

    /// Talk's notification `id` about a message in `token`, as the server lists it.
    fn listed_notification(id: i64, token: &str) -> serde_json::Value {
        serde_json::json!({ "notification_id": id, "app": "spreed", "user": "ann", "datetime": "2026-12-26T09:00:00+00:00",
            "object_type": "chat", "object_id": format!("{token}/{}", 10 + id), "shouldNotify": true })
    }

    /// The room `token` as the server gives it alone.
    fn room_alone(token: &str) -> serde_json::Value {
        serde_json::json!({ "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3, "lastActivity": 2,
            "lastReadMessage": 10, "unreadMessages": 1 })
    }

    /// How many times `log` has `line`.
    fn asked(log: &Mutex<Vec<String>>, line: &str) -> usize {
        log.lock().unwrap().iter().filter(|asked| *asked == line).count()
    }

    #[tokio::test]
    async fn a_new_notification_fetches_its_conversation_not_the_list() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                NOTIFICATIONS => (200, serde_json::json!([listed_notification(1, "t"), listed_notification(2, "t")])),
                "GET /ocs/v2.php/apps/spreed/api/v4/room/t" => (200, room_alone("t")),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let driver = signed_in(&server, Arc::new(Recorder(Mutex::new(Vec::new()))));
        driver.state().inbox.apply(talk_api::notifications::NotificationsPage::Changed { notifications: vec![notification(1, "chat", "t/11", "chat")], etag: None }, None);
        listed(&driver, vec![read_to("t", 10, 0, 10), read_to("u", 10, 0, 10)]);
        settle().await;
        // What Client Push's notification event fetches: the notifications alone (`updates`).
        driver.fetch_notifications();
        settle().await;
        assert_eq!(asked(&log, &format!("{ROOMS}/t")), 1, "the conversation the new one is about, alone");
        assert_eq!(asked(&log, ROOMS), 0, "not the list");
        assert_eq!(driver.conversation("t").unwrap().unread_messages, 1, "its count as the server has it");
        driver.fetch_notifications();
        settle().await;
        assert_eq!(asked(&log, &format!("{ROOMS}/t")), 1, "nothing new, nothing fetched");
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_mention_in_a_conversation_not_yet_listed_is_titled_with_its_name() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                NOTIFICATIONS => (200, serde_json::json!([listed_notification(1, "new")])),
                "GET /ocs/v2.php/apps/spreed/api/v4/room/new" => (200, serde_json::json!({ "id": 2, "token": "new", "type": 2,
                    "displayName": "Design review", "participantType": 3, "lastActivity": 2, "lastReadMessage": 0, "unreadMessages": 1 })),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = signed_in(&server, recorder.clone());
        driver.state().inbox.apply(talk_api::notifications::NotificationsPage::Changed { notifications: Vec::new(), etag: None }, None);
        listed(&driver, vec![read_to("t", 10, 0, 10)]);
        driver.fetch_notifications();
        settle().await;
        assert_eq!(asked(&log, &format!("{ROOMS}/new")), 1, "fetched once, for the alert, not again by the planner");
        assert!(driver.conversation("new").is_some(), "into the list");
        let posts: Vec<String> = recorder.0.lock().unwrap().iter().filter(|event| event.starts_with("Post(")).cloned().collect();
        assert_eq!(posts.len(), 1, "{posts:?}");
        assert!(posts[0].contains("Design review"), "titled with the conversation's name: {posts:?}");
        driver.sign_out();
    }

    #[tokio::test]
    async fn five_stale_conversations_fetch_one_list() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                NOTIFICATIONS => (200, serde_json::Value::Array(["a", "b", "c", "d", "e"].iter().enumerate().map(|(id, token)| listed_notification(id as i64 + 1, token)).collect())),
                ROOMS => (200, serde_json::json!([room_alone("a"), room_alone("b"), room_alone("c"), room_alone("d"), room_alone("e")])),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let driver = signed_in(&server, Arc::new(Recorder(Mutex::new(Vec::new()))));
        driver.state().inbox.apply(talk_api::notifications::NotificationsPage::Changed { notifications: Vec::new(), etag: None }, None);
        listed(&driver, ["a", "b", "c", "d", "e"].iter().map(|token| read_to(token, 10, 0, 10)).collect());
        settle().await;
        driver.fetch_notifications();
        settle().await;
        let rooms = log.lock().unwrap().iter().filter(|line| line.starts_with(&format!("{ROOMS}/"))).count();
        assert_eq!((asked(&log, ROOMS), rooms), (1, 0), "one list, no conversation alone: {:?}", log.lock().unwrap());
        assert!(["a", "b", "c", "d", "e"].iter().all(|token| driver.conversation(token).unwrap().unread_messages == 1));
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_room_fetch_does_not_move_the_lists_cursor() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                "GET /ocs/v2.php/apps/spreed/api/v4/room/t" => (200, room_alone("t")),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let driver = signed_in(&server, Arc::new(Recorder(Mutex::new(Vec::new()))));
        let request = driver.state().list.request(crate::now_seconds()).unwrap();
        driver.state().list.back();
        let list = talk_api::conversations::ConversationList { conversations: vec![read_to("t", 10, 0, 10)], talk_hash: None, modified_before: Some(1_000) };
        driver.list_answered(request, Ok(list));
        driver.stale("t");
        settle().await;
        assert_eq!(asked(&log, &format!("{ROOMS}/t")), 1);
        assert_eq!(driver.conversation("t").unwrap().unread_messages, 1, "the conversation replaced");
        let next = driver.state().list.request(crate::now_seconds()).unwrap();
        assert_eq!(next.since, Some(1_000), "the next list asks from where the last list left it");
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_room_fetch_answered_404_removes_the_conversation() {
        fn answer(_line: &str) -> (u16, serde_json::Value) {
            (404, serde_json::json!({}))
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = signed_in(&server, recorder.clone());
        listed(&driver, vec![read_to("t", 10, 0, 10), read_to("u", 10, 0, 10)]);
        driver.stale("t");
        settle().await;
        assert!(driver.conversation("t").is_none(), "deleted, or the account removed from it");
        assert!(driver.conversation("u").is_some());
        assert!(recorder.0.lock().unwrap().iter().any(|event| event.contains("removed: [\"t\"]")), "{:?}", recorder.0.lock().unwrap());
        driver.sign_out();
    }

    #[tokio::test]
    async fn a_room_fetch_answered_401_signs_out_and_removes_nothing() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                "GET /ocs/v2.php/apps/spreed/api/v4/room/t" => (401, serde_json::json!({})),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = signed_in(&server, recorder.clone());
        listed(&driver, vec![read_to("t", 10, 0, 10)]);
        driver.stale("t");
        settle().await;
        let events = recorder.0.lock().unwrap().clone();
        assert!(events.iter().any(|event| event == "SignedOutByServer"), "{events:?}");
        assert!(!events.iter().any(|event| event.contains("removed: [\"t\"]")), "a 401 is not a conversation gone: {events:?}");
    }

    #[tokio::test]
    async fn the_marker_follows_what_was_seen_and_goes_again_once_the_connection_is_back() {
        static TRIES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                // The first try finds the server gone; the next goes through.
                "POST /ocs/v2.php/apps/spreed/api/v1/chat/t/read" if TRIES.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 => (503, serde_json::json!({})),
                "POST /ocs/v2.php/apps/spreed/api/v1/chat/t/read" => (200, room(5)),
                "GET /ocs/v2.php/apps/spreed/api/v4/room/t" if TRIES.load(std::sync::atomic::Ordering::SeqCst) < 2 => (200, room(3)),
                "GET /ocs/v2.php/apps/spreed/api/v4/room/t" => (200, room(5)),
                "GET /ocs/v2.php/apps/notifications/api/v2/notifications" => (200, serde_json::json!([])),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let driver = signed_in(&server, Arc::new(Noting(log.clone())));
        let tickets = Arc::new(Mutex::new(Vec::new()));
        let noted = tickets.clone();
        {
            let mut state = driver.state();
            let session = state.session.as_mut().unwrap();
            session.client = driver.watching(session.client.clone()).on_tickets(move |ticket| noted.lock().unwrap().push(*ticket));
        }
        listed(&driver, vec![read_to("t", 3, 2, 5)]);
        driver.set_open(Some("t"));
        driver.timeline_held("t", &bens("t", 4..=5), Some(5), false);
        assert_eq!(driver.reading("t").unread_below, 2);
        // Seen at the foot: the marker goes, as the person's (`Gesture::Seen`), and the row reads at once.
        assert!(driver.saw("t", 5, &["m4", "m5"], true));
        assert_eq!(driver.reading("t").unread_below, 0);
        driver.read_seen("t");
        settle().await;
        let reads = || log.lock().unwrap().iter().filter(|line| *line == "POST /ocs/v2.php/apps/spreed/api/v1/chat/t/read").count();
        assert_eq!(reads(), 1);
        assert_eq!(driver.conversation("t").unwrap().unread_messages, 2, "refused: the server's count shows again");
        // Seen again: not sent twice while the connection is gone, but once it answers (the next list).
        driver.read_seen("t");
        settle().await;
        assert_eq!(reads(), 2, "a failed mark is asked again");
        assert_eq!(driver.conversation("t").unwrap().unread_messages, 0);
        driver.read_seen("t");
        settle().await;
        assert_eq!(reads(), 2, "taken: nothing more to send");
        // The server's echo of it is not another device's read.
        listed(&driver, vec![read_to("t", 5, 0, 5)]);
        settle().await;
        assert_eq!(reads(), 2);
        assert!(tickets.lock().unwrap().iter().all(|ticket| ticket.why() == talk_api::Why::Seen), "{:?}", tickets.lock().unwrap());
        driver.sign_out();
    }

    #[tokio::test]
    async fn mark_unread_from_here_through_the_driver_holds_the_marker_and_undo_puts_it_back() {
        static POSTS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        fn answer(line: &str) -> (u16, serde_json::Value) {
            // The marker moves to 5 and back to 6.
            let marker = || if POSTS.load(std::sync::atomic::Ordering::SeqCst) == 1 { 5 } else { 6 };
            match line {
                "POST /ocs/v2.php/apps/spreed/api/v1/chat/t/read" => {
                    POSTS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    (200, room(marker()))
                }
                "GET /ocs/v2.php/apps/spreed/api/v4/room/t" => (200, room(marker())),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let driver = signed_in(&server, Arc::new(Noting(log.clone())));
        listed(&driver, vec![read_to("t", 6, 0, 6)]);
        driver.set_open(Some("t"));
        driver.timeline_held("t", &bens("t", 4..=6), Some(6), false);
        assert_eq!(driver.mark_unread_from("t", 5, 6).await.ok(), Some(6), "Undo goes back to 6");
        assert!(driver.reading("t").held);
        driver.saw("t", 6, &["m6"], true);
        driver.read_seen("t");
        settle().await;
        assert_eq!(log.lock().unwrap().iter().filter(|line| line.starts_with("POST")).count(), 1, "held: what is on screen does not read it");
        assert_eq!(driver.undo_mark_unread("t"), Some(6), "the line goes back");
        settle().await;
        assert!(!driver.reading("t").held);
        assert_eq!(log.lock().unwrap().iter().filter(|line| line.starts_with("POST")).count(), 2);
        assert_eq!(driver.undo_mark_unread("t"), None);
        driver.sign_out();
    }

    struct Recorder(Mutex<Vec<String>>);

    impl AccountPlatform for Recorder {
        fn event(&self, event: AccountEvent) {
            self.0.lock().unwrap().push(format!("{event:?}"));
        }
        fn alerting(&self) -> Alerting {
            Alerting::default()
        }
    }

    #[tokio::test]
    async fn without_a_session_the_inputs_wait_and_the_banner_follows_the_network() {
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = AccountDriver::new(Handle::current(), recorder.clone(), Arc::new(MemoryCredentials::default()), "test");
        driver.refresh();
        driver.fetch_notifications();
        driver.retry();
        assert!(driver.session().is_none() && driver.list().all().next().is_none());
        driver.network_changed(false);
        driver.network_changed(false);
        assert_eq!(driver.banner(), Some(Banner::Offline));
        driver.network_changed(true);
        assert_eq!(*recorder.0.lock().unwrap(), ["Banner(Some(Offline))", "Banner(None)"]);
        assert!(driver.sign_out().is_none());
    }

    #[tokio::test]
    async fn a_session_hears_when_the_network_comes_back() {
        let driver = AccountDriver::new(Handle::current(), Arc::new(Recorder(Mutex::new(Vec::new()))), Arc::new(MemoryCredentials::default()), "test");
        let mut network = NetworkWatch(Some(driver.inner.network.subscribe()));
        let soon = Duration::from_millis(50);
        assert!(network.is_up());
        assert!(tokio::time::timeout(soon, network.back()).await.is_err(), "up all along: nothing came back");
        driver.network_changed(false);
        assert!(!network.is_up());
        assert!(tokio::time::timeout(soon, network.back()).await.is_err(), "gone is not back");
        let waiting = tokio::spawn({
            let mut network = network.clone();
            async move { network.back().await }
        });
        driver.network_changed(true);
        tokio::time::timeout(Duration::from_secs(1), waiting).await.expect("back").unwrap();
        assert!(network.is_up());
        // Where nobody reports the network, it is up and never comes back.
        let mut nobody = NetworkWatch::default();
        assert!(nobody.is_up());
        assert!(tokio::time::timeout(soon, nobody.back()).await.is_err());
    }

    #[tokio::test]
    async fn connecting_to_nothing_fails_and_says_so() {
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = AccountDriver::new(Handle::current(), recorder.clone(), Arc::new(MemoryCredentials::default()), "test");
        // A port nothing listens on.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        let account = Account { server, login_name: "alice".into(), user_id: "alice".into(), display_name: "Alice".into(), trusted_certificates: Vec::new() };
        driver.connect(account, Credentials { login_name: "alice".into(), app_password: "not-a-real-one".into() });
        let deadline = Instant::now() + Duration::from_secs(10);
        while recorder.0.lock().unwrap().len() < 2 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(*recorder.0.lock().unwrap(), ["Banner(Some(Unreachable))", "ConnectFailed"]);
        assert_eq!(driver.banner(), Some(Banner::Unreachable));
        driver.sign_out();
    }

    #[tokio::test]
    async fn an_app_password_refused_while_connecting_signs_out_once_and_is_not_tried_again() {
        use std::io::{Read, Write};
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = AccountDriver::new(Handle::current(), recorder.clone(), Arc::new(MemoryCredentials::default()), "test");
        // A server that refuses every request, as Nextcloud does an app password revoked elsewhere.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}/", listener.local_addr().unwrap());
        let asked = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        std::thread::spawn({
            let asked = asked.clone();
            move || {
                for stream in listener.incoming() {
                    let Ok(mut stream) = stream else { break };
                    let mut request = [0u8; 4096];
                    let _ = stream.read(&mut request);
                    asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    let body = r#"{"ocs":{"meta":{"status":"failure","statuscode":997,"message":"Unauthorised"},"data":[]}}"#;
                    let _ = write!(stream, "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                }
            }
        });
        let account = Account { server, login_name: "alice".into(), user_id: "alice".into(), display_name: "Alice".into(), trusted_certificates: Vec::new() };
        driver.connect(account, Credentials { login_name: "alice".into(), app_password: "revoked".into() });
        let deadline = Instant::now() + Duration::from_secs(10);
        while recorder.0.lock().unwrap().is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let events = recorder.0.lock().unwrap().clone();
        assert_eq!(events.first().map(String::as_str), Some("SignedOutByServer"), "{events:?}");
        assert!(!events.iter().any(|event| event == "ConnectFailed" || event.starts_with("Banner")), "no failure to retry: {events:?}");
        assert!(tokio::time::timeout(Duration::from_secs(1), driver.ready_session()).await.expect("at once").is_none());
        tokio::time::sleep(Duration::from_millis(1500)).await;
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1, "not tried again into the brute-force throttle");
        assert_eq!(driver.banner(), None);
    }

    #[tokio::test]
    async fn what_waits_for_the_session_hears_how_connecting_ends() {
        let driver = AccountDriver::new(Handle::current(), Arc::new(Recorder(Mutex::new(Vec::new()))), Arc::new(MemoryCredentials::default()), "test");
        let soon = Duration::from_secs(1);
        // Nothing connecting: answered at once.
        assert!(tokio::time::timeout(soon, driver.ready_session()).await.expect("at once").is_none());
        // A start with no credential kept ends the wait with the sign-in.
        let account = Account { server: "http://127.0.0.1:9/".into(), user_id: "alice".into(), ..Default::default() };
        driver.start(account);
        assert!(tokio::time::timeout(Duration::from_secs(5), driver.ready_session()).await.expect("ended").is_none());
        // Connecting that fails ends it too: the banner says why, and the try after the wait is not waited for.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        let account = Account { server, login_name: "alice".into(), user_id: "alice".into(), display_name: "Alice".into(), trusted_certificates: Vec::new() };
        driver.connect(account, Credentials { login_name: "alice".into(), app_password: "not-a-real-one".into() });
        let waiting = tokio::spawn({
            let driver = driver.clone();
            async move { driver.ready_session().await }
        });
        assert!(tokio::time::timeout(Duration::from_secs(10), waiting).await.expect("ended").unwrap().is_none());
        assert_eq!(driver.banner(), Some(Banner::Unreachable));
        assert!(tokio::time::timeout(soon, driver.ready_session()).await.expect("at once while waiting to try again").is_none());
        driver.sign_out();
    }

    /// The account's files through a database in memory, with `account` kept: the root to remove, and the files.
    fn files_with_disk(account: &Account) -> (std::path::PathBuf, crate::files::AccountFiles) {
        let root = std::env::temp_dir().join(format!("vox-driver-{}", crate::new_reference_id()));
        let files = crate::files::AccountFiles::with_disk(crate::files::Paths::under(&root), Arc::new(crate::store::MemoryDisk::default()));
        files.save_account(account).unwrap();
        (root, files)
    }

    #[tokio::test]
    async fn a_start_without_the_server_shows_the_cached_list() {
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let credentials = Arc::new(MemoryCredentials::default());
        let driver = AccountDriver::new(Handle::current(), recorder.clone(), credentials.clone(), "test");
        // A port nothing listens on: the server cannot be reached.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        let account = Account { server, login_name: "alice".into(), user_id: "alice".into(), display_name: "Alice".into(), trusted_certificates: Vec::new() };
        credentials.save(&account.key(), &Credentials { login_name: "alice".into(), app_password: "not-a-real-one".into() }).await.unwrap();
        let (root, files) = files_with_disk(&account);
        // What the last run kept of the list.
        files.keep_list(&account.key(), &[call_conversation("design", false, None), call_conversation("lunch", false, None)], &[]).unwrap();
        driver.keep_with(files);
        driver.start(account);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !recorder.0.lock().unwrap().iter().any(|event| event == "ConnectFailed") && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let events = recorder.0.lock().unwrap().clone();
        assert_eq!(events.first().map(String::as_str), Some("ListUpdated { removed: [], call_over: None }"), "the list shows before connecting ends");
        let mut tokens: Vec<String> = driver.list().all().map(|conversation| conversation.token.clone()).collect();
        tokens.sort();
        assert_eq!(tokens, ["design", "lunch"]);
        assert_eq!(driver.banner(), Some(Banner::Unreachable), "the banner says the server cannot be reached");
        driver.sign_out();
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_start_without_the_server_shows_the_participants_as_last_kept() {
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let credentials = Arc::new(MemoryCredentials::default());
        let driver = AccountDriver::new(Handle::current(), recorder.clone(), credentials.clone(), "test");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let server = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        let account = Account { server, login_name: "alice".into(), user_id: "alice".into(), display_name: "Alice".into(), trusted_certificates: Vec::new() };
        credentials.save(&account.key(), &Credentials { login_name: "alice".into(), app_password: "not-a-real-one".into() }).await.unwrap();
        let (root, files) = files_with_disk(&account);
        let person = |id: i64, name: &str| -> talk_api::participants::Participant {
            serde_json::from_value(serde_json::json!({ "attendeeId": id, "actorType": "users", "actorId": name, "displayName": name, "participantType": 3 })).unwrap()
        };
        files.keep_list(&account.key(), &[call_conversation("design", false, None)], &[]).unwrap();
        files.keep_participants(&account.key(), "design", &[person(1, "alice"), person(2, "ben")]).unwrap();
        driver.keep_with(files);
        driver.start(account);
        let deadline = Instant::now() + Duration::from_secs(10);
        while driver.state().pending.is_none() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        driver.want_participants("design", false);
        let deadline = Instant::now() + Duration::from_secs(10);
        while driver.participants("design").and_then(|people| people.known).is_none() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let known = driver.participants("design").and_then(|people| people.known).expect("the participants as last kept");
        assert_eq!(known.people.iter().map(|person| person.name()).collect::<Vec<_>>(), ["alice", "ben"]);
        driver.sign_out();
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_scheduled_message_posted_while_closed_unarchives_at_the_next_start() {
        // Talk posted it at 2000 while the app was closed; the conversation is still archived (Talk never unarchives on
        // one's own messages), and its scheduled messages no longer hold it.
        fn answer(line: &str) -> (u16, serde_json::Value) {
            let conversation = |archived: bool| serde_json::json!({ "id": 1, "token": "t", "type": 2, "displayName": "t", "participantType": 3, "lastActivity": 2000, "isArchived": archived });
            match line {
                "GET /ocs/v2.php/cloud/capabilities" => (200, serde_json::json!({ "version": { "major": 35, "minor": 0, "micro": 0, "string": "35.0.0" }, "capabilities": { "spreed": { "features": [] } } })),
                "GET /ocs/v2.php/apps/spreed/api/v4/room" => (200, serde_json::json!([conversation(true)])),
                "GET /ocs/v2.php/apps/spreed/api/v1/chat/t/schedule" => (200, serde_json::json!([])),
                "DELETE /ocs/v2.php/apps/spreed/api/v4/room/t/archive" => (200, conversation(false)),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let account = Account { server, login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        let (root, files) = files_with_disk(&account);
        // The last run scheduled it for 1000 and kept it.
        files.save_scheduled_here(&account.key(), &[crate::send_later::Waiting { id: "77".into(), token: "t".into(), send_at: 1000 }]).unwrap();
        let credentials = Arc::new(MemoryCredentials::default());
        credentials.save(&account.key(), &Credentials { login_name: "ann".into(), app_password: "none".into() }).await.unwrap();
        let driver = AccountDriver::new(Handle::current(), Arc::new(Recorder(Mutex::new(Vec::new()))), credentials, "test");
        driver.keep_with(files.clone());
        driver.start(account.clone());
        let unarchive = "DELETE /ocs/v2.php/apps/spreed/api/v4/room/t/archive";
        let deadline = Instant::now() + Duration::from_secs(10);
        while !log.lock().unwrap().iter().any(|line| line == unarchive) && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let asked: Vec<String> = log.lock().unwrap().iter().filter(|line| line.contains("/t/")).cloned().collect();
        assert_eq!(asked, ["GET /ocs/v2.php/apps/spreed/api/v1/chat/t/schedule", unarchive]);
        settle().await;
        assert!(!driver.list().get("t").unwrap().is_archived, "back in the list");
        assert!(files.scheduled_here(&account.key()).is_empty(), "followed no more, on disk too");
        driver.sign_out();
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn the_list_is_kept_as_it_changes_and_once_a_second_at_most() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                "GET /ocs/v2.php/cloud/capabilities" => (200, serde_json::json!({ "version": { "major": 35, "minor": 0, "micro": 0, "string": "35.0.0" }, "capabilities": { "spreed": { "features": [] } } })),
                "GET /ocs/v2.php/apps/spreed/api/v4/room" => (200, serde_json::json!([{ "id": 1, "token": "new", "type": 2, "displayName": "New", "participantType": 3, "lastActivity": 9 }])),
                _ => (404, serde_json::json!({})),
            }
        }
        let server = scripted_server(Arc::new(Mutex::new(Vec::new())), answer).await;
        let account = Account { server, login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        let (root, files) = files_with_disk(&account);
        files.keep_list(&account.key(), &[call_conversation("old", false, None)], &[]).unwrap();
        let credentials = Arc::new(MemoryCredentials::default());
        credentials.save(&account.key(), &Credentials { login_name: "ann".into(), app_password: "none".into() }).await.unwrap();
        let driver = AccountDriver::new(Handle::current(), Arc::new(Recorder(Mutex::new(Vec::new()))), credentials, "test");
        driver.keep_with(files.clone());
        driver.start(account.clone());
        let deadline = Instant::now() + Duration::from_secs(10);
        while driver.list().get("new").is_none() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(driver.list().get("old").is_none(), "the first list replaced the cached one");
        let kept = || files.cached_list(&account.key()).into_iter().map(|conversation| conversation.token).collect::<Vec<_>>();
        assert_eq!(kept(), ["old"], "not written at once");
        tokio::time::sleep(KEEP_LIST_EVERY + Duration::from_millis(500)).await;
        assert_eq!(kept(), ["new"], "the server's list, kept; the one gone, dropped");
        driver.sign_out();
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn a_start_without_a_kept_credential_asks_to_sign_in() {
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = AccountDriver::new(Handle::current(), recorder.clone(), Arc::new(MemoryCredentials::default()), "test");
        let account = Account { server: "http://127.0.0.1:9/".into(), user_id: "alice".into(), ..Default::default() };
        driver.start(account);
        let deadline = Instant::now() + Duration::from_secs(5);
        while recorder.0.lock().unwrap().is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(*recorder.0.lock().unwrap(), ["SignInNeeded"]);
    }

    #[tokio::test]
    async fn a_server_without_talk_for_the_account_is_not_connected_to_and_nothing_panics() {
        fn answer(line: &str) -> (u16, serde_json::Value) {
            match line {
                // Talk turned off for the account since it signed in: no `spreed` in the capabilities.
                "GET /ocs/v2.php/cloud/capabilities" => (200, serde_json::json!({ "version": { "major": 35, "minor": 0, "micro": 0, "string": "35.0.0" }, "capabilities": {} })),
                _ => (404, serde_json::json!({})),
            }
        }
        let log = Arc::new(Mutex::new(Vec::new()));
        let server = scripted_server(log.clone(), answer).await;
        let recorder = Arc::new(Recorder(Mutex::new(Vec::new())));
        let driver = AccountDriver::new(Handle::current(), recorder.clone(), Arc::new(MemoryCredentials::default()), "test");
        let account = Account { server, login_name: "ann".into(), user_id: "ann".into(), display_name: "Ann".into(), trusted_certificates: Vec::new() };
        driver.connect(account, Credentials { login_name: "ann".into(), app_password: "none".into() });
        let deadline = Instant::now() + Duration::from_secs(10);
        while !recorder.0.lock().unwrap().iter().any(|event| event == "ConnectFailed") && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(*recorder.0.lock().unwrap(), ["ConnectFailed"], "no session, and no banner saying the server cannot be reached");
        assert!(driver.session().is_none());
        assert_eq!(driver.banner(), None);
        // Nothing asks Talk of a session without it: no conversation list, no message sent.
        assert!(log.lock().unwrap().iter().all(|line| line == "GET /ocs/v2.php/cloud/capabilities"), "{:?}", log.lock().unwrap());
        driver.sign_out();
    }
}
