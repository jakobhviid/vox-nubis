//! The open conversation (DESIGN.md, "The conversation"): its header, the timeline, the composer.
//!
//! One task on the runtime owns the conversation's `ChatSession` and runs the view's commands one at a time
//! (load, send, edit, react...), sending a snapshot of the timeline back after each; a second task waits for new
//! messages and hands them to the first. The view draws snapshots, reusing a message's widget while it is unchanged
//! and changing only the rows that changed, so the keyboard's focus, a screen reader's place and an open menu stay.

use crate::message::{self, Item, RowObject};
use crate::tasks;
use crate::window::{Session, Window};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use vox_core::calls::Buttons;
use vox_core::drafts::{Draft, DraftStore};
use vox_core::links::PreviewState;
use vox_core::session::ChatSession;
use vox_core::talk_api::chat::{ChatPage, MentionSuggestion, Message};
use vox_core::talk_api::conversations::{Conversation, ConversationType};
use vox_core::timeline::{Entry, Gap, GapEdge, Outgoing, OutgoingContent, ReadMarker};
use vox_linux::store::Store;
use vox_core::i18n::{fill, tr, tr_in, tr_n};

/// What the view asks of its session.
pub enum Command {
    LoadLatest,
    LoadOlder,
    SendText { text: String, reply_to: Option<i64> },
    SendFile { path: std::path::PathBuf, reply_to: Option<i64> },
    Edit { id: i64, text: String },
    Delete { id: i64 },
    React { id: i64, emoji: String },
    Pin { id: i64, pinned: bool },
    /// The person has seen the messages up to this one (PRINCIPLES.md, 2).
    MarkRead { up_to: i64 },
    /// Mark Unread from Here: the read marker goes back to before this message.
    MarkUnreadFrom { id: i64 },
    /// Undo after Mark Unread from Here: the read marker goes back to where it was.
    MoveReadMarker { to: i64 },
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
    /// New messages from waiting, and when they arrived.
    Apply { page: ChatPage, received: std::time::Instant },
    Flush,
    /// The view closed: the task ends, once a file on its way is sent.
    Close,
    /// The server no longer has the conversation for this account (its chat answers 404).
    Gone,
    /// The session's own: the file on its way is uploaded and posted, or failed (`Uploading`).
    Uploaded { reference_id: String, source: String, result: vox_core::talk_api::Result<()> },
}

/// A thread view's list, given the timeline's new messages (`ConversationView::watch_threads`); `false` once closed.
pub type ThreadWatcher = Box<dyn Fn(&[Message]) -> bool>;

/// A file on its way, which runs beside the view's other commands so a reaction or an edit does not wait for it: its
/// outbox entry's reference, the file's own reference, and the upload.
struct Uploading {
    reference_id: String,
    source: String,
    upload: std::pin::Pin<Box<dyn std::future::Future<Output = vox_core::talk_api::Result<()>> + Send>>,
}

enum Update {
    Snapshot(Snapshot),
    Typing { session: String, typing: bool },
    Preview { id: i64, state: Option<PreviewState> },
    Problem(String),
    /// A change the server took, said in a toast.
    Done(&'static str),
    /// The server took a read marker.
    Read { marker: i64 },
    /// The server took the marker Mark Unread from Here put back, and has the conversation so after (with
    /// `federation-v1`).
    MarkedUnread { marker: i64, conversation: Option<Box<Conversation>> },
    /// Mark Unread from Here failed (a problem says why): the view takes it back.
    MarkUnreadFailed,
    /// The server refused the credential.
    SignedOut,
    /// The conversation is gone: deleted, or the account removed from it.
    Gone,
    /// A pending or failed message taken back out of the outbox, to change in the composer.
    TakenBack { text: String, reply_to: Option<i64> },
    /// An upload's progress: bytes sent of the whole.
    Progress { reference_id: String, done: u64, total: u64 },
    /// After `Command::Reveal`: whether the message is held now; `None` when the server cannot load around it.
    Revealed { id: i64, found: Option<bool> },
    /// An edit the server did not take, and why: its text goes back into the composer, or, where something else is
    /// typed there, into a toast's Copy Text, so nothing typed is lost.
    EditFailed { id: i64, text: String, reason: String },
}

pub struct Snapshot {
    pub items: Vec<Item>,
    pub has_older: bool,
    pub last_common_read: Option<i64>,
    /// The answer to `Command::FillGap`: the view keeps the person's place as the page comes in beside the gap.
    pub filled_gap: bool,
}

fn snapshot(chat: &ChatSession) -> Snapshot {
    let timeline = chat.timeline();
    Snapshot { items: items_of(timeline), has_older: timeline.has_older(), last_common_read: timeline.last_common_read(), filled_gap: false }
}

/// The timeline's entries as the view's items.
fn items_of(timeline: &vox_core::timeline::Timeline) -> Vec<Item> {
    timeline
        .entries()
        .into_iter()
        .map(|entry| match entry {
            Entry::Message(message) => Item::Message(Box::new(message.clone())),
            Entry::Thread(summary) => Item::Thread(Box::new(message::ThreadItem::from_summary(&summary))),
            Entry::ThreadReply(message) => Item::ThreadReply(Box::new(message.clone())),
            Entry::Gap(gap) => Item::Gap(gap),
            Entry::Pending(outgoing) => Item::Pending(outgoing.clone()),
            Entry::ThreadPending(outgoing) => Item::ThreadPending(outgoing.clone()),
        })
        .collect()
}

/// Where the person is in the timeline, kept while a gap is filled beside what they read: the distance from the top
/// when the page comes in below them (scrolling down into the gap), from the bottom when it comes in above.
#[derive(Clone, Copy, Debug)]
enum Place {
    FromTop(f64),
    FromBottom(f64),
}

/// What the view knows of a row in the timeline, beside its widget.
pub struct RowInfo {
    /// What a screen reader says for it, its state aside.
    pub label: String,
    /// The newest message in it (0 for a line between messages), to tell what has been seen.
    pub newest: i64,
    /// One's own message's state mark (sent, read by everyone), by the message it is for, changed in place.
    pub status: Option<(i64, glib::WeakRef<gtk::Image>)>,
    /// Its hover toolbar, hidden while the timeline is narrow.
    pub actions: Option<glib::WeakRef<gtk::Box>>,
    /// The gap it stands for, filled as it comes into view.
    pub gap: Option<Gap>,
}

impl RowInfo {
    /// A row that only says something: a day, the "New messages" line, a system message.
    pub fn text(label: &str) -> Self {
        Self { label: label.to_string(), newest: 0, status: None, actions: None, gap: None }
    }

    /// The label with the state mark's words, as a screen reader reads the row.
    fn spoken(&self) -> String {
        match self.status.as_ref().and_then(|(_, image)| image.upgrade()).and_then(|image| image.tooltip_text()) {
            Some(state) => format!("{}. {state}", self.label),
            None => self.label.clone(),
        }
    }
}

struct ViewState {
    reply_to: Option<(i64, String)>,
    editing: Option<i64>,
    /// The rows by key, with what they showed when made (their fingerprint): a row is kept while it shows the same.
    rows: HashMap<String, (u64, RowObject)>,
    /// Each row's label, newest message and state mark.
    info: HashMap<gtk::Widget, RowInfo>,
    /// The list items showing rows now, for their labels and for what is on screen.
    bound: HashMap<gtk::Widget, glib::WeakRef<gtk::ListItem>>,
    previews: HashMap<i64, Option<PreviewState>>,
    preview_slots: HashMap<i64, glib::WeakRef<gtk::Box>>,
    progress_bars: HashMap<String, glib::WeakRef<gtk::ProgressBar>>,
    items: Vec<Item>,
    last_common_read: Option<i64>,
    has_older: bool,
    loading_older: bool,
    keep_from_bottom: Option<f64>,
    /// The first row when older messages were asked for (or the row beside a gap being filled), to keep in view when
    /// they come.
    anchor: Option<RowObject>,
    /// A message to go to once it is loaded or its thread opened, and where it opens when the server cannot load it.
    jump: Option<(i64, Option<String>)>,
    /// A page into a gap is on its way, and the place to keep when it comes.
    filling_gap: bool,
    place: Option<Place>,
    mention_generation: u64,
}

pub struct ConversationView {
    window: Weak<Window>,
    pub session: Session,
    pub token: String,
    conversation: RefCell<Conversation>,
    commands: tokio::sync::mpsc::UnboundedSender<Command>,
    alive: Arc<AtomicBool>,
    /// Told when the view closes, so the chat's signaling session stops waiting and leaves the conversation at once.
    closing: Arc<tokio::sync::Notify>,
    /// Closed (its sender dropped) once the chat's signaling session has left the conversation.
    left: tokio::sync::watch::Receiver<()>,
    root: adw::ToolbarView,
    title: adw::WindowTitle,
    /// The timeline: a list view, so only the rows on screen are measured and drawn; its model holds each row's
    /// widget, reused while the message is unchanged.
    timeline: gtk::ListView,
    rows_model: gio::ListStore,
    scrolled: gtk::ScrolledWindow,
    composer: gtk::TextView,
    context_bar: gtk::Box,
    context_label: gtk::Label,
    /// Files and pictures pasted into the composer, waiting for Send or Cancel in the bar above it: their paths, and
    /// whether the app wrote the file (a pasted picture's PNG, deleted when cancelled).
    staged: RefCell<Vec<(std::path::PathBuf, bool)>>,
    staged_bar: gtk::Box,
    /// A pasted picture's thumbnail, else the file type's icon.
    staged_icon: gtk::Image,
    staged_label: gtk::Label,
    send_button: gtk::Button,
    /// Schedule Message… in the attach menu, there while there is text to schedule.
    schedule_action: std::cell::OnceCell<gio::SimpleAction>,
    mentions: gtk::Popover,
    mention_list: gtk::ListBox,
    pub store: Store,
    state: RefCell<ViewState>,
    /// The header's call buttons: audio (start, join, or show the call this client is in), video, and Leave Call.
    call_button: gtk::Button,
    video_button: gtk::Button,
    leave_button: gtk::Button,
    typing_label: gtk::Label,
    /// Whether the timeline follows its foot.
    stuck: std::cell::Cell<bool>,
    /// The timeline held still for an open menu, and goes to its foot when the menu closes (`holds_still`).
    foot_waits: std::cell::Cell<bool>,
    /// The view is on its way to the "New Messages" line (`line_to_top`), and loads no older messages meanwhile.
    placing_line: std::cell::Cell<bool>,
    /// The quick reactions in a message's menu, in the order first shown while the conversation is open: reacting
    /// changes which are used most, and the buttons would otherwise move under the pointer between two clicks.
    pub quick_reactions: std::cell::OnceCell<Vec<String>>,
    /// Rows whose message changed, kept as the same item in the list with their old widget, to be made again in place
    /// once the list has its new rows (`message::kept`).
    remade: RefCell<Vec<(RowObject, gtk::Widget)>>,
    /// Each message's reaction chips in the order they were first shown: a new reaction comes at the end, so a chip
    /// stays where it was between two clicks.
    chip_order: RefCell<HashMap<i64, Vec<String>>>,
    /// Who reacted to which message, from Talk's reactions endpoint as a chip's tooltip or long press asks, and the
    /// messages being asked about.
    pub who_reacted: RefCell<vox_core::reactions::WhoReacted>,
    pub who_reacted_asking: RefCell<std::collections::HashSet<i64>>,
    /// Voice messages: how long each is (by file id, once fetched), and the one playing or paused, one at a time.
    pub voice_lengths: RefCell<HashMap<String, Duration>>,
    pub voice_playing: RefCell<Option<crate::message::VoicePlaying>>,
    /// The open thread views' lists, each with the newest message it was given (`watch_threads`).
    thread_watchers: RefCell<Vec<(i64, ThreadWatcher)>>,
    /// The timeline's scroll position when it last moved, and when the person last scrolled, pressed or typed in
    /// it: a move up lets go of the foot only when the person made it, not when rows change size under it.
    scrolled_to: std::cell::Cell<f64>,
    handled: std::cell::Cell<Option<std::time::Instant>>,
    /// When the person last scrolled with a wheel or touchpad: a change to the rows does not hold the view then
    /// (`hold_view`), as the person moves it themselves.
    wheeled: std::cell::Cell<Option<std::time::Instant>>,
    /// Counts the holds of the view (`hold_view`): only the newest corrects the scroll position.
    hold_generation: std::cell::Cell<u64>,
    /// Catching up: the newest message read when the conversation was opened, or before the one Mark Unread from
    /// Here was chosen on (the "New messages" line goes after it), and whether the timeline was scrolled to that line
    /// yet.
    unread: std::cell::Cell<(i64, bool)>,
    /// After Mark Unread from Here, for Undo or a failure: the server's read marker and the line as they were.
    unread_before: std::cell::Cell<Option<(i64, i64)>>,
    /// Back to the newest, shown while the person has scrolled up, with the number of unread messages below it.
    jump_down: gtk::Button,
    jump_revealer: gtk::Revealer,
    jump_badge: gtk::Label,
    /// What the person has seen, and what the server was told (PRINCIPLES.md, 2).
    read: std::cell::Cell<ReadMarker>,
    /// A look at what is on screen is due (coalesced to one per main loop turn), and a read marker waits to go.
    seen_due: std::cell::Cell<bool>,
    read_due: std::cell::Cell<bool>,
    /// The timeline is phone-narrow: no hover toolbar beside bubbles.
    narrow: std::cell::Cell<bool>,
    /// The newest pinned message, unless hidden.
    /// The pinned message, as a slim bar under the header: its author and text; a click goes to it.
    pin_banner: gtk::Revealer,
    pin_text: gtk::Label,
    pinned_shown: std::cell::Cell<i64>,
    /// The pins, from the server's list once and then following the chat's pin and unpin notices (one's own come
    /// back as the server's answer), so the bar changes as they arrive. `None` until the list is in.
    pins: RefCell<Option<vox_core::pins::Pins>>,
    /// The newest pin or unpin notice the pins have followed.
    pins_seen: std::cell::Cell<i64>,
    pins_loading: std::cell::Cell<bool>,
    /// The pin the account hid: the conversation's `hiddenPinnedId`, or the one hidden here before a refresh says so.
    pin_hidden: std::cell::Cell<i64>,
    /// In a breakout room, or a parent whose rooms are open: what the account can do there.
    breakout_banner: Rc<crate::breakout_rooms::Banner>,
    /// A call on here that this client is not in, with Join (`call_bar`).
    call_bar: Rc<crate::call_bar::CallBar>,
    /// Who is typing (by session), with when they last said so.
    typing: RefCell<HashMap<String, std::time::Instant>>,
    /// This client's typing: when it last typed, and whether the others were told.
    own_typing: RefCell<(Option<std::time::Instant>, bool)>,
    signaling: Arc<Mutex<Signaling>>,
    /// The client of the chat's signaling session: its own cookies, shared by its clones.
    typing_client: vox_core::talk_api::Client,
    /// Find in the conversation (Ctrl+F): the bar, its entry, where it is among the hits, and the hits (newest first).
    find_bar: gtk::SearchBar,
    find_entry: gtk::SearchEntry,
    find_position: gtk::Label,
    find_hits: RefCell<(Vec<vox_core::talk_api::search::SearchHit>, usize)>,
    /// The details panel beside the conversation (`crate::details`), whose split view holds both.
    details: std::cell::OnceCell<Rc<crate::details::Details>>,
    /// Favorite in the menu: a check item whose state follows the conversation.
    favorite: std::cell::OnceCell<gio::SimpleAction>,
    /// The menu's Archive and Unarchive, one enabled (and shown) as the conversation is (`update_conversation`).
    archiving: std::cell::OnceCell<(gio::SimpleAction, gio::SimpleAction)>,
    /// The empty composer's hint, which names the conversation.
    composer_hint: std::cell::OnceCell<gtk::Label>,
    /// A group's participants as last fetched, for the header's "4 people · 1 online": the line, when it was fetched,
    /// and the newest message that changed who is in it, to fetch again after the next one.
    participants: RefCell<Option<(String, std::time::Instant)>>,
    membership_seen: std::cell::Cell<i64>,
    /// The newest system message seen that changed the conversation's settings (read-only, its name, the lobby) or its
    /// call: a newer one fetches the conversation at once, rather than wait for the list (`follow_settings`).
    settings_seen: std::cell::Cell<i64>,
    /// The server said the conversation is gone (`gone`), once.
    gone: std::cell::Cell<bool>,
    /// The composer, and the line said in its place while the account cannot write here: one shows, as
    /// `Conversation::can_chat` says.
    composer_area: std::cell::OnceCell<(adw::Clamp, gtk::Label)>,
    /// Narrow (a phone), Video Call moves from the header into the menu: the menu's section that holds it then.
    header_narrow: std::cell::Cell<bool>,
    video_menu: gio::Menu,
    video_action: std::cell::OnceCell<gio::SimpleAction>,
}

/// The chat's signaling session, for typing: this client's session and the others in the conversation.
struct Signaling {
    own: Option<String>,
    sessions: Vec<(String, String)>,
    /// With the HPB, messages go over its connection rather than Talk's internal signaling.
    hpb: Option<vox_core::talk_api::hpb::HpbSender>,
    /// Whether the person is looking: the window is the active one (`session_state`).
    looking: bool,
}

impl Default for Signaling {
    fn default() -> Self {
        Self { own: None, sessions: Vec::new(), hpb: None, looking: true }
    }
}

impl ConversationView {
    pub fn new(window: &Rc<Window>, session: Session, conversation: Conversation) -> Rc<Self> {
        let token = conversation.token.clone();
        let (commands, receiver) = tokio::sync::mpsc::unbounded_channel();
        let (updates, updates_receiver) = async_channel::unbounded::<Update>();
        let alive = Arc::new(AtomicBool::new(true));
        let closing = Arc::new(tokio::sync::Notify::new());
        let (signaling_on, left) = tokio::sync::watch::channel(());
        let cursor: Arc<Mutex<(Option<i64>, Option<i64>)>> = Arc::new(Mutex::new((None, None)));
        let store = window.store.clone();

        let mut chat = ChatSession::new(session.client.clone(), session.talk(), session.capabilities.reference_api, &session.account.user_id, &token);
        chat.set_local_previews(window.store.settings().local_link_previews);
        tasks::runtime().spawn(run_commands(chat, receiver, updates.clone(), cursor.clone(), store.clone(), session.account.key()));
        let shown = window.window.is_visible() && !window.window.is_suspended();
        let chat_wait = Arc::new(Mutex::new(vox_core::updates::ChatWait::new(shown)));
        let wake = Arc::new(tokio::sync::Notify::new());
        tasks::runtime().spawn(wait_for_messages(session.client.clone(), token.clone(), commands.clone(), cursor, alive.clone(), chat_wait.clone(), wake.clone()));

        let session_client_fresh = session.client.fresh_session();
        let unread_from = if conversation.unread_messages > 0 { conversation.last_read_message } else { 0 };
        let read_from = conversation.last_read_message;
        let breakout_banner = crate::breakout_rooms::Banner::new(window, &session, &token);
        let call_bar = crate::call_bar::CallBar::new(window, session.client.clone(), &token);
        let this = Rc::new(ConversationView {
            window: Rc::downgrade(window),
            session,
            token,
            conversation: RefCell::new(conversation),
            commands,
            alive,
            closing,
            left,
            root: adw::ToolbarView::new(),
            title: adw::WindowTitle::new("", ""),
            timeline: gtk::ListView::builder().css_classes(["background"]).build(),
            rows_model: gio::ListStore::new::<RowObject>(),
            // External rather than Never: a row wider than a phone's window is cut at its end rather than make the
            // whole conversation (its header and composer too) wider than the window.
            scrolled: gtk::ScrolledWindow::builder().vexpand(true).hscrollbar_policy(gtk::PolicyType::External).build(),
            composer: gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).top_margin(6).bottom_margin(6).left_margin(6).right_margin(6).build(),
            context_bar: gtk::Box::builder().spacing(6).visible(false).margin_start(12).margin_end(12).build(),
            context_label: gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build(),
            staged: RefCell::new(Vec::new()),
            staged_bar: gtk::Box::builder().spacing(10).visible(false).margin_start(12).margin_end(12).margin_top(6).css_classes(["staged-bar"]).build(),
            staged_icon: gtk::Image::builder().pixel_size(32).width_request(48).height_request(48).build(),
            staged_label: gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::Middle).build(),
            // Flat until there is something to send (`update_send_button`): an insensitive suggested button draws as a
            // muddy half-strength accent.
            // Translators: the button that sends a typed message.
            send_button: gtk::Button::builder().icon_name("vox-send-symbolic").tooltip_text(tr("Send")).css_classes(["flat", "circular"]).valign(gtk::Align::End).build(),
            schedule_action: std::cell::OnceCell::new(),
            mentions: gtk::Popover::builder().autohide(false).has_arrow(false).position(gtk::PositionType::Top).build(),
            mention_list: gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build(),
            store,
            state: RefCell::new(ViewState {
                reply_to: None,
                editing: None,
                rows: HashMap::new(),
                info: HashMap::new(),
                bound: HashMap::new(),
                previews: HashMap::new(),
                preview_slots: HashMap::new(),
                progress_bars: HashMap::new(),
                items: Vec::new(),
                last_common_read: None,
                has_older: true,
                loading_older: false,
                keep_from_bottom: None,
                anchor: None,
                jump: None,
                filling_gap: false,
                place: None,
                mention_generation: 0,
            }),
            stuck: std::cell::Cell::new(true),
            foot_waits: std::cell::Cell::new(false),
            placing_line: std::cell::Cell::new(false),
            quick_reactions: std::cell::OnceCell::new(),
            remade: RefCell::new(Vec::new()),
            chip_order: RefCell::new(HashMap::new()),
            who_reacted: RefCell::new(vox_core::reactions::WhoReacted::new()),
            who_reacted_asking: RefCell::new(std::collections::HashSet::new()),
            voice_lengths: RefCell::new(HashMap::new()),
            voice_playing: RefCell::new(None),
            thread_watchers: RefCell::new(Vec::new()),
            scrolled_to: std::cell::Cell::new(0.0),
            handled: std::cell::Cell::new(None),
            wheeled: std::cell::Cell::new(None),
            hold_generation: std::cell::Cell::new(0),
            unread: std::cell::Cell::new((unread_from, false)),
            unread_before: std::cell::Cell::new(None),
            // Translators: the button that scrolls a conversation down to its newest message.
            jump_down: gtk::Button::builder().icon_name("go-down-symbolic").tooltip_text(tr("Jump to the Newest")).css_classes(["osd", "circular", "jump-down"]).build(),
            jump_revealer: gtk::Revealer::builder().transition_type(gtk::RevealerTransitionType::Crossfade).transition_duration(150).visible(false).build(),
            jump_badge: gtk::Label::builder().css_classes(["jump-badge", "numeric"]).halign(gtk::Align::Center).valign(gtk::Align::Start).visible(false).can_target(false).accessible_role(gtk::AccessibleRole::Presentation).build(),
            read: std::cell::Cell::new(ReadMarker::new(read_from)),
            seen_due: std::cell::Cell::new(false),
            read_due: std::cell::Cell::new(false),
            narrow: std::cell::Cell::new(false),
            pin_banner: gtk::Revealer::builder().transition_type(gtk::RevealerTransitionType::SlideDown).build(),
            pin_text: gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).use_markup(true).build(),
            pinned_shown: std::cell::Cell::new(0),
            pins: RefCell::new(None),
            pins_seen: std::cell::Cell::new(0),
            pins_loading: std::cell::Cell::new(false),
            pin_hidden: std::cell::Cell::new(0),
            breakout_banner,
            call_bar,
            call_button: gtk::Button::builder().icon_name("call-start-symbolic").tooltip_text(tr("Start Audio Call")).build(),
            video_button: gtk::Button::builder().icon_name("camera-video-symbolic").tooltip_text(tr("Start Video Call")).build(),
            leave_button: gtk::Button::builder().icon_name("call-stop-symbolic").tooltip_text(tr("Leave Call")).css_classes(["call-hang-up"]).visible(false).build(),
            typing_label: gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label", "caption"]).build(),
            typing: RefCell::new(HashMap::new()),
            own_typing: RefCell::new((None, false)),
            signaling: Arc::new(Mutex::new(Signaling::default())),
            typing_client: session_client_fresh.clone(),
            find_bar: gtk::SearchBar::new(),
            find_entry: gtk::SearchEntry::builder().placeholder_text(tr("Find in conversation")).hexpand(true).search_delay(300).build(),
            find_position: gtk::Label::builder().css_classes(["dim-label", "numeric"]).width_chars(8).build(),
            find_hits: RefCell::new((Vec::new(), 0)),
            details: std::cell::OnceCell::new(),
            favorite: std::cell::OnceCell::new(),
            archiving: std::cell::OnceCell::new(),
            composer_hint: std::cell::OnceCell::new(),
            participants: RefCell::new(None),
            membership_seen: std::cell::Cell::new(0),
            settings_seen: std::cell::Cell::new(0),
            gone: std::cell::Cell::new(false),
            composer_area: std::cell::OnceCell::new(),
            header_narrow: std::cell::Cell::new(false),
            video_menu: gio::Menu::new(),
            video_action: std::cell::OnceCell::new(),
        });
        {
            // The wait for new messages is shorter while the window shows, and gives up when it shows again
            // (`vox_core::updates::ChatWait`).
            let window = window.window.clone();
            let follow = move |window: &adw::ApplicationWindow| {
                if chat_wait.lock().expect("not poisoned").set_shown(window.is_visible() && !window.is_suspended()) {
                    wake.notify_waiters();
                }
            };
            let handlers = RefCell::new(vec![window.connect_suspended_notify(follow.clone()), window.connect_visible_notify(follow)]);
            this.root.connect_destroy(move |_| {
                for handler in handlers.take() {
                    window.disconnect(handler);
                }
            });
        }
        if this.session.talk().has("session-state") {
            // Clones of the signaling client share its cookies, and so its Nextcloud session and Talk session.
            tasks::runtime().spawn(session_state(session_client_fresh.clone(), this.token.clone(), this.alive.clone(), this.signaling.clone()));
            let window = window.window.clone();
            this.signaling.lock().expect("not poisoned").looking = window.is_visible() && !window.is_suspended();
            let follow = glib::clone!(
                #[weak]
                this,
                move |window: &adw::ApplicationWindow| {
                    // As a browser tab counts as looked at while it shows: minimised, hidden or closed into the
                    // background, the window is not.
                    this.signaling.lock().expect("not poisoned").looking = window.is_visible() && !window.is_suspended();
                }
            );
            let handlers = RefCell::new(vec![window.connect_suspended_notify(follow.clone()), window.connect_visible_notify(follow)]);
            // The window outlives the view: its handlers go with the view.
            this.root.connect_destroy(move |_| {
                for handler in handlers.take() {
                    window.disconnect(handler);
                }
            });
        }
        {
            // Read when seen: a look at the screen as the window comes to the front, and the timeline drawn again
            // (mentions in the accent colour, avatars for the style) when the accent or the style changes.
            let main_window = window.window.clone();
            let active = main_window.connect_is_active_notify(glib::clone!(
                #[weak]
                this,
                move |_| this.schedule_seen()
            ));
            let style = adw::StyleManager::default();
            let dark = style.connect_dark_notify(glib::clone!(
                #[weak]
                this,
                move |_| this.restyle()
            ));
            let accent = style.connect_accent_color_rgba_notify(glib::clone!(
                #[weak]
                this,
                move |_| this.restyle()
            ));
            let handlers = RefCell::new(Some((active, dark, accent)));
            this.root.connect_destroy(move |_| {
                if let Some((active, dark, accent)) = handlers.take() {
                    main_window.disconnect(active);
                    style.disconnect(dark);
                    style.disconnect(accent);
                }
            });
        }
        let stop = Stop { alive: this.alive.clone(), closing: this.closing.clone(), _signaling_on: signaling_on };
        tasks::runtime().spawn(typing_signaling(session_client_fresh, this.token.clone(), stop, this.signaling.clone(), updates.clone()));
        glib::timeout_add_seconds_local(2, glib::clone!(
            #[weak]
            this,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                this.tick_typing();
                glib::ControlFlow::Continue
            }
        ));
        crate::heif::start_probe();
        this.build();
        this.restore_draft();
        // The view is looked up for each update, so the loop does not keep a closed view alive.
        let weak = Rc::downgrade(&this);
        glib::spawn_future_local(async move {
            while let Ok(update) = updates_receiver.recv().await {
                let Some(this) = weak.upgrade() else { break };
                this.on_update(update);
            }
        });
        // The newest messages as last seen show at once, laid out as the timeline lays them out (threads folded); the
        // server's answer replaces them.
        let cached = this.store.cached_messages(&this.session.account.key(), &this.token);
        if !cached.is_empty() {
            let mut timeline = vox_core::timeline::Timeline::new();
            timeline.apply_new(ChatPage { messages: cached, last_given: None, last_common_read: None });
            this.render(Snapshot { items: items_of(&timeline), has_older: true, last_common_read: None, filled_gap: false });
        }
        this.send(Command::LoadLatest);
        this
    }

    /// The conversation with its details panel.
    /// A bar under the conversation's header (the window's connection banner).
    pub fn add_top_bar(&self, bar: &impl IsA<gtk::Widget>) {
        self.root.add_top_bar(bar);
    }

    pub fn widget(&self) -> &adw::BreakpointBin {
        self.details.get().expect("built with the view").widget()
    }

    pub fn send(&self, command: Command) {
        // Writing in the conversation reads it, after Mark Unread from Here too (`ReadMarker::release`).
        if matches!(command, Command::SendText { .. } | Command::SendFile { .. }) {
            self.release_read_hold();
        }
        let _ = self.commands.send(command);
    }

    pub fn close(&self) {
        self.save_draft();
        self.clear_staged();
        self.alive.store(false, Ordering::Relaxed);
        self.closing.notify_one();
        self.send(Command::Close);
        // Its row shows the draft left here, now that it is closed.
        if let Some(window) = self.window.upgrade() {
            window.refresh_row(&self.token);
        }
    }

    /// Done once the chat's signaling session, closed with the view, has left the conversation (or never joined), for
    /// Quit to wait on: otherwise Talk would list it in the conversation until the session expires.
    pub fn left(&self) -> impl std::future::Future<Output = ()> + 'static {
        let mut left = self.left.clone();
        async move { while left.changed().await.is_ok() {} }
    }

    pub fn focus_composer(&self) {
        self.composer.grab_focus();
    }

    /// The newest message read when the conversation was opened, while there were unread ones; 0 otherwise.
    pub fn unread_from(&self) -> i64 {
        self.unread.get().0
    }

    /// Mark Unread from Here (SPEC.md, "The read marker"): the "New Messages" line moves to the message at once, the
    /// read marker goes back to the message before it, and what is on screen does not read it again until the person
    /// leaves the conversation and comes back, or writes in it (`ReadMarker::hold`).
    pub fn mark_unread_from(self: &Rc<Self>, id: i64) {
        let mut read = self.read.get();
        let marker = read.hold();
        self.read.set(read);
        let (line, _) = self.unread.get();
        // Of an earlier one not yet answered or undone, the first is what Undo goes back to.
        if self.unread_before.get().is_none() {
            self.unread_before.set(Some((marker, line)));
        }
        // The line goes before the first message from someone else after this; the message is one.
        self.unread.set((id - 1, true));
        self.move_line();
        self.send(Command::MarkUnreadFrom { id });
    }

    /// The server took the marker Mark Unread from Here put back: the conversation's row shows the server's count,
    /// and a toast says so, with Undo.
    fn marked_unread(self: &Rc<Self>, marker: i64, conversation: Option<Conversation>) {
        let mut read = self.read.get();
        read.moved_back(marker);
        self.read.set(read);
        let Some(window) = self.window.upgrade() else { return };
        window.conversation_marked_unread(&self.token, conversation);
        let Some((before, _)) = self.unread_before.get() else { return };
        let (weak, token) = (Rc::downgrade(self), self.token.clone());
        // Translators: a toast after a conversation was marked unread from a message.
        window.toast_with_undo(tr("Marked unread"), move |window| match weak.upgrade().filter(|view| view.alive.load(Ordering::Relaxed)) {
            Some(view) => view.undo_unread(),
            // Closed since: the marker goes back without it.
            None => window.move_read_marker(&token, before),
        });
    }

    /// Undo after Mark Unread from Here, or its request failed: the line and the hold as they were, and (`undo`) the
    /// read marker where the server had it.
    fn take_back_unread(self: &Rc<Self>, undo: bool) {
        let Some((marker, line)) = self.unread_before.take() else { return };
        self.unread.set((line, true));
        self.move_line();
        self.release_read_hold();
        if undo {
            self.send(Command::MoveReadMarker { to: marker });
        }
        self.schedule_seen();
    }

    /// Draws the "New Messages" line where it goes, staying at the foot when the timeline was there (the rows
    /// above grow by the line, and the message after it takes its author's name again).
    fn move_line(self: &Rc<Self>) {
        let stuck = self.stuck.get();
        let count = self.redraw().len() as u32;
        if stuck && count > 0 {
            glib::idle_add_local_once(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move || this.scroll_rows(count - 1)
            ));
        }
    }

    fn undo_unread(self: &Rc<Self>) {
        self.take_back_unread(true);
    }

    /// The person came back to the conversation, which stayed open (a phone-narrow window, back to the list and in
    /// again): what they see reads it again.
    pub fn came_back(self: &Rc<Self>) {
        if self.read.get().is_held() {
            self.release_read_hold();
            self.schedule_seen();
        }
    }

    fn release_read_hold(&self) {
        let mut read = self.read.get();
        read.release();
        self.read.set(read);
        self.unread_before.set(None);
    }

    /// The server no longer has the conversation for this account (deleted elsewhere, or the account removed): the
    /// list is fetched whole at once, which takes it out and closes this view, rather than wait for the next full list.
    fn gone(&self) {
        if self.gone.replace(true) {
            return;
        }
        self.toast(tr("This conversation is gone: it was deleted, or you were removed from it"));
        if let Some(window) = self.window.upgrade() {
            window.refresh_fully();
        }
    }

    pub fn is_moderator(&self) -> bool {
        self.conversation.borrow().participant_type.is_moderator()
    }

    /// A one-to-one conversation (or one that was): its messages need no names over them.
    pub fn is_one_to_one(&self) -> bool {
        matches!(self.conversation.borrow().kind, ConversationType::OneToOne | ConversationType::FormerOneToOne)
    }

    /// Whether the account can write here now.
    pub fn can_chat(&self) -> bool {
        self.conversation.borrow().can_chat()
    }

    pub fn window(&self) -> Option<Rc<Window>> {
        self.window.upgrade()
    }

    /// Reply in Thread from a message's menu: the thread's title where the message or the timeline knows it.
    pub fn reply_in_thread(self: &Rc<Self>, root: i64, title: Option<&str>) {
        let title = title.filter(|title| !title.trim().is_empty()).map(str::to_string).or_else(|| {
            self.state.borrow().items.iter().find_map(|item| match item {
                Item::Thread(thread) if thread.root == root => Some(thread.title.clone()),
                _ => None,
            })
        });
        self.start_thread_reply(root, title.as_deref().unwrap_or(""));
    }

    pub fn own_user(&self) -> &str {
        &self.session.account.user_id
    }

    pub fn toast(&self, text: &str) {
        if let Some(window) = self.window.upgrade() {
            window.toast(text);
        }
    }

    /// A toast the caller keeps, to dismiss once what it announces is done.
    pub fn add_toast(&self, toast: adw::Toast) {
        if let Some(window) = self.window.upgrade() {
            window.add_toast(toast);
        }
    }

    fn build(self: &Rc<Self>) {
        let conversation = self.conversation.borrow().clone();
        self.title.set_title(&conversation.display_name);
        self.membership_seen.set(conversation.last_message.as_ref().map_or(0, |message| message.id));
        self.settings_seen.set(conversation.last_message.as_ref().map_or(0, |message| message.id));
        self.show_subtitle();
        if has_participant_line(&conversation) {
            self.load_participants();
        }
        let header = adw::HeaderBar::builder().title_widget(&self.title).build();

        let audio = self.call_button.clone();
        let video = self.video_button.clone();
        let leave = self.leave_button.clone();
        self.update_call_buttons();
        // In the call already, the audio button brings its window forward (the window decides: `Window::start_call`).
        audio.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.start_call(false)
        ));
        video.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.start_call(true)
        ));
        leave.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                if let Some(window) = this.window.upgrade() {
                    window.hang_up_in(&this.token);
                }
            }
        ));
        let details = crate::details::Details::new(self, self.window.clone(), &conversation, &self.root);
        // Translators: the panel beside a conversation with its participants, shared items and settings.
        let details_button = gtk::ToggleButton::builder().icon_name("vox-sidebar-right-symbolic").tooltip_text(tr("Conversation Details")).build();
        details.split().bind_property("show-sidebar", &details_button, "active").bidirectional().sync_create().build();
        let _ = self.details.set(details);
        let menu = gio::Menu::new();
        // Narrow, Video Call is here rather than in the header (`update_video_menu`).
        menu.append_section(None, &self.video_menu);
        let section = gio::Menu::new();
        // Translators: the conversation's menu, in its header.
        section.append(Some(tr("Conversation Details")), Some("conversation.details"));
        section.append(Some(tr("Find in Conversation")), Some("app.find"));
        menu.append_section(None, &section);
        let section = gio::Menu::new();
        if self.session.talk().has("threads") {
            section.append(Some(tr("Threads")), Some("conversation.threads"));
        }
        section.append(Some(tr("Scheduled Messages")), Some("conversation.scheduled"));
        menu.append_section(None, &section);
        if crate::breakout_rooms::can_manage(&self.session, &conversation) {
            let section = gio::Menu::new();
            section.append(Some(tr("Breakout Rooms")), Some("conversation.breakout-rooms"));
            menu.append_section(None, &section);
        }
        let section = gio::Menu::new();
        section.append(Some(tr("Mark as Unread")), Some("conversation.mark-unread"));
        section.append(Some(tr("Favorite")), Some("conversation.favorite"));
        menu.append_section(None, &section);
        if self.session.talk().has("archived-conversations-v2") {
            let section = gio::Menu::new();
            for (label, action) in [(tr_in("verb", "Archive"), "conversation.archive"), (tr("Unarchive"), "conversation.unarchive")] {
                let item = gio::MenuItem::new(Some(label), Some(action));
                item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
                section.append_item(&item);
            }
            menu.append_section(None, &section);
        }
        let menu_button = gtk::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&menu).tooltip_text(tr("Conversation Menu")).build();
        header.pack_end(&menu_button);
        header.pack_end(&details_button);
        // The video button sits in a slot of its own, which the narrow layout hides: its own visibility is the call's.
        let video_slot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        video_slot.append(&video);
        if conversation.kind != ConversationType::NoteToSelf && conversation.kind != ConversationType::Changelog {
            // Leave Call takes the video button's place, so the audio button stays where it was: pressed twice
            // quickly, the second press shows the call rather than hanging it up.
            header.pack_end(&video_slot);
            header.pack_end(&leave);
            header.pack_end(&audio);
        }
        self.add_actions();
        // A phone's width (360 to 450 points): the header keeps back, the title, the call button, details and the
        // menu, and Video Call moves into the menu. The panel opens over the conversation there too.
        if let Some(details) = self.details.get() {
            let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 450sp").expect("a valid condition"));
            narrow.add_setter(details.split(), "collapsed", Some(&true.to_value()));
            narrow.add_setter(&video_slot, "visible", Some(&false.to_value()));
            narrow.connect_apply(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.set_narrow(true)
            ));
            narrow.connect_unapply(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.set_narrow(false)
            ));
            details.widget().add_breakpoint(narrow);
        }

        // The timeline.
        // The model holds each row's plan (`message::Row`); its widget is built the first time a list item binds it,
        // so only rows that come into view are ever built, and kept while the row shows the same. Each list item holds
        // a box that the row's widget is moved into when bound: the widgets are the app's, so a widget is taken from
        // its last box before it goes into another.
        // Each item takes the keyboard's focus and is named for a screen reader by its row's label (author, time,
        // text, reactions, state); the arrow keys move between them, Tab through the focused one's buttons and on.
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                item.set_activatable(false);
                item.set_focusable(true);
                item.set_child(Some(&gtk::Box::new(gtk::Orientation::Vertical, 0)));
            }
        });
        let weak = Rc::downgrade(self);
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            let (Some(container), Some(row), Some(this)) = (item.child().and_downcast::<gtk::Box>(), item.item().and_downcast::<RowObject>(), weak.upgrade()) else { return };
            item.set_focusable(message::takes_focus(&row));
            let widget = message::widget(&this, &row);
            if let Some(previous) = widget.parent().and_downcast::<gtk::Box>() {
                previous.remove(&widget);
            }
            container.append(&widget);
            let mut state = this.state.borrow_mut();
            if let Some(info) = state.info.get(&widget) {
                item.set_accessible_label(&info.spoken());
            }
            state.bound.insert(widget, item.downgrade());
        });
        let weak = Rc::downgrade(self);
        factory.connect_unbind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
            // What the item shows: the row's widget, or the old one a row waiting to be made again still shows.
            let Some(container) = item.child().and_downcast::<gtk::Box>() else { return };
            let this = weak.upgrade();
            while let Some(child) = container.first_child() {
                if let Some(this) = &this {
                    let mut state = this.state.borrow_mut();
                    if state.bound.get(&child).and_then(|bound| bound.upgrade()).is_none_or(|bound| bound == *item) {
                        state.bound.remove(&child);
                    }
                }
                container.remove(&child);
            }
        });
        self.timeline.set_factory(Some(&factory));
        self.timeline.set_tab_behavior(gtk::ListTabBehavior::Item);
        // The Menu key, Shift+F10 and Enter open the focused message's menu (Enter only on the message itself, so a
        // focused button or link in it keeps its own).
        crate::menus::list_keys(&self.timeline);
        let enter = gtk::EventControllerKey::new();
        enter.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| {
                let item_focused = this.timeline.focus_child().is_some_and(|item| item.has_focus());
                if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) && modifiers.is_empty() && item_focused && crate::menus::open_focused(&this.timeline) {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        // Before the item's own Enter binding, which takes the key though the items do not activate.
        enter.set_propagation_phase(gtk::PropagationPhase::Capture);
        self.timeline.add_controller(enter);
        self.timeline.set_model(Some(&gtk::NoSelection::new(Some(self.rows_model.clone()))));
        // Each row as tall as it likes to be at the list's width, not as short as it could be: a box's minimum height
        // for a width counts on its children taking all the width there is, while a bubble aligned to its side is laid
        // out at its natural width, where its text wraps into more lines than the minimum allowed for, and it would
        // draw over the next row (`ShrinkBin::aligned`).
        self.timeline.set_vscroll_policy(gtk::ScrollablePolicy::Natural);
        let clamp = adw::ClampScrollable::builder().maximum_size(900).tightening_threshold(600).vscroll_policy(gtk::ScrollablePolicy::Natural).child(&self.timeline).build();
        self.scrolled.set_child(Some(&clamp));
        // Translators: what a screen reader says for a conversation's list of messages.
        self.timeline.update_property(&[gtk::accessible::Property::Label(tr("Messages"))]);
        self.follow_style();
        // Stuck to the foot while the person is there: the list growing (new messages, pictures loading) keeps the
        // newest in view; scrolling up lets go.
        let adjustment = self.scrolled.vadjustment();
        adjustment.connect_value_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |adjustment| {
                // Back near the foot follows it again; only a move up the person made lets go, so the list
                // settling its rows' heights under the foot (one's own picture, sent and drawn) does not.
                let below = adjustment.upper() - adjustment.value() - adjustment.page_size();
                let up = adjustment.value() < this.scrolled_to.replace(adjustment.value());
                let by_hand = this.handled.get().is_some_and(|at| at.elapsed() < std::time::Duration::from_millis(1500));
                if below <= 40.0 {
                    this.stuck.set(true);
                } else if up && by_hand {
                    this.stuck.set(false);
                }
                this.show_jump(below);
                this.schedule_seen();
            }
        ));
        // The person's hand on the timeline: a wheel or touchpad, a press (the scroll bar, a touch drag), a key.
        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES | gtk::EventControllerScrollFlags::KINETIC);
        scroll.set_propagation_phase(gtk::PropagationPhase::Capture);
        scroll.connect_scroll(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, _| {
                this.handled.set(Some(std::time::Instant::now()));
                this.wheeled.set(Some(std::time::Instant::now()));
                glib::Propagation::Proceed
            }
        ));
        scroll.connect_decelerate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _, _| {
                this.handled.set(Some(std::time::Instant::now()));
                this.wheeled.set(Some(std::time::Instant::now()));
            }
        ));
        self.scrolled.add_controller(scroll);
        let press = gtk::GestureClick::builder().button(0).propagation_phase(gtk::PropagationPhase::Capture).build();
        press.connect_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _, _, _| this.handled.set(Some(std::time::Instant::now()))
        ));
        press.connect_update(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.handled.set(Some(std::time::Instant::now()))
        ));
        self.scrolled.add_controller(press);
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, _, _| {
                this.handled.set(Some(std::time::Instant::now()));
                glib::Propagation::Proceed
            }
        ));
        self.scrolled.add_controller(keys);
        adjustment.connect_page_size_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |adjustment| {
                if this.stuck.get() && !this.holds_still() {
                    adjustment.set_value(adjustment.upper() - adjustment.page_size());
                }
                this.schedule_seen();
            }
        ));
        adjustment.connect_upper_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |adjustment| {
                if this.stuck.get() && this.state.borrow().keep_from_bottom.is_none() && !this.holds_still() {
                    adjustment.set_value(adjustment.upper() - adjustment.page_size());
                }
            }
        ));
        self.scrolled.connect_edge_reached(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, edge| {
                if edge == gtk::PositionType::Top {
                    this.load_older();
                }
            }
        ));

        // The composer.
        // Translators: the button that stops replying to or editing a message, with its key.
        let close_context = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text(tr("Cancel (Escape)")).css_classes(["flat", "circular"]).build();
        close_context.update_property(&[gtk::accessible::Property::Label(tr("Cancel Reply or Edit"))]);
        close_context.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.clear_context()
        ));
        // The bars above the composer take their height from the timeline as they show and go: while the person reads
        // further up, what they read stays where it is (a list view keeps its anchor otherwise, and the messages
        // moved by the bar's height).
        for bar in [&self.context_bar, &self.staged_bar] {
            bar.connect_visible_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.hold_view(this.rows_on_screen())
            ));
        }
        self.context_bar.append(&gtk::Image::from_icon_name("mail-reply-sender-symbolic"));
        self.context_bar.append(&self.context_label);
        self.context_bar.append(&close_context);
        self.build_staged_bar();

        // A dim hint in the empty composer, as a text view has none of its own.
        let placeholder = gtk::Label::builder()
            // Translators: the placeholder of the field a message is typed in: {name} is the conversation's name
            // (Message Alice).
            .label(fill(tr("Message {name}"), &[("name", &self.conversation.borrow().display_name)]))
            .xalign(0.0)
            .ellipsize(gtk::pango::EllipsizeMode::End)
            .margin_start(8)
            .can_target(false)
            .css_classes(["dim-label"])
            .build();
        self.composer.buffer().connect_changed(glib::clone!(
            #[weak]
            placeholder,
            move |buffer| placeholder.set_visible(buffer.char_count() == 0)
        ));
        // The placeholder is a label drawn over the text view, so the text view is named for screen readers itself.
        self.composer.update_property(&[gtk::accessible::Property::Label(&fill(tr("Message {name}"), &[("name", &self.conversation.borrow().display_name)]))]);
        let _ = self.composer_hint.set(placeholder.clone());
        let composer_scroll = gtk::ScrolledWindow::builder()
            .child(&self.composer)
            .hexpand(true)
            .propagate_natural_height(true)
            .max_content_height(160)
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vscrollbar_policy(gtk::PolicyType::External)
            .build();
        // One line to begin with, growing with the text up to its most: a scrollbar's own height would make the empty
        // composer taller, so it shows only once the text outgrows the box.
        let adjustment = composer_scroll.vadjustment();
        adjustment.connect_changed(glib::clone!(
            #[weak]
            composer_scroll,
            move |adjustment| {
                let policy = if adjustment.upper() > adjustment.page_size() + 1.0 { gtk::PolicyType::Automatic } else { gtk::PolicyType::External };
                if composer_scroll.vscrollbar_policy() != policy {
                    composer_scroll.set_vscrollbar_policy(policy);
                }
            }
        ));
        // Add: a file (Ctrl+O goes straight to the chooser), a poll, or the message scheduled (Send Later, also by a
        // right click on Send).
        let attach_menu = gio::Menu::new();
        // Translators: the menu of the Add button beside the message field.
        attach_menu.append(Some(tr("File…")), Some("conversation.attach-file"));
        attach_menu.append(Some(tr("Poll…")), Some("conversation.new-poll"));
        attach_menu.append(Some(tr("Schedule Message…")), Some("conversation.schedule"));
        let attach = gtk::MenuButton::builder().icon_name("list-add-symbolic").tooltip_text(tr("Add")).menu_model(&attach_menu).css_classes(["flat", "circular"]).valign(gtk::Align::End).build();
        let emoji_chooser = gtk::EmojiChooser::new();
        emoji_chooser.connect_emoji_picked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, emoji| this.composer.buffer().insert_at_cursor(emoji)
        ));
        let emoji = gtk::MenuButton::builder().icon_name("face-smile-symbolic").tooltip_text(tr("Insert Emoji")).popover(&emoji_chooser).css_classes(["flat", "circular"]).valign(gtk::Align::End).build();
        let send = self.send_button.clone();
        // Nothing to send, nothing to press: the button wakes with the first character, or a pasted file.
        self.update_send_button();
        self.composer.buffer().connect_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.update_send_button()
        ));
        send.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.submit()
        ));
        // Send Later, by a right click (or long press) on Send: Talk sends it at the time chosen.
        let (weak, send_weak) = (Rc::downgrade(self), send.downgrade());
        crate::menus::attach(&send, false, move |at| {
            if let (Some(this), Some(send)) = (weak.upgrade(), send_weak.upgrade()) {
                this.send_later_menu(&send, at);
            }
        });
        let composer_row = gtk::Box::builder().spacing(6).css_classes(["composer"]).margin_start(12).margin_end(12).margin_bottom(12).margin_top(6).build();
        composer_row.append(&attach);
        // Over the scrolled window, not in it, so the text view keeps scrolling to its cursor.
        let composer_overlay = gtk::Overlay::builder().child(&composer_scroll).hexpand(true).build();
        composer_overlay.add_overlay(&placeholder);
        composer_row.append(&composer_overlay);
        composer_row.append(&emoji);
        composer_row.append(&send);
        self.mention_list.set_selection_mode(gtk::SelectionMode::Single);
        self.mentions.set_child(Some(&self.mention_list));
        self.mentions.set_parent(&composer_row);
        self.mention_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, row| this.insert_mention(&row.widget_name())
        ));

        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| this.on_key(key, modifiers)
        ));
        self.composer.add_controller(keys);
        // Ctrl+V and the context menu's Paste: a file or a picture on the clipboard waits in the bar above the
        // composer; text is the text view's to paste, as it always was.
        self.composer.connect_paste_clipboard(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |composer| {
                if this.paste(&composer.clipboard()) {
                    composer.stop_signal_emission_by_name("paste-clipboard");
                }
            }
        ));
        self.composer.buffer().connect_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.save_draft();
                this.update_mentions();
                this.typed();
            }
        ));

        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        self.build_pin_bar();
        column.append(&self.build_find_bar());
        column.append(self.call_bar.widget());
        column.append(self.breakout_banner.widget());
        self.breakout_banner.update(&self.conversation.borrow());
        column.append(&self.pin_banner);
        let timeline_overlay = gtk::Overlay::builder().child(&self.scrolled).vexpand(true).build();
        // The jump button sits at the lower end of the messages' column, inside its inset, with the number of unread
        // messages below on it; it fades in and out.
        let jump = gtk::Overlay::builder().child(&self.jump_down).build();
        jump.add_overlay(&self.jump_badge);
        self.jump_revealer.set_child(Some(&jump));
        self.jump_revealer.connect_child_revealed_notify(|revealer| {
            if !revealer.reveals_child() {
                revealer.set_visible(false);
            }
        });
        timeline_overlay.add_overlay(&self.jump_revealer);
        // Tells the view the column's width on each layout, while the jump button is hidden too.
        let probe = gtk::Box::builder().can_target(false).build();
        timeline_overlay.add_overlay(&probe);
        timeline_overlay.connect_get_child_position(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            None,
            move |overlay, child| {
                let column = this.timeline.compute_bounds(overlay)?;
                if child != this.jump_revealer.upcast_ref::<gtk::Widget>() {
                    this.follow_width(column.width() as i32);
                    return Some(gdk::Rectangle::new(0, 0, 0, 0));
                }
                let (_, natural) = child.preferred_size();
                let (width, height) = (natural.width(), natural.height());
                let inset = crate::message::INSET;
                let x = (column.x() + column.width()) as i32 - inset - width;
                let y = overlay.height() - inset - height;
                Some(gdk::Rectangle::new(x.max(0), y.max(0), width, height))
            }
        ));
        self.jump_down.update_property(&[gtk::accessible::Property::Label(tr("Jump to the Newest"))]);
        self.jump_down.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.jump_to_foot()
        ));
        column.append(&timeline_overlay);
        let bottom = adw::Clamp::builder().maximum_size(900).tightening_threshold(600).build();
        let bottom_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        bottom_box.append(&self.context_bar);
        bottom_box.append(&self.staged_bar);
        bottom_box.append(&composer_row);
        bottom.set_child(Some(&bottom_box));
        column.append(&bottom);
        let read_only = gtk::Label::builder().label(tr("This conversation is read-only.")).css_classes(["dim-label"]).margin_bottom(12).build();
        column.append(&read_only);
        let _ = self.composer_area.set((bottom, read_only));
        self.show_composer(conversation.can_chat());
        self.root.add_top_bar(&header);
        self.root.set_content(Some(&column));
        self.pins_from(&conversation);

        // Dropped on the conversation (ROADMAP.md, "Drag and drop"): files are sent; a link, or text, goes into the
        // composer, never as a file; a picture dragged as image data (no file) is sent as a picture. Text dropped on
        // the composer itself is GTK's text view's to insert where it lands.
        let formats = gdk::ContentFormatsBuilder::new().add_type(gdk::FileList::static_type()).add_type(gdk::Texture::static_type()).add_type(glib::Type::STRING).build();
        let drop = gtk::DropTargetAsync::new(Some(formats), gdk::DragAction::COPY);
        // A file, picture or message dragged out of this timeline and let go over it again is not sent again: the
        // app's own drags carry their type, and are only taken by another conversation's row.
        drop.connect_accept(|_, drop| {
            let formats = drop.formats();
            !formats.contain_mime_type(crate::message::PASSED_MIME) && (formats.contains_type(gdk::FileList::static_type()) || formats.contains_type(gdk::Texture::static_type()) || formats.contains_type(glib::Type::STRING))
        });
        drop.connect_drop(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            false,
            move |_, drop, _, _| {
                let (this, drop) = (this.clone(), drop.clone());
                glib::spawn_future_local(async move {
                    let taken = match read_drop(&drop).await {
                        Some(value) => this.take_drop(&value),
                        None => false,
                    };
                    drop.finish(if taken { gdk::DragAction::COPY } else { gdk::DragAction::empty() });
                });
                true
            }
        ));
        self.root.add_controller(drop);
    }

    fn add_actions(self: &Rc<Self>) {
        let group = gio::SimpleActionGroup::new();
        let unread = gio::SimpleAction::new("mark-unread", None);
        unread.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                if let Some(window) = this.window.upgrade() {
                    window.mark_unread_here(&this.token);
                }
            }
        ));
        group.add_action(&unread);
        // A stateful action: the menu shows it as a check item, and its state follows the conversation
        // (`update_conversation`), so the menu needs no rebuilding. The window changes the list and this view at
        // once (`Window::set_favorite`).
        let favorite = gio::SimpleAction::new_stateful("favorite", None, &self.conversation.borrow().is_favorite.to_variant());
        // Shown at once, here and in the list (held over lists asked for before it), and put back if refused.
        favorite.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |action, _| {
                let make = !action.state().and_then(|state| state.get::<bool>()).unwrap_or(false);
                if let Some(window) = this.window.upgrade() {
                    window.set_favorite(&this.token, make);
                }
            }
        ));
        group.add_action(&favorite);
        let _ = self.favorite.set(favorite);
        let archived = self.conversation.borrow().is_archived;
        let [archive, unarchive] = [("archive", true), ("unarchive", false)].map(|(name, archive)| {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(archived != archive);
            action.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _| {
                    if let Some(window) = this.window.upgrade() {
                        window.set_archived(&this.token, archive, false);
                    }
                }
            ));
            group.add_action(&action);
            action
        });
        let _ = self.archiving.set((archive, unarchive));
        // Video Call from the menu, where the narrow layout puts it; enabled only there (`update_video_menu`).
        let video_call = gio::SimpleAction::new("video-call", None);
        video_call.set_enabled(false);
        video_call.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.start_call(true)
        ));
        group.add_action(&video_call);
        let _ = self.video_action.set(video_call);
        let details = gio::SimpleAction::new("details", None);
        details.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                if let Some(details) = this.details.get() {
                    details.show();
                }
            }
        ));
        group.add_action(&details);
        let attach_file = gio::SimpleAction::new("attach-file", None);
        attach_file.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.choose_file()
        ));
        group.add_action(&attach_file);
        let search = gio::SimpleAction::new("search", None);
        search.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.show_search()
        ));
        group.add_action(&search);
        let new_poll = gio::SimpleAction::new("new-poll", None);
        new_poll.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                let root = this.root.root().map(|root| root.upcast::<gtk::Widget>());
                crate::poll_dialog::create(this.session.client.clone(), this.token.clone(), root, || {});
            }
        ));
        group.add_action(&new_poll);
        let schedule = gio::SimpleAction::new("schedule", None);
        schedule.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.send_later_menu(&this.send_button, None)
        ));
        group.add_action(&schedule);
        let _ = self.schedule_action.set(schedule);
        let scheduled = gio::SimpleAction::new("scheduled", None);
        scheduled.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.show_scheduled()
        ));
        group.add_action(&scheduled);
        let threads = gio::SimpleAction::new("threads", None);
        threads.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                crate::thread_dialog::show(&this);
            }
        ));
        group.add_action(&threads);
        let breakout_rooms = gio::SimpleAction::new("breakout-rooms", None);
        breakout_rooms.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                let Some(window) = this.window.upgrade() else { return };
                let root = this.root.root().map(|root| root.upcast::<gtk::Widget>());
                crate::breakout_rooms::show(&window, &this.session, &this.conversation.borrow(), root.as_ref());
            }
        ));
        group.add_action(&breakout_rooms);
        self.root.insert_action_group("conversation", Some(&group));
    }

    fn on_update(self: &Rc<Self>, update: Update) {
        match update {
            Update::Snapshot(snapshot) => self.render(snapshot),
            Update::Preview { id, state } => {
                self.state.borrow_mut().previews.insert(id, state.clone());
                let slot = self.state.borrow().preview_slots.get(&id).and_then(|weak| weak.upgrade());
                if let (Some(slot), Some(PreviewState::Ready(preview))) = (slot, state) {
                    message::fill_preview(self, &slot, &preview);
                }
            }
            Update::Problem(text) => self.toast(&text),
            Update::Done(text) => self.toast(text),
            Update::Progress { reference_id, done, total } => {
                let bar = self.state.borrow().progress_bars.get(&reference_id).and_then(|weak| weak.upgrade());
                if let (Some(bar), true) = (bar, total > 0) {
                    bar.set_fraction(done as f64 / total as f64);
                    bar.set_visible(true);
                }
            }
            Update::Gone => self.gone(),
            Update::SignedOut => {
                if let Some(window) = self.window.upgrade() {
                    window.signed_out_by_server();
                }
            }
            Update::Typing { session, typing } => {
                if typing {
                    self.typing.borrow_mut().insert(session, std::time::Instant::now());
                } else {
                    self.typing.borrow_mut().remove(&session);
                }
                self.show_typing();
            }
            Update::MarkedUnread { marker, conversation } => self.marked_unread(marker, conversation.map(|conversation| *conversation)),
            Update::MarkUnreadFailed => self.take_back_unread(false),
            Update::Revealed { id, found } => self.revealed(id, found),
            Update::TakenBack { text, reply_to } => self.edit_taken_back(&text, reply_to),
            Update::EditFailed { id, text, reason } => self.edit_refused(id, &text, &reason),
            Update::Read { marker } => {
                let mut read = self.read.get();
                read.confirmed(marker);
                self.read.set(read);
                self.update_jump_badge();
                if let Some(window) = self.window.upgrade() {
                    // What is left unread below the marker, as the timeline has it, and the newest message it
                    // holds, one's own too: the list's count follows this until the server's catches up.
                    let (left, newest) = {
                        let state = self.state.borrow();
                        let messages = || message::held_messages(&state.items);
                        let left = vox_core::timeline::count_unread(messages(), read.seen(), self.own_user());
                        (left, messages().map(|message| message.id).max().unwrap_or(0))
                    };
                    window.conversation_read(&self.token, crate::window::ReadMark { marker: read.seen(), left: left as u32, newest });
                }
            }
        }
    }

    fn render(self: &Rc<Self>, snapshot: Snapshot) {
        let keep = self.state.borrow().keep_from_bottom;
        let place = if snapshot.filled_gap { self.state.borrow_mut().place.take() } else { None };
        // Where the rows on screen are before the change, to keep them there (`hold_view`), unless the view goes
        // somewhere of its own (below).
        let on_screen = self.rows_on_screen();
        {
            let mut state = self.state.borrow_mut();
            if snapshot.filled_gap {
                state.filling_gap = false;
            }
            state.items = snapshot.items;
            state.last_common_read = snapshot.last_common_read;
            state.has_older = snapshot.has_older;
            state.loading_older = false;
        }
        self.name_reply();
        self.follow_pins();
        self.follow_settings();
        self.tell_thread_watchers();
        // The list's row shows what this timeline already has, a pin's notice too, not what the last list fetch had.
        let newest = message::held_messages(&self.state.borrow().items).max_by_key(|message| message.id).cloned();
        if let (Some(newest), Some(window)) = (newest, self.window.upgrade()) {
            window.timeline_newest(&self.token, &newest);
        }
        let rows = self.redraw();
        // A message gone to (a search hit, a pinned message, a quote) is scrolled to once it is shown.
        let jump = self.state.borrow().jump.as_ref().map(|(id, _)| *id);
        let jumped = jump.is_some();
        if jump.is_some_and(|id| self.scroll_to_message(id)) {
            self.state.borrow_mut().jump = None;
        }
        if let Some(place) = place {
            self.keep_place(place);
        }
        // Stay at the foot when reading the newest; keep the place when older messages came in above (the row that
        // was first stays in view).
        let anchor = keep.and(self.state.borrow_mut().anchor.take());
        let anchor = anchor.filter(|anchor| rows.contains(anchor));
        // Opened with unread messages: the first time the "New messages" line is there, it is scrolled to, unless the
        // person has scrolled already; what is below it is not read until it is seen.
        let (unread_from, scrolled_to_line) = self.unread.get();
        let line = (!scrolled_to_line && self.stuck.get()).then(|| message::new_messages_position(self, &rows)).flatten().map(|position| rows[position].clone());
        if line.is_some() {
            self.unread.set((unread_from, true));
            self.stuck.set(false);
            self.placing_line.set(true);
        }
        // A change while the person reads further up (a reaction, a picture deleted from a run, a thread opened in
        // place, an edit): what they read stays where it is on screen.
        let goes_elsewhere = place.is_some() || anchor.is_some() || line.is_some() || keep.is_some() || jumped || self.placing_line.get();
        if !goes_elsewhere {
            self.hold_view(on_screen);
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move || {
                if let Some(place) = place {
                    // Again once laid out, the new rows' heights known.
                    this.keep_place(place);
                // Rows are found where they are now: another snapshot may have changed the list since (the cached
                // messages a conversation opens with, then the server's).
                } else if let Some(position) = anchor.and_then(|anchor| this.position_of(&anchor)) {
                    this.scroll_rows(position);
                    this.state.borrow_mut().keep_from_bottom = None;
                } else if let Some(position) = line.and_then(|line| this.position_of(&line)) {
                    // Two steps: the line into view (at the view's foot, as a list scrolls), then, once it is laid
                    // out, to the view's top. Only what shows after the second is read.
                    this.scroll_rows(position);
                    // From the frame after the next: that one lays the first step out.
                    let weak = Rc::downgrade(&this);
                    this.timeline.add_tick_callback(move |_, _| {
                        if let Some(this) = weak.upgrade() {
                            this.line_to_top(10);
                        }
                        glib::ControlFlow::Break
                    });
                } else if this.stuck.get() && !this.holds_still() {
                    // The list as it is now: another snapshot may have changed it since.
                    let count = this.rows_model.n_items();
                    if count > 0 {
                        this.scroll_rows(count - 1);
                    }
                }
                this.schedule_seen();
            }
        ));
    }

    /// The rows on screen, from the top of the view down, with where their tops are in it: what `hold_view` keeps
    /// in place. Read before a change, from the layout as it was.
    fn rows_on_screen(&self) -> Vec<(RowObject, f32)> {
        let height = self.scrolled.height() as f32;
        let state = self.state.borrow();
        let mut rows: Vec<(RowObject, f32)> = state
            .bound
            .iter()
            .filter_map(|(widget, item)| {
                if !widget.is_drawable() {
                    return None;
                }
                let bounds = widget.compute_bounds(&self.scrolled)?;
                let row = item.upgrade()?.item().and_downcast::<RowObject>()?;
                (bounds.y() + bounds.height() > 0.0 && bounds.y() < height).then_some((row, bounds.y()))
            })
            .collect();
        rows.sort_by(|first, second| first.1.total_cmp(&second.1));
        rows.truncate(4);
        rows
    }

    /// Keeps what the person reads where it is while the rows or the view change under it: over the next frames, the
    /// first of `rows` still shown is put back where it was by scrolling as far as it moved. Not at the foot, which
    /// the view follows, nor while the person scrolls; a newer hold replaces this one.
    fn hold_view(self: &Rc<Self>, rows: Vec<(RowObject, f32)>) {
        let generation = self.hold_generation.get() + 1;
        self.hold_generation.set(generation);
        if rows.is_empty() || self.stuck.get() {
            return;
        }
        let weak = Rc::downgrade(self);
        let frames = std::cell::Cell::new(6);
        self.timeline.add_tick_callback(move |_, _| {
            let Some(this) = weak.upgrade() else { return glib::ControlFlow::Break };
            let scrolling = this.wheeled.get().is_some_and(|at| at.elapsed() < Duration::from_millis(500));
            if this.hold_generation.get() != generation || this.stuck.get() || scrolling {
                return glib::ControlFlow::Break;
            }
            let moved = rows.iter().find_map(|(row, top)| {
                let widget = message::built(row).filter(|widget| widget.is_drawable())?;
                this.position_of(row)?;
                Some(widget.compute_bounds(&this.scrolled)?.y() - top)
            });
            if let Some(moved) = moved.filter(|moved| moved.abs() >= 0.5) {
                let adjustment = this.scrolled.vadjustment();
                adjustment.set_value(adjustment.value() + f64::from(moved));
            }
            frames.set(frames.get() - 1);
            if frames.get() == 0 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
        });
    }

    /// Where a row is in the list now.
    fn position_of(&self, row: &RowObject) -> Option<u32> {
        (0..self.rows_model.n_items()).find(|index| self.rows_model.item(*index).and_downcast::<RowObject>().as_ref() == Some(row))
    }

    /// Lays the timeline out again and changes its list only where rows changed (`vox_core::timeline::splices`), so
    /// the rows that stay keep their items: the keyboard's focus, a screen reader's place and an open menu with them.
    /// A focused row that had to be made again (its message changed) gives the focus to its new self.
    fn redraw(self: &Rc<Self>) -> Vec<RowObject> {
        let focused = self.focused_row();
        let mut rows = message::layout(self);
        let old: Vec<RowObject> = (0..self.rows_model.n_items()).filter_map(|index| self.rows_model.item(index).and_downcast::<RowObject>()).collect();
        self.adopt_rows(&old, &mut rows);
        for splice in vox_core::timeline::splices(&old, &rows) {
            self.rows_model.splice(splice.position as u32, splice.removed as u32, &rows[splice.added]);
        }
        self.remake_in_place();
        {
            // What is no longer shown is forgotten.
            let shown: std::collections::HashSet<&RowObject> = rows.iter().collect();
            let built: std::collections::HashSet<gtk::Widget> = rows.iter().filter_map(message::built).collect();
            let mut state = self.state.borrow_mut();
            state.rows.retain(|_, (_, row)| shown.contains(row));
            state.info.retain(|widget, _| built.contains(widget));
        }
        self.update_states();
        if let Some((row, key)) = focused {
            if !rows.contains(&row) {
                let replacement = self.state.borrow().rows.get(&key).map(|(_, row)| row.clone());
                if let Some(position) = replacement.and_then(|replacement| rows.iter().position(|row| *row == replacement)) {
                    self.timeline.scroll_to(position as u32, gtk::ListScrollFlags::FOCUS, None);
                }
            }
        }
        rows
    }

    /// Where the list would drop rows and put new ones in their place, the dropped rows take over the new ones, one
    /// for one in order (`message::adopt`), so their items stay and the list keeps its place. The row cache follows:
    /// the new rows' keys name the rows that took them over, and the keys the old rows had are forgotten.
    fn adopt_rows(&self, old: &[RowObject], rows: &mut [RowObject]) {
        for (old_at, new_at) in vox_core::timeline::replacements(old, rows) {
            let (old_row, new_row) = (old[old_at].clone(), rows[new_at].clone());
            if !message::adopt(self, &old_row, &new_row) {
                continue;
            }
            let mut state = self.state.borrow_mut();
            let taken: Vec<(String, u64)> = state.rows.iter().filter(|(_, (_, row))| *row == new_row).map(|(key, (fingerprint, _))| (key.clone(), *fingerprint)).collect();
            state.rows.retain(|_, (_, row)| *row != old_row);
            for (key, fingerprint) in taken {
                state.rows.insert(key, (fingerprint, old_row.clone()));
            }
            rows[new_at] = old_row;
        }
    }

    /// The row with the keyboard's focus, and its key in the row cache.
    fn focused_row(&self) -> Option<(RowObject, String)> {
        let focus = self.timeline.root()?.focus()?;
        if !focus.is_ancestor(&self.timeline) {
            return None;
        }
        let widget = self.timeline.focus_child()?.first_child()?.first_child()?;
        let state = self.state.borrow();
        state.rows.iter().find(|(_, (_, row))| message::built(row).as_ref() == Some(&widget)).map(|(key, (_, row))| (row.clone(), key.clone()))
    }

    /// One's own messages' marks, sent or read by everyone, as the server last said; a row whose mark changed has its
    /// item's label changed with it.
    fn update_states(&self) {
        let state = self.state.borrow();
        let read = state.last_common_read;
        for (widget, info) in &state.info {
            let Some((id, image)) = &info.status else { continue };
            let Some(image) = image.upgrade() else { continue };
            let before = image.icon_name();
            message::set_status(&image, read.is_some_and(|read| *id <= read));
            if image.icon_name() != before {
                if let Some(item) = state.bound.get(widget).and_then(|item| item.upgrade()) {
                    item.set_accessible_label(&info.spoken());
                }
            }
        }
    }

    /// The raised hands in this conversation's call changed: the details' people list numbers them.
    pub fn show_call_hands(&self) {
        if let Some(details) = self.details.get() {
            details.show_call_hands();
        }
    }

    /// The style turned light or dark: the details panel's pictures are loaded again in it.
    pub fn restyle_details(&self) {
        if let Some(details) = self.details.get() {
            details.restyle();
        }
    }

    /// The style or the accent changed: every row is made again, for its colours and avatars.
    fn restyle(self: &Rc<Self>) {
        self.follow_style();
        self.state.borrow_mut().rows.clear();
        self.redraw();
    }

    /// The timeline's `dark` class, for the colours CSS takes from the style (links in bubbles).
    fn follow_style(&self) {
        if adw::StyleManager::default().is_dark() {
            self.timeline.add_css_class("dark");
        } else {
            self.timeline.remove_css_class("dark");
        }
    }

    /// A look at what is on screen, once the main loop is free (scrolling asks many times a frame).
    fn schedule_seen(self: &Rc<Self>) {
        if self.seen_due.replace(true) {
            return;
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move || {
                this.seen_due.set(false);
                this.check_seen();
            }
        ));
    }

    /// What the person sees moves the read marker (PRINCIPLES.md, 2): only while the window is in front and the
    /// conversation shows, and only as far as the newest message on screen (all of them at the foot). The marker goes
    /// to the server half a second after it settles, so scrolling sends one, not one per row.
    fn check_seen(self: &Rc<Self>) {
        let looking = self.timeline.is_mapped() && self.root.root().and_downcast::<gtk::Window>().is_some_and(|window| window.is_active() && window.is_visible());
        if looking {
            let newest = self.newest_on_screen();
            let mut read = self.read.get();
            if read.see(newest) {
                self.read.set(read);
            }
        }
        self.update_jump_badge();
        self.fill_gaps();
        if self.read.get().to_send().is_some() && !self.read_due.replace(true) {
            glib::timeout_add_local_once(Duration::from_millis(500), glib::clone!(
                #[weak(rename_to = this)]
                self,
                move || {
                    this.read_due.set(false);
                    if let Some(up_to) = this.read.get().to_send() {
                        this.send(Command::MarkRead { up_to });
                    }
                }
            ));
        }
    }

    /// The newest message on screen: the newest of all at the foot, else that of the lowest row whose foot shows (or
    /// that fills the view).
    fn newest_on_screen(&self) -> i64 {
        let state = self.state.borrow();
        if self.stuck.get() {
            return message::held_messages(&state.items).map(|message| message.id).max().unwrap_or(0);
        }
        let height = self.scrolled.height() as f32;
        state
            .bound
            .keys()
            .filter_map(|widget| {
                let info = state.info.get(widget).filter(|info| info.newest > 0)?;
                // Rows kept bound outside the view are not drawn, and keep the place they last had.
                if !widget.is_drawable() {
                    return None;
                }
                let bounds = widget.compute_bounds(&self.scrolled)?;
                let (top, bottom) = (bounds.y(), bounds.y() + bounds.height());
                let foot_shows = bottom > 8.0 && bottom <= height + 2.0;
                let fills = top < height && bottom > 0.0 && bounds.height() >= height;
                (foot_shows || fills).then_some(info.newest)
            })
            .max()
            .unwrap_or(0)
    }

    /// A gap in view (or nearly) is filled from the side the person reads from: from below when it is in the upper half
    /// of the view (scrolling up into it), the newer run's place kept; from above otherwise. One page at a time; the
    /// next look after it lands asks for the next.
    fn fill_gaps(&self) {
        let mut state = self.state.borrow_mut();
        if state.filling_gap {
            return;
        }
        let height = self.scrolled.height() as f32;
        let in_view = state.bound.keys().find_map(|widget| {
            let gap = state.info.get(widget)?.gap?;
            if !widget.is_drawable() {
                return None;
            }
            let bounds = widget.compute_bounds(&self.scrolled)?;
            let (top, bottom) = (bounds.y(), bounds.y() + bounds.height());
            // Half a view ahead, so the page is there before the person reaches it.
            (bottom > -height / 2.0 && top < height * 1.5).then_some((gap, (top + bottom) / 2.0 < height / 2.0))
        });
        let Some((gap, from_below)) = in_view else { return };
        let edge = if from_below { GapEdge::Newer } else { GapEdge::Older };
        // What the person reads stays where it is as the page comes in on the gap's other side.
        let adjustment = self.scrolled.vadjustment();
        state.place = Some(if from_below { Place::FromBottom(adjustment.upper() - adjustment.value()) } else { Place::FromTop(adjustment.value()) });
        state.filling_gap = true;
        drop(state);
        self.send(Command::FillGap { gap, edge });
    }

    fn keep_place(&self, place: Place) {
        let adjustment = self.scrolled.vadjustment();
        let value = match place {
            Place::FromTop(value) => value,
            Place::FromBottom(below) => adjustment.upper() - below,
        };
        adjustment.set_value(value.clamp(0.0, (adjustment.upper() - adjustment.page_size()).max(0.0)));
    }

    /// The jump button's count: messages from others below what the person has seen.
    fn update_jump_badge(&self) {
        let seen = self.read.get().seen();
        let count = {
            let state = self.state.borrow();
            vox_core::timeline::count_unread(message::held_messages(&state.items), seen, self.own_user())
        };
        self.jump_badge.set_visible(count > 0);
        self.jump_badge.set_label(&if count > 99 { "99+".to_string() } else { count.to_string() });
        let name = match count {
            // Translators: what a screen reader says for the button that scrolls down to the newest message, with how
            // many are unread.
            0 => tr("Jump to the Newest").to_string(),
            count => fill(tr_n("Jump to the Newest, {count} unread message", "Jump to the Newest, {count} unread messages", count as u64), &[("count", &count)]),
        };
        self.jump_down.update_property(&[gtk::accessible::Property::Label(&name)]);
    }

    /// Shows the jump button while the foot is further below than the button is tall, so it never covers the newest
    /// message: at the foot, or nearly, it is not there.
    fn show_jump(&self, below: f64) {
        let show = below > 64.0;
        if show == self.jump_revealer.reveals_child() {
            return;
        }
        if show {
            self.jump_revealer.set_visible(true);
        }
        self.jump_revealer.set_reveal_child(show);
    }

    /// Scrolls a row into view. With the keyboard elsewhere, the row also becomes the one Tab comes back to, so it
    /// lands where the person is looking and not on the oldest message loaded; a person reading the list with the
    /// keyboard keeps their place.
    fn scroll_rows(&self, position: u32) {
        // A place found before another snapshot shortened the list.
        if position >= self.rows_model.n_items() {
            return;
        }
        let within = self.timeline.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN);
        let flags = if within { gtk::ListScrollFlags::NONE } else { gtk::ListScrollFlags::FOCUS };
        self.timeline.scroll_to(position, flags, None);
    }

    /// Puts the "New Messages" line at the top of the view, once the list has laid it out (it is on screen after
    /// `scroll_rows`, at the view's foot): the unread messages under it fill the view, from the first. Tries again
    /// on the next frames while it is not laid out yet; the person scrolling first wins.
    fn line_to_top(self: &Rc<Self>, tries: u32) {
        let weak = Rc::downgrade(self);
        self.timeline.add_tick_callback(move |_, _| {
            let Some(this) = weak.upgrade() else { return glib::ControlFlow::Break };
            let adjustment = this.scrolled.vadjustment();
            let line = this.cached_row("new-messages", 1);
            let bounds = line.as_ref().and_then(message::built).filter(|line| line.is_drawable()).and_then(|line| line.compute_bounds(&this.scrolled));
            // In view, where the first step put it; scrolled out of view since, the person moved first.
            let height = this.scrolled.height() as f32;
            match bounds.filter(|bounds| bounds.y() >= 0.0 && bounds.y() < height) {
                Some(bounds) => {
                    adjustment.set_value(adjustment.value() + f64::from(bounds.y()));
                    // Placed: older messages load as they would, if the line is the view's top.
                    this.placing_line.set(false);
                    if adjustment.value() <= 0.0 {
                        this.load_older();
                    }
                }
                None if tries > 1 => this.line_to_top(tries - 1),
                None => this.placing_line.set(false),
            }
            glib::ControlFlow::Break
        });
    }

    /// Whether the timeline holds still rather than follow its foot: while a menu (or the emoji chooser) is open on a
    /// row, as following would move the menu under the pointer between two clicks. It goes to the foot once the menu
    /// closes, if it is still to follow it.
    fn holds_still(self: &Rc<Self>) -> bool {
        let Some(popover) = open_popover(self.timeline.upcast_ref()) else { return false };
        if !self.foot_waits.replace(true) {
            let weak = Rc::downgrade(self);
            popover.connect_closed(move |_| {
                let weak = weak.clone();
                glib::idle_add_local_once(move || {
                    let Some(this) = weak.upgrade() else { return };
                    this.foot_waits.set(false);
                    if this.stuck.get() && !this.holds_still() {
                        let adjustment = this.scrolled.vadjustment();
                        adjustment.set_value(adjustment.upper() - adjustment.page_size());
                    }
                });
            });
        }
        true
    }

    /// Back to the newest: everything on the way counts as seen.
    fn jump_to_foot(&self) {
        self.stuck.set(true);
        let count = self.rows_model.n_items();
        if count > 0 {
            self.scroll_rows(count - 1);
        }
        let adjustment = self.scrolled.vadjustment();
        adjustment.set_value(adjustment.upper() - adjustment.page_size());
    }

    /// The timeline's column width, as it is laid out: narrower than a small tablet, the hover toolbars give their room
    /// to the bubbles.
    fn follow_width(self: &Rc<Self>, width: i32) {
        let narrow = width < 520;
        if narrow == self.narrow.get() {
            return;
        }
        self.narrow.set(narrow);
        // Not while the window is being laid out.
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move || {
                let narrow = this.narrow.get();
                for info in this.state.borrow().info.values() {
                    if let Some(actions) = info.actions.as_ref().and_then(|actions| actions.upgrade()) {
                        actions.set_visible(!narrow);
                    }
                }
            }
        ));
    }

    pub fn is_narrow(&self) -> bool {
        self.narrow.get()
    }

    /// Who is typing, shown in the timeline's last row (`message::layout`).
    pub fn typing_label(&self) -> &gtk::Label {
        &self.typing_label
    }

    /// What the view keeps of a row: its label, newest message, state mark and toolbar.
    pub fn describe_row(&self, widget: &impl IsA<gtk::Widget>, info: RowInfo) {
        self.state.borrow_mut().info.insert(widget.as_ref().clone(), info);
    }

    fn load_older(self: &Rc<Self>) {
        // The view passes its top on its way to the "New Messages" line as a conversation opens: older messages
        // loaded then would take the view back to the top, the row first before them kept in view.
        if self.placing_line.get() {
            return;
        }
        let mut state = self.state.borrow_mut();
        if state.loading_older || !state.has_older || state.items.is_empty() {
            return;
        }
        state.loading_older = true;
        let adjustment = self.scrolled.vadjustment();
        state.keep_from_bottom = Some(adjustment.upper() - adjustment.value());
        state.anchor = self.rows_model.item(0).and_downcast::<RowObject>();
        drop(state);
        self.send(Command::LoadOlder);
    }

    // The composer.

    fn on_key(self: &Rc<Self>, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        if self.mentions.is_visible() {
            match key {
                gdk::Key::Escape => {
                    self.mentions.popdown();
                    return glib::Propagation::Stop;
                }
                gdk::Key::Tab | gdk::Key::Return | gdk::Key::KP_Enter => {
                    let row = self.mention_list.selected_row().or_else(|| self.mention_list.row_at_index(0));
                    if let Some(row) = row {
                        self.insert_mention(&row.widget_name());
                        return glib::Propagation::Stop;
                    }
                }
                gdk::Key::Down | gdk::Key::Up => {
                    let rows = self.mention_list.observe_children().n_items() as i32;
                    let current = self.mention_list.selected_row().map(|row| row.index()).unwrap_or(-1);
                    let next = if key == gdk::Key::Down { (current + 1).min(rows - 1) } else { (current - 1).max(0) };
                    if let Some(row) = self.mention_list.row_at_index(next) {
                        self.mention_list.select_row(Some(&row));
                    }
                    return glib::Propagation::Stop;
                }
                _ => {}
            }
        }
        match key {
            gdk::Key::Return | gdk::Key::KP_Enter if !modifiers.contains(gdk::ModifierType::SHIFT_MASK) => {
                self.submit();
                glib::Propagation::Stop
            }
            gdk::Key::Up if self.composer_text().is_empty() => {
                // As the menu's Edit has it: mentions as `@id`, never the raw `{mention-user1}` placeholders.
                if let Some(message) = self.last_own_message() {
                    self.start_edit(message.id, &crate::message::editable_text(&message));
                }
                glib::Propagation::Stop
            }
            gdk::Key::Escape if !self.staged.borrow().is_empty() => {
                self.clear_staged();
                glib::Propagation::Stop
            }
            gdk::Key::Escape if self.state.borrow().reply_to.is_some() || self.state.borrow().editing.is_some() => {
                self.clear_context();
                glib::Propagation::Stop
            }
            _ => glib::Propagation::Proceed,
        }
    }

    fn composer_text(&self) -> String {
        let buffer = self.composer.buffer();
        buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
    }

    fn submit(self: &Rc<Self>) {
        // Pasted files go first, then the text, as its own message. Not while editing: an edit is a message's text.
        let files_sent = self.state.borrow().editing.is_none() && self.send_staged();
        let text = self.composer_text().trim().to_string();
        if text.is_empty() {
            if files_sent {
                self.jump_to_foot();
            }
            return;
        }
        let (reply_to, editing) = {
            let state = self.state.borrow();
            (state.reply_to.as_ref().map(|(id, _)| *id), state.editing)
        };
        if let Some(id) = editing {
            self.send(Command::Edit { id, text });
        } else {
            self.send(Command::SendText { text, reply_to });
        }
        // A reply into a thread open in place waits under it (`Entry::ThreadPending`): the view stays there.
        let into_open_thread = reply_to.is_some_and(|id| self.in_open_thread(id));
        self.composer.buffer().set_text("");
        self.clear_context();
        self.save_draft();
        self.send_typing(false);
        // An edit stays where its message is, so the person sees it change.
        if !into_open_thread && editing.is_none() {
            self.jump_to_foot();
        }
    }

    /// Whether message `id` starts or is in a thread shown open in place.
    fn in_open_thread(&self, id: i64) -> bool {
        self.state.borrow().items.iter().any(|item| matches!(item, Item::Thread(thread) if thread.open && (thread.root == id || thread.held.iter().any(|message| message.id == id))))
    }

    /// The messages this account scheduled here, each to change or cancel.
    fn show_scheduled(self: &Rc<Self>) {
        crate::scheduled_dialog::show(self);
    }

    fn send_later_menu(self: &Rc<Self>, send: &gtk::Button, at: Option<(f64, f64)>) {
        if self.composer_text().trim().is_empty() {
            return;
        }
        let now = vox_core::now_seconds();
        let tomorrow_nine = glib::DateTime::now_local()
            .ok()
            .and_then(|time| time.add_days(1).ok())
            .and_then(|time| glib::DateTime::from_local(time.year(), time.month(), time.day_of_month(), 9, 0, 0.0).ok())
            .map(|time| time.to_unix())
            .unwrap_or(now + 86_400);
        let menu = gio::Menu::new();
        // Translators: the menu of the send button that schedules a message: in an hour, or tomorrow morning at 9
        // o'clock.
        for (label, when) in [(tr("Send in an Hour"), now + 3600), (tr("Send Tomorrow at 9:00"), tomorrow_nine)] {
            menu.append_item(&crate::menus::item(label, "later.send", Some(&when.to_variant())));
        }
        let actions = gio::SimpleActionGroup::new();
        let schedule = gio::SimpleAction::new("send", Some(glib::VariantTy::INT64));
        let weak = Rc::downgrade(self);
        schedule.connect_activate(move |_, parameter| {
            if let (Some(this), Some(when)) = (weak.upgrade(), parameter.and_then(|parameter| parameter.get::<i64>())) {
                this.schedule(when);
            }
        });
        actions.add_action(&schedule);
        let popover = crate::menus::popover(send, &menu, "later", &actions);
        crate::menus::show(&popover, at);
    }

    fn schedule(self: &Rc<Self>, at: i64) {
        let text = self.composer_text().trim().to_string();
        let reply_to = self.state.borrow().reply_to.as_ref().map(|(id, _)| *id);
        let message = vox_core::talk_api::scheduled::NewScheduledMessage { message: text, send_at: at, reply_to, ..Default::default() };
        let client = self.session.client.clone();
        let token = self.token.clone();
        tasks::run(async move { client.schedule_message(&token, &message).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| match result {
                Ok(_) => {
                    this.composer.buffer().set_text("");
                    this.clear_context();
                    this.save_draft();
                    this.toast(&fill(tr("Scheduled for {when}"), &[("when", &crate::util::date_and_time(at))]));
                }
                // The text stays in the composer, so nothing typed is lost.
                Err(error) => this.toast(&error.to_string()),
            }
        ));
    }

    pub fn start_reply(self: &Rc<Self>, message: &Message) {
        let text = vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters);
        let label = vox_core::drafts::reply_label(&message.actor_display_name, &text);
        // Translators: above the message field while replying: {name} is the author and the start of the message
        // replied to (Alice: see you).
        self.context_label.set_label(&fill(tr("Replying to {name}"), &[("name", &label)]));
        self.state.borrow_mut().reply_to = Some((message.id, label));
        self.state.borrow_mut().editing = None;
        self.context_bar.set_visible(true);
        self.composer.grab_focus();
        self.save_draft();
    }

    /// Whether the composer is free for a pending message taken back: nothing typed, pasted, or being edited there.
    pub fn composer_is_free(&self) -> bool {
        self.composer_text().trim().is_empty() && self.staged.borrow().is_empty() && self.state.borrow().editing.is_none()
    }

    /// Edit on a pending or failed message: its text in the composer, replying to what it replied to, to send again.
    fn edit_taken_back(self: &Rc<Self>, text: &str, reply_to: Option<i64>) {
        if !self.composer_is_free() {
            // Typed into meanwhile: what was typed stays, and the taken-back text goes on after it, so nothing is lost.
            let buffer = self.composer.buffer();
            buffer.insert(&mut buffer.end_iter(), &format!("\n{text}"));
            self.composer.grab_focus();
            return;
        }
        self.clear_context();
        if let Some(id) = reply_to {
            let message = self.state.borrow().items.iter().find_map(|item| match item {
                Item::Message(message) if message.id == id => Some((**message).clone()),
                _ => None,
            });
            match message {
                Some(message) => self.start_reply(&message),
                None => {
                    self.context_label.set_label(tr("Replying to an earlier message"));
                    self.state.borrow_mut().reply_to = Some((id, String::new()));
                    self.context_bar.set_visible(true);
                }
            }
        }
        self.composer.buffer().set_text(text);
        self.composer.grab_focus();
    }

    /// An edit the server refused: back in the composer to try again where the composer is free; where the person
    /// typed something else meanwhile, that stays, and the edit's text is a toast's Copy Text away.
    fn edit_refused(self: &Rc<Self>, id: i64, text: &str, reason: &str) {
        if self.composer_is_free() {
            self.start_edit(id, text);
            self.toast(reason);
            return;
        }
        let Some(window) = self.window.upgrade() else { return };
        // Translators: a toast when the server refused an edit; Copy Text keeps what was typed. {reason} is why.
        let toast = adw::Toast::builder().title(fill(tr("The edit was not saved: {reason}"), &[("reason", &reason)])).button_label(tr("Copy Text")).timeout(10).build();
        let (composer, text) = (self.composer.downgrade(), text.to_string());
        toast.connect_button_clicked(move |_| {
            if let Some(composer) = composer.upgrade() {
                composer.clipboard().set_text(&text);
            }
        });
        window.add_toast(toast);
    }

    pub fn start_edit(self: &Rc<Self>, id: i64, text: &str) {
        self.state.borrow_mut().editing = Some(id);
        self.state.borrow_mut().reply_to = None;
        // Translators: above the message field while editing a message.
        self.context_label.set_label(tr("Editing message"));
        self.context_bar.set_visible(true);
        self.composer.buffer().set_text(text);
        self.composer.grab_focus();
    }

    fn clear_context(&self) {
        let was_editing = self.state.borrow().editing.is_some();
        self.state.borrow_mut().reply_to = None;
        self.state.borrow_mut().editing = None;
        self.context_bar.set_visible(false);
        if was_editing {
            self.composer.buffer().set_text("");
        }
    }

    fn last_own_message(&self) -> Option<Message> {
        self.state.borrow().items.iter().rev().find_map(|item| match item {
            Item::Message(message) if message.actor_id == self.session.account.user_id && message.system_message.is_empty() && !message.is_deleted() => Some((**message).clone()),
            _ => None,
        })
    }

    /// A reply restored from a draft without its name: named once the message it answers is among those loaded.
    fn name_reply(&self) {
        let Some(id) = self.state.borrow().reply_to.as_ref().filter(|(_, label)| label.is_empty()).map(|(id, _)| *id) else { return };
        let found = self.state.borrow().items.iter().find_map(|item| match item {
            Item::Message(message) if message.id == id => Some(vox_core::drafts::reply_label(&message.actor_display_name, &vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters))),
            _ => None,
        });
        if let Some(label) = found {
            self.context_label.set_label(&fill(tr("Replying to {name}"), &[("name", &label)]));
            if let Some(reply) = self.state.borrow_mut().reply_to.as_mut() {
                reply.1 = label;
            }
            self.save_draft();
        }
    }

    fn restore_draft(self: &Rc<Self>) {
        if let Some(draft) = self.store.load(&self.session.account.key(), &self.token) {
            // The reply first: setting the text saves the draft, which would otherwise be kept without it.
            if let Some(reply_to) = draft.reply_to {
                // Named as the draft kept it; a draft kept without its name has it once the message it answers is
                // loaded (`name_reply`).
                let label = draft.reply_label.unwrap_or_default();
                self.context_label.set_label(&if label.is_empty() { tr("Replying to an earlier message").to_string() } else { fill(tr("Replying to {name}"), &[("name", &label)]) });
                self.state.borrow_mut().reply_to = Some((reply_to, label));
                self.context_bar.set_visible(true);
            }
            self.composer.buffer().set_text(&draft.text);
        }
    }

    fn save_draft(&self) {
        if self.state.try_borrow().map(|state| state.editing.is_some()).unwrap_or(true) {
            return;
        }
        let (reply_to, reply_label) = match &self.state.borrow().reply_to {
            Some((id, label)) => (Some(*id), (!label.is_empty()).then(|| label.clone())),
            None => (None, None),
        };
        self.store.save(&self.session.account.key(), &self.token, &Draft { text: self.composer_text(), reply_to, reply_label });
    }

    pub fn choose_file(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder().title(tr("Attach File")).build();
        let parent = self.root.root().and_downcast::<gtk::Window>();
        dialog.open_multiple(parent.as_ref(), None::<&gio::Cancellable>, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                let Ok(files) = result else { return };
                for index in 0..files.n_items() {
                    if let Some(path) = files.item(index).and_downcast::<gio::File>().and_then(|file| file.path()) {
                        this.send_file(path);
                    }
                }
            }
        ));
    }

    /// What was dropped on the conversation, or on its row in the sidebar: files sent, links and text into the
    /// composer, image data sent as a picture. Whether anything was taken.
    pub fn take_drop(self: &Rc<Self>, value: &glib::Value) -> bool {
        let brought = self.brought(value);
        let taken = !brought.files.is_empty() || !brought.text.is_empty();
        for (path, _) in brought.files {
            self.send_file(path);
        }
        for text in &brought.text {
            self.insert_into_composer(text);
        }
        if brought.failed {
            self.toast(tr("The dropped picture cannot be sent"));
        }
        taken
    }

    /// What a drop or a paste brings, the same for both: files (a picture given as image data written to a PNG of
    /// the app's own), and links or text for the composer.
    fn brought(&self, value: &glib::Value) -> Brought {
        let mut brought = Brought::default();
        if let Ok(files) = value.get::<gdk::FileList>() {
            for file in files.files() {
                match file.path() {
                    Some(path) => brought.files.push((path, false)),
                    // A web address (a browser's link) is a link, not a file.
                    None => brought.text.push(file.uri().to_string()),
                }
            }
        } else if let Ok(texture) = value.get::<gdk::Texture>() {
            match self.write_picture(&texture) {
                Some(path) => brought.files.push((path, true)),
                None => brought.failed = true,
            }
        } else if let Ok(text) = value.get::<String>() {
            let text = text.trim();
            if !text.is_empty() {
                brought.text.push(text.to_string());
            }
        }
        brought
    }

    /// A picture given as image data, written as `Picture.png` into a folder of its own (mode 0700) in the outgoing
    /// folder, where it waits to be sent.
    fn write_picture(&self, texture: &gdk::Texture) -> Option<std::path::PathBuf> {
        use std::os::unix::fs::DirBuilderExt;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
        let folder = self.store.outgoing_folder().join(format!("picture-{stamp:x}"));
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&folder).ok()?;
        let path = folder.join("Picture.png");
        texture.save_to_png(&path).ok()?;
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).ok()?;
        Some(path)
    }

    /// A paste into the composer (Ctrl+V, or Paste in its menu): files copied in Files, and a picture as image data
    /// (a screenshot, an image copied in a browser) where the clipboard holds no text, are read and wait in the bar
    /// above the composer. `false` leaves the paste to the text view.
    fn paste(self: &Rc<Self>, clipboard: &gdk::Clipboard) -> bool {
        let formats = clipboard.formats();
        let types = formats.clone().union_deserialize_types();
        if types.contains_type(gdk::FileList::static_type()) {
            clipboard.read_value_async(gdk::FileList::static_type(), glib::Priority::DEFAULT, gio::Cancellable::NONE, glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |result| match result {
                    Ok(value) => this.stage(this.brought(&value)),
                    Err(_) => this.toast(tr("The copied files cannot be read")),
                }
            ));
            return true;
        }
        // Files' own list of copied files, where nothing else names them as a file list.
        if formats.contain_mime_type(GNOME_COPIED_FILES) {
            let clipboard = clipboard.clone();
            glib::spawn_future_local(glib::clone!(
                #[weak(rename_to = this)]
                self,
                async move {
                    let files = copied_files(&clipboard).await;
                    let value = gdk::FileList::from_array(&files).to_value();
                    this.stage(this.brought(&value));
                }
            ));
            return true;
        }
        if types.contains_type(gdk::Texture::static_type()) && !types.contains_type(glib::Type::STRING) {
            clipboard.read_texture_async(gio::Cancellable::NONE, glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |result| match result {
                    Ok(Some(texture)) => this.stage(this.brought(&texture.to_value())),
                    _ => this.toast(tr("The copied picture cannot be read")),
                }
            ));
            return true;
        }
        false
    }

    /// Pasted files and pictures wait in the bar above the composer, for Send (or Enter) or Cancel (or Escape);
    /// links and text go into the composer.
    fn stage(self: &Rc<Self>, brought: Brought) {
        for text in &brought.text {
            self.insert_into_composer(text);
        }
        if brought.failed {
            self.toast(tr("The pasted picture cannot be attached"));
        }
        if brought.files.is_empty() {
            return;
        }
        self.staged.borrow_mut().extend(brought.files);
        self.show_staged();
        self.composer.grab_focus();
    }

    /// The bar for pasted files: a thumbnail (a picture's, else its type's icon), the name or how many, and Cancel
    /// and Send.
    fn build_staged_bar(self: &Rc<Self>) {
        // Translators: the bar of files chosen to send, before they go.
        let cancel = gtk::Button::builder().label(tr("Cancel")).tooltip_text(tr("Cancel (Escape)")).valign(gtk::Align::Center).build();
        let send = gtk::Button::builder().label(tr("Send")).tooltip_text(tr("Send (Enter)")).css_classes(["suggested-action"]).valign(gtk::Align::Center).build();
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.clear_staged();
                this.composer.grab_focus();
            }
        ));
        send.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.send_staged();
                this.composer.grab_focus();
            }
        ));
        self.staged_bar.append(&self.staged_icon);
        self.staged_bar.append(&self.staged_label);
        self.staged_bar.append(&cancel);
        self.staged_bar.append(&send);
    }

    fn show_staged(self: &Rc<Self>) {
        let (first, count) = {
            let staged = self.staged.borrow();
            (staged.first().map(|(path, _)| path.clone()), staged.len())
        };
        self.update_send_button();
        let Some(first) = first else {
            self.staged_bar.set_visible(false);
            return;
        };
        let name = first.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_default();
        // Translators: how many files are chosen to send (only shown for 2 or more).
        self.staged_label.set_label(&if count == 1 { name } else { fill(tr_n("{count} file", "{count} files", count as u64), &[("count", &count)]) });
        let (content_type, _) = gio::content_type_guess(Some(&first), None);
        self.staged_icon.set_from_gicon(&gio::content_type_get_icon(&content_type));
        self.staged_icon.set_pixel_size(32);
        self.staged_bar.set_visible(true);
        if gio::content_type_is_a(&content_type, "image/*") {
            let path = first.clone();
            tasks::run(async move { tokio::task::spawn_blocking(move || crate::heif::decode_file(&path, 96)).await.ok().flatten() }, glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |decoded| {
                    // Still the first waiting, and a picture this system reads.
                    let current = this.staged.borrow().first().is_some_and(|(path, _)| *path == first);
                    if let (true, Some(decoded)) = (current, decoded) {
                        this.staged_icon.set_paintable(Some(&crate::heif::texture(decoded)));
                        this.staged_icon.set_pixel_size(48);
                    }
                }
            ));
        }
    }

    /// Sends what waits in the bar, in the order it was pasted. Whether there was anything.
    fn send_staged(self: &Rc<Self>) -> bool {
        let staged = self.staged.take();
        if staged.is_empty() {
            return false;
        }
        for (path, _) in staged {
            self.send_file(path);
        }
        self.show_staged();
        true
    }

    /// Drops what waits in the bar, deleting the pictures the app wrote for it.
    fn clear_staged(&self) {
        for (path, written) in self.staged.take() {
            if written {
                let _ = std::fs::remove_file(&path);
                if let Some(folder) = path.parent() {
                    let _ = std::fs::remove_dir(folder);
                }
            }
        }
        self.staged_bar.set_visible(false);
        self.update_send_button();
    }

    /// Send is pressable, and suggested, with text to send or a pasted file waiting; flat otherwise. Schedule
    /// Message… needs text.
    fn update_send_button(&self) {
        let has_text = self.composer_text().trim().chars().next().is_some();
        let has_files = self.staged.try_borrow().map(|staged| !staged.is_empty()).unwrap_or(true);
        let ready = has_text || has_files;
        self.send_button.set_sensitive(ready);
        if ready {
            self.send_button.remove_css_class("flat");
            self.send_button.add_css_class("suggested-action");
        } else {
            self.send_button.remove_css_class("suggested-action");
            self.send_button.add_css_class("flat");
        }
        if let Some(schedule) = self.schedule_action.get() {
            schedule.set_enabled(has_text);
        }
    }

    /// Text put into the composer at its cursor, with a space before it when it would run on from a word.
    fn insert_into_composer(&self, text: &str) {
        let buffer = self.composer.buffer();
        let cursor = buffer.iter_at_mark(&buffer.get_insert());
        let mut before = cursor;
        let joins = before.backward_char() && !before.char().is_whitespace();
        buffer.insert_at_cursor(&if joins { format!(" {text}") } else { text.to_string() });
        self.composer.grab_focus();
    }

    /// Sends a file (chosen, dropped or pasted), and brings the view to the foot where it waits, as sending text does.
    fn send_file(self: &Rc<Self>, path: std::path::PathBuf) {
        let reply_to = self.state.borrow().reply_to.as_ref().map(|(id, _)| *id);
        let into_open_thread = reply_to.is_some_and(|id| self.in_open_thread(id));
        self.send(Command::SendFile { path, reply_to });
        self.clear_context();
        if !into_open_thread {
            self.jump_to_foot();
        }
    }

    // Mentions: `@` and a few letters ask the server who matches.

    fn mention_query(&self) -> Option<(String, gtk::TextIter)> {
        let buffer = self.composer.buffer();
        let cursor = buffer.iter_at_mark(&buffer.get_insert());
        let mut start = cursor;
        let mut word = String::new();
        loop {
            if !start.backward_char() {
                break;
            }
            let character = start.char();
            if character == '@' {
                let before = { let mut previous = start; previous.backward_char().then(|| previous.char()) };
                if before.is_none_or(char::is_whitespace) {
                    return Some((word.chars().rev().collect(), start));
                }
                return None;
            }
            if character.is_whitespace() || word.len() > 30 {
                return None;
            }
            word.push(character);
        }
        None
    }

    fn update_mentions(self: &Rc<Self>) {
        let Some((query, _)) = self.mention_query() else {
            self.mentions.popdown();
            return;
        };
        let generation = {
            let mut state = self.state.borrow_mut();
            state.mention_generation += 1;
            state.mention_generation
        };
        let client = self.session.client.clone();
        let token = self.token.clone();
        tasks::run(async move { client.mention_suggestions(&token, &query, 8).await.unwrap_or_default() }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |suggestions: Vec<MentionSuggestion>| {
                if this.state.borrow().mention_generation != generation {
                    return;
                }
                while let Some(child) = this.mention_list.first_child() {
                    this.mention_list.remove(&child);
                }
                if suggestions.is_empty() {
                    this.mentions.popdown();
                    return;
                }
                for suggestion in suggestions {
                    let row_box = gtk::Box::builder().spacing(8).margin_top(4).margin_bottom(4).build();
                    row_box.append(&adw::Avatar::new(24, Some(&suggestion.label), true));
                    row_box.append(&gtk::Label::new(Some(&suggestion.label)));
                    if let Some(details) = &suggestion.details {
                        row_box.append(&gtk::Label::builder().label(details).css_classes(["dim-label"]).build());
                    }
                    let row = gtk::ListBoxRow::builder().child(&row_box).build();
                    row.set_widget_name(&suggestion.mention_text());
                    this.mention_list.append(&row);
                }
                this.mentions.popup();
            }
        ));
    }

    fn insert_mention(self: &Rc<Self>, text: &str) {
        let Some((_, mut start)) = self.mention_query() else { return };
        let buffer = self.composer.buffer();
        let mut cursor = buffer.iter_at_mark(&buffer.get_insert());
        buffer.delete(&mut start, &mut cursor);
        buffer.insert(&mut start, &format!("{text} "));
        self.mentions.popdown();
    }

    /// The open conversation changed on the server (the list's refresh): its name, status, call and pin.
    pub fn update_conversation(self: &Rc<Self>, conversation: Conversation) {
        self.title.set_title(&conversation.display_name);
        if conversation.display_name != self.conversation.borrow().display_name {
            let hint = fill(tr("Message {name}"), &[("name", &conversation.display_name)]);
            if let Some(label) = self.composer_hint.get() {
                label.set_label(&hint);
            }
            self.composer.update_property(&[gtk::accessible::Property::Label(&hint)]);
        }
        // A group's participants are fetched again when someone joined or left (a system message says so), or, at
        // a refresh while the window is in use, when the count is older than a few minutes, for who is online.
        let newest = conversation.last_message.as_ref().map_or(0, |message| message.id);
        let membership = newest > self.membership_seen.get() && conversation.last_message.as_ref().is_some_and(|message| MEMBERSHIP_CHANGES.contains(&message.system_message.as_str()));
        self.membership_seen.set(self.membership_seen.get().max(newest));
        let stale = self.participants.borrow().as_ref().is_none_or(|(_, fetched)| fetched.elapsed() >= PARTICIPANTS_FRESH);
        let looking = self.root.root().and_downcast::<gtk::Window>().is_some_and(|window| window.is_active());
        self.pins_from(&conversation);
        self.breakout_banner.update(&conversation);
        if let Some(details) = self.details.get() {
            details.update(&conversation);
        }
        if let Some(favorite) = self.favorite.get() {
            favorite.set_state(&conversation.is_favorite.to_variant());
        }
        if let Some((archive, unarchive)) = self.archiving.get() {
            archive.set_enabled(!conversation.is_archived);
            unarchive.set_enabled(conversation.is_archived);
        }
        let participant_line = has_participant_line(&conversation);
        self.show_composer(conversation.can_chat());
        *self.conversation.borrow_mut() = conversation;
        self.show_subtitle();
        if participant_line && (membership || (stale && looking)) {
            self.load_participants();
        }
        self.update_call_buttons();
    }

    /// The composer while the account can write here; else a dim line in its place. It follows a change made from
    /// another client (made read-only, the chat permission taken) as the conversation's update brings it.
    fn show_composer(&self, can_chat: bool) {
        let Some((composer, read_only)) = self.composer_area.get() else { return };
        if composer.is_visible() && !can_chat {
            self.mentions.popdown();
            // Nothing typed is lost: the draft stays, and shows again once the account can write.
            self.save_draft();
        }
        composer.set_visible(can_chat);
        read_only.set_visible(!can_chat);
    }

    /// A system message that changed the conversation's settings (made read-only, renamed, the lobby) or its call
    /// (started, ended) came into the timeline: the conversation is fetched at once, and its header, composer, details,
    /// call bar and row follow it. The list would bring it only with its next refresh, as Client Push says nothing of
    /// such changes.
    fn follow_settings(self: &Rc<Self>) {
        let newest = message::held_messages(&self.state.borrow().items)
            .filter(|message| changes_conversation(&message.system_message))
            .map(|message| message.id)
            .max()
            .unwrap_or(0);
        if newest <= self.settings_seen.get() {
            return;
        }
        self.settings_seen.set(newest);
        let (client, token) = (self.session.client.clone(), self.token.clone());
        tasks::run(async move { client.conversation(&token).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if let (Ok(conversation), Some(window)) = (result, this.window.upgrade()) {
                    window.apply_conversation(conversation);
                }
            }
        ));
    }

    /// The header's subtitle (DESIGN.md, "The main window"): in a one-to-one the other person's status, its message
    /// and when they are back; in a group how many people and how many online, from the participants last fetched;
    /// "In a call" first while this client is in the conversation's call. The description is the details panel's.
    fn show_subtitle(&self) {
        let in_call = self.window.upgrade().is_some_and(|window| window.in_call(&self.token));
        let conversation = self.conversation.borrow();
        let one_to_one = conversation.kind == ConversationType::OneToOne;
        let line = if one_to_one {
            vox_core::user_status::presence_line(
                conversation.status.as_deref(),
                conversation.status_icon.as_deref(),
                conversation.status_message.as_deref(),
                conversation.status_clear_at,
                vox_core::now_seconds(),
                crate::util::back_at,
            )
        } else if has_participant_line(&conversation) {
            self.participants.borrow().as_ref().map(|(line, _)| line.clone()).unwrap_or_default()
        } else {
            String::new()
        };
        self.title.set_subtitle(&vox_core::conversations::header_subtitle(in_call, one_to_one, &line));
    }

    /// Fetches the participants for the header's count (one request; the details panel shares what it fetches).
    fn load_participants(self: &Rc<Self>) {
        let (client, token) = (self.session.client.clone(), self.token.clone());
        tasks::run(async move { client.participants(&token, true).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if let Ok(participants) = result {
                    this.participants_known(&participants);
                }
            }
        ));
    }

    /// The participants as just fetched (here, or by the details panel): the header's count and the details panel's
    /// follow them.
    pub fn participants_known(&self, participants: &[vox_core::talk_api::participants::Participant]) {
        let summary = vox_core::participants::summary(participants);
        if let Some(details) = self.details.get() {
            details.show_participant_summary(&summary);
        }
        *self.participants.borrow_mut() = Some((summary, std::time::Instant::now()));
        self.show_subtitle();
    }

    /// Every time shown drawn again, in the desktop's clock format as it is now.
    pub fn redraw_times(self: &Rc<Self>) {
        let snapshot = {
            let mut state = self.state.borrow_mut();
            state.rows.clear();
            Snapshot { items: state.items.clone(), has_older: state.has_older, last_common_read: state.last_common_read, filled_gap: false }
        };
        self.render(snapshot);
        self.show_subtitle();
    }

    fn set_narrow(&self, narrow: bool) {
        self.header_narrow.set(narrow);
        self.update_call_buttons();
    }

    /// Video Call in the menu while the layout is narrow, worded as the header's button would be.
    fn update_video_menu(&self, buttons: Buttons) {
        let kind = self.conversation.borrow().kind;
        let calls = kind != ConversationType::NoteToSelf && kind != ConversationType::Changelog;
        let (label, enabled) = match buttons {
            Buttons::Start { enabled } => (tr("Start Video Call"), enabled),
            Buttons::Join => (tr("Join Call with Video"), true),
            Buttons::Joining | Buttons::InCall => (tr("Start Video Call"), false),
        };
        let shown = calls && self.header_narrow.get() && !matches!(buttons, Buttons::Joining | Buttons::InCall);
        if let Some(action) = self.video_action.get() {
            action.set_enabled(shown && enabled);
        }
        self.video_menu.remove_all();
        if shown {
            let item = gio::MenuItem::new(Some(label), Some("conversation.video-call"));
            self.video_menu.append_item(&item);
        }
    }

    /// Takes what the conversation says of pins: the one the account hid, and a pin the view has not heard of (made
    /// while the view was closed, or before the list) has the list fetched. A conversation from before a pin or unpin
    /// seen here changes nothing: the chat's notices are newer.
    fn pins_from(self: &Rc<Self>, conversation: &Conversation) {
        if conversation.hidden_pinned_id != 0 {
            self.pin_hidden.set(conversation.hidden_pinned_id);
        }
        let known = match &*self.pins.borrow() {
            None => false,
            Some(pins) => conversation.last_pinned_id == 0 || pins.contains(conversation.last_pinned_id),
        };
        if !known {
            self.load_pins(conversation.last_pinned_id == 0);
        }
        self.show_pin();
    }

    /// Fetches the pins (or, with `none`, knows there are none without asking), then follows the notices that came
    /// meanwhile.
    fn load_pins(self: &Rc<Self>, none: bool) {
        if self.pins_loading.get() {
            return;
        }
        let since = self.newest_pin_notice().max(self.pins_seen.get());
        if none {
            *self.pins.borrow_mut() = Some(vox_core::pins::Pins::default());
            self.pins_seen.set(since);
            return;
        }
        self.pins_loading.set(true);
        let client = self.session.client.clone();
        let token = self.token.clone();
        tasks::run(async move { client.pinned_messages(&token, 10).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                this.pins_loading.set(false);
                // Not answered: the next refresh asks again.
                let Ok(messages) = result else { return };
                *this.pins.borrow_mut() = Some(vox_core::pins::Pins::new(messages));
                this.pins_seen.set(since);
                this.follow_pins();
                this.show_pin();
            }
        ));
    }

    /// The newest pin or unpin notice in the timeline.
    fn newest_pin_notice(&self) -> i64 {
        pin_notices(&self.state.borrow().items).into_iter().map(|message| message.id).max().unwrap_or(0)
    }

    /// Follows the pin and unpin notices newer than those followed, oldest first.
    fn follow_pins(self: &Rc<Self>) {
        let changed = {
            let mut pins = self.pins.borrow_mut();
            let Some(pins) = pins.as_mut() else { return };
            let state = self.state.borrow();
            let mut notices: Vec<&Message> = pin_notices(&state.items).into_iter().filter(|message| message.id > self.pins_seen.get()).collect();
            notices.sort_by_key(|message| message.id);
            let mut changed = false;
            for message in notices {
                changed |= pins.apply(message);
                self.pins_seen.set(message.id);
            }
            changed
        };
        if changed {
            self.show_pin();
        }
    }

    /// The bar for the newest pin that holds, unless the account hid it (`vox_core::pins::Pins::banner`).
    fn show_pin(self: &Rc<Self>) {
        let banner = self.pins.borrow().as_ref().and_then(|pins| pins.banner(self.pin_hidden.get(), vox_core::now_seconds()).cloned());
        let Some(message) = banner else {
            // Before the list is in, the bar stays as it is.
            if self.pins.borrow().is_some() {
                self.pin_banner.set_reveal_child(false);
                self.pinned_shown.set(0);
            }
            return;
        };
        self.pinned_shown.set(message.id);
        let text = vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters).replace('\n', " ");
        let author = if message.actor_display_name.is_empty() { tr("Guest") } else { message.actor_display_name.as_str() };
        self.pin_text.set_markup(&format!("<b>{}</b>  {}", glib::markup_escape_text(author), glib::markup_escape_text(&text)));
        self.pin_banner.set_reveal_child(true);
    }

    /// The pinned message's bar: a pin, its author and text in one line, and a small cross that hides it for oneself.
    fn build_pin_bar(self: &Rc<Self>) {
        let bar = gtk::Box::builder().spacing(10).css_classes(["pin-bar"]).build();
        bar.append(&gtk::Image::builder().icon_name("vox-pin-symbolic").css_classes(["accent"]).build());
        bar.append(&self.pin_text);
        // Translators: the banner of a pinned message at the top of a conversation.
        let hide = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text(tr("Hide Pinned Message")).css_classes(["flat", "circular"]).valign(gtk::Align::Center).build();
        hide.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.hide_pin()
        ));
        bar.append(&hide);
        let click = gtk::GestureClick::new();
        click.connect_released(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _, _, _| {
                if !this.reveal_message(this.pinned_shown.get(), None) {
                    this.toast(tr("The pinned message is older than those loaded"));
                }
            }
        ));
        bar.add_controller(click);
        bar.set_cursor_from_name(Some("pointer"));
        bar.set_tooltip_text(Some(tr("Go to the Pinned Message")));
        self.pin_banner.set_child(Some(&bar));
    }

    /// Hides the pin for this account: at once, put back with why if the server refuses.
    fn hide_pin(self: &Rc<Self>) {
        let id = self.pinned_shown.get();
        let before = self.pin_hidden.replace(id);
        self.show_pin();
        let client = self.session.client.clone();
        let token = self.token.clone();
        tasks::run(async move { client.hide_pinned_message(&token, id).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if let Err(error) = result {
                    this.pin_hidden.set(before);
                    this.show_pin();
                    this.toast(&fill(tr("Cannot hide the pinned message: {error}"), &[("error", &error)]));
                }
            }
        ));
    }

    /// The call buttons, from this client's own call first and the conversation as the list last said
    /// (`vox_core::calls::CallControls::buttons`). Called whenever either changes.
    /// The call bar's count taken again: this client's leave was answered, so the server no longer counts it.
    pub fn recount_call(&self) {
        let Some(window) = self.window.upgrade() else { return };
        let (has_call, can_start) = {
            let conversation = self.conversation.borrow();
            (conversation.has_call, conversation.can_start_call)
        };
        self.call_bar.recount(window.call_buttons(&self.token, has_call, can_start));
    }

    pub fn update_call_buttons(&self) {
        let Some(window) = self.window.upgrade() else { return };
        let (has_call, can_start) = {
            let conversation = self.conversation.borrow();
            (conversation.has_call, conversation.can_start_call)
        };
        let buttons = window.call_buttons(&self.token, has_call, can_start);
        let (audio, video) = (&self.call_button, &self.video_button);
        match buttons {
            Buttons::Start { enabled } => {
                audio.remove_css_class("suggested-action");
                audio.set_tooltip_text(Some(if enabled { tr("Start Audio Call") } else { tr("You cannot start a call here") }));
                video.set_tooltip_text(Some(if enabled { tr("Start Video Call") } else { tr("You cannot start a call here") }));
                audio.set_sensitive(enabled);
                video.set_sensitive(enabled);
            }
            Buttons::Join => {
                audio.add_css_class("suggested-action");
                audio.set_tooltip_text(Some(tr("Join Call")));
                video.set_tooltip_text(Some(tr("Join Call with Video")));
                audio.set_sensitive(true);
                video.set_sensitive(true);
            }
            Buttons::Joining | Buttons::InCall => {
                audio.remove_css_class("suggested-action");
                audio.set_tooltip_text(Some(if buttons == Buttons::Joining { tr("Show Call (Joining)") } else { tr("Show Call") }));
                audio.set_sensitive(true);
            }
        }
        let in_call = matches!(buttons, Buttons::Joining | Buttons::InCall);
        self.show_subtitle();
        video.set_visible(!in_call);
        self.leave_button.set_visible(in_call);
        self.update_video_menu(buttons);
        self.call_bar.update(buttons);
    }

    // Typing: told to everyone in the conversation, when the person's typing privacy is public.

    fn may_send_typing(&self) -> bool {
        !self.session.talk().chat.typing_privacy_private && self.store.settings().send_typing
    }

    fn typed(self: &Rc<Self>) {
        if self.composer_text().trim().is_empty() {
            self.send_typing(false);
            return;
        }
        self.own_typing.borrow_mut().0 = Some(std::time::Instant::now());
        if !self.own_typing.borrow().1 {
            self.send_typing(true);
        }
    }

    fn send_typing(&self, typing: bool) {
        if self.own_typing.borrow().1 == typing || !self.may_send_typing() {
            return;
        }
        self.own_typing.borrow_mut().1 = typing;
        let (own, others, hpb) = {
            let signaling = self.signaling.lock().expect("not poisoned");
            let own = signaling.own.clone();
            let others: Vec<String> = signaling.sessions.iter().map(|(session, _)| session.clone()).filter(|session| Some(session) != own.as_ref()).collect();
            (own, others, signaling.hpb.clone())
        };
        let (Some(own), false) = (own, others.is_empty()) else { return };
        let messages: Vec<_> = others.iter().map(|session| vox_core::talk_api::signaling::PeerMessage::typing(session, typing)).collect();
        let client = self.typing_client.clone();
        let token = self.token.clone();
        tasks::runtime().spawn(async move {
            match hpb {
                Some(sender) => {
                    for message in &messages {
                        let _ = sender.send(message).await;
                    }
                }
                None => {
                    let _ = client.send_signaling(&token, &own, &messages).await;
                }
            }
        });
    }

    /// Every two seconds: one's own typing stops after four quiet seconds, others' after fifteen without a word.
    fn tick_typing(&self) {
        let quiet = self.own_typing.borrow().0.is_some_and(|last| last.elapsed() > Duration::from_secs(4));
        if quiet {
            self.own_typing.borrow_mut().0 = None;
            self.send_typing(false);
        }
        let before = self.typing.borrow().len();
        self.typing.borrow_mut().retain(|_, since| since.elapsed() < Duration::from_secs(15));
        if self.typing.borrow().len() != before {
            self.show_typing();
        }
    }

    fn show_typing(&self) {
        let sessions = self.signaling.lock().expect("not poisoned").sessions.clone();
        let items = self.state.borrow().items.clone();
        let name_of = |user: &str| {
            items.iter().rev().find_map(|item| match item {
                Item::Message(message) if message.actor_id == user && !message.actor_display_name.is_empty() => Some(message.actor_display_name.clone()),
                _ => None,
            // Translators: a guest who types, without a name, in the line under the messages (A guest is typing…).
            }).unwrap_or_else(|| if user.is_empty() { tr("A guest").to_string() } else { user.to_string() })
        };
        let mut names: Vec<String> = self
            .typing
            .borrow()
            .keys()
            .map(|session| sessions.iter().find(|(known, _)| known == session).map(|(_, user)| name_of(user)).unwrap_or_else(|| tr("Someone").into()))
            .collect();
        names.sort();
        names.dedup();
        let text = match names.as_slice() {
            [] => String::new(),
            // Translators: the line under a conversation's messages while others type. {one} and {two} are names,
            // {count} how many more type.
            [one] => fill(tr("{one} is typing…"), &[("one", one)]),
            [one, two] => fill(tr("{one} and {two} are typing…"), &[("one", one), ("two", two)]),
            [one, ..] => fill(tr_n("{one} and {count} other are typing…", "{one} and {count} others are typing…", (names.len() - 1) as u64), &[("one", one), ("count", &(names.len() - 1))]),
        };
        self.typing_label.set_label(&text);
    }

    /// Search in the conversation (Nextcloud's unified search): a hit already loaded scrolls into view; an older one
    /// opens in Talk's web app.
    /// Find in the conversation (Ctrl+F): shows the find bar with its entry focused, or focuses it again.
    pub fn show_search(self: &Rc<Self>) {
        self.find_bar.set_search_mode(true);
        self.find_entry.grab_focus();
    }

    /// The find bar, as GNOME's apps have one: the term, "3 of 12", the previous and next hits, and a close button.
    /// Enter goes to the next (older) hit, Shift+Enter to the previous; Escape or the button closes it, and the
    /// composer has the focus again. The server finds the messages (Talk's message
    /// search); a hit that is loaded is scrolled to and highlighted, an older one opens in the browser.
    fn build_find_bar(self: &Rc<Self>) -> gtk::Widget {
        // Translators: the find bar in a conversation, with its keys.
        let previous = gtk::Button::builder().icon_name("go-up-symbolic").tooltip_text(tr("Previous Match (Shift+Enter)")).css_classes(["flat"]).build();
        let next = gtk::Button::builder().icon_name("go-down-symbolic").tooltip_text(tr("Next Match (Enter)")).css_classes(["flat"]).build();
        let row = gtk::Box::builder().spacing(6).build();
        row.append(&self.find_entry);
        row.append(&self.find_position);
        row.append(&previous);
        row.append(&next);
        let clamp = adw::Clamp::builder().maximum_size(560).child(&row).build();
        self.find_bar.set_child(Some(&clamp));
        self.find_bar.connect_entry(&self.find_entry);
        // GtkSearchBar's close button at its end, as GNOME's in-content search bars have; it has no tooltip of its own.
        self.find_bar.set_show_close_button(true);
        if let Some(close) = close_button(self.find_bar.upcast_ref()) {
            close.set_tooltip_text(Some(tr("Close (Escape)")));
        }
        // Closed by its button or by Escape, the bar gives the focus back to the composer.
        self.find_bar.connect_search_mode_enabled_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |bar| {
                if !bar.is_search_mode() {
                    this.composer.grab_focus();
                }
            }
        ));
        previous.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.step_find(-1)
        ));
        next.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.step_find(1)
        ));
        self.find_entry.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.step_find(1)
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| {
                if matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) && modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
                    this.step_find(-1);
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        self.find_entry.add_controller(keys);
        let generation = Rc::new(std::cell::Cell::new(0u64));
        self.find_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |entry| {
                let term = entry.text().trim().to_string();
                generation.set(generation.get() + 1);
                let mine = generation.get();
                *this.find_hits.borrow_mut() = (Vec::new(), 0);
                this.find_position.set_label("");
                if term.chars().count() < 2 {
                    return;
                }
                let (client, token, generation) = (this.session.client.clone(), this.token.clone(), generation.clone());
                tasks::run(
                    async move {
                        let query = vox_core::talk_api::search::MessageSearch { term: &term, conversation: Some(&token), person: None, limit: 50, cursor: None };
                        client.search_messages(&query).await
                    },
                    glib::clone!(
                        #[weak]
                        this,
                        move |result| {
                            if generation.get() != mine {
                                return;
                            }
                            let hits = result.map(|page| page.hits).unwrap_or_default();
                            if hits.is_empty() {
                                this.find_position.set_label(tr("No matches"));
                                return;
                            }
                            *this.find_hits.borrow_mut() = (hits, 0);
                            this.show_find_hit();
                        }
                    ),
                );
            }
        ));
        self.find_bar.clone().upcast()
    }

    /// Moves to the next (`1`, older) or previous (`-1`, newer) hit, wrapping round.
    fn step_find(self: &Rc<Self>, by: isize) {
        {
            let mut hits = self.find_hits.borrow_mut();
            let count = hits.0.len() as isize;
            if count == 0 {
                return;
            }
            hits.1 = (hits.1 as isize + by).rem_euclid(count) as usize;
        }
        self.show_find_hit();
    }

    fn show_find_hit(self: &Rc<Self>) {
        let (hit, at, count) = {
            let hits = self.find_hits.borrow();
            let Some(hit) = hits.0.get(hits.1).cloned() else { return };
            (hit, hits.1, hits.0.len())
        };
        self.find_position.set_label(&fill(tr("{position} of {count}"), &[("position", &(at + 1)), ("count", &count)]));
        if !self.reveal_message(hit.message_id, Some(hit.resource_url.clone())) {
            self.toast(tr("That message is older than those loaded: it opens in the browser"));
            crate::util::open_uri(&hit.resource_url);
        }
    }

    /// Goes to a message and highlights it (a search hit, a pinned message, a quote's original): at once when it is
    /// shown; else its thread is opened, or the messages around it are loaded (a run of their own, with a gap to the
    /// newest), and the timeline goes to it when they come. `fallback` is where it opens when the server cannot load
    /// around it (its link, for a search hit). `false` when it is not shown and cannot be loaded.
    pub fn reveal_message(self: &Rc<Self>, id: i64, fallback: Option<String>) -> bool {
        if self.scroll_to_message(id) {
            return true;
        }
        if !self.session.talk().has("chat-get-context") && !self.is_folded(id) {
            return false;
        }
        self.state.borrow_mut().jump = Some((id, fallback));
        self.stuck.set(false);
        self.send(Command::Reveal { id });
        true
    }

    /// Whether a message is held, folded into its thread's summary.
    fn is_folded(&self, id: i64) -> bool {
        self.state.borrow().items.iter().any(|item| matches!(item, Item::Thread(thread) if thread.held.iter().any(|message| message.id == id)))
    }

    /// After `Command::Reveal`: the snapshot with the message has been drawn (and gone to, `render`); a message the
    /// server no longer has, or a server that cannot load around one, is said so.
    fn revealed(self: &Rc<Self>, id: i64, found: Option<bool>) {
        let Some((target, fallback)) = self.state.borrow().jump.clone() else { return };
        if target != id {
            return;
        }
        self.state.borrow_mut().jump = None;
        match found {
            Some(true) => {
                // Held but not shown: a reply beyond those an open thread shows in place.
                if !self.scroll_to_message(id) {
                    self.toast(tr("That message is in a thread: it opens in the thread view"));
                    let thread = self.state.borrow().items.iter().find_map(|item| match item {
                        Item::Thread(thread) if thread.held.iter().any(|message| message.id == id) => Some((thread.root, thread.title.clone())),
                        _ => None,
                    });
                    if let Some((root, title)) = thread {
                        self.open_thread_view(root, &title);
                    }
                }
            }
            Some(false) => self.toast(tr("That message is no longer in the conversation")),
            None => match fallback {
                Some(link) => {
                    self.toast(tr("That message is older than those loaded: it opens in the browser"));
                    crate::util::open_uri(&link);
                }
                None => self.toast(tr("That message is older than those loaded")),
            },
        }
    }

    /// A thread's first message gone to and the thread opened under it (from a reply whose thread is not loaded).
    pub fn open_thread_at(self: &Rc<Self>, root: i64) {
        self.reveal_message(root, None);
        self.send(Command::OpenThread { id: root, open: true });
    }

    /// Reply in Thread: the composer replies to the thread's first message, which Talk puts in the thread; the thread
    /// opens under it, so the reply shows there when it arrives.
    pub fn start_thread_reply(self: &Rc<Self>, root: i64, title: &str) {
        // Translators: a thread, named above the message field while replying in it (Replying in thread “Plans”), and
        // in a draft's reply. {title} is the thread's title.
        let label = if title.is_empty() { tr("a thread").to_string() } else { fill(tr("thread “{title}”"), &[("title", &title)]) };
        // Translators: above the message field while replying in a thread: {thread} is the text above.
        self.context_label.set_label(&fill(tr("Replying in {thread}"), &[("thread", &label)]));
        self.state.borrow_mut().reply_to = Some((root, label));
        self.state.borrow_mut().editing = None;
        self.context_bar.set_visible(true);
        self.send(Command::OpenThread { id: root, open: true });
        self.composer.grab_focus();
        self.save_draft();
    }

    /// The thread view (a dialog of its own) at one thread: for a thread longer than the timeline shows in place.
    pub fn open_thread_view(self: &Rc<Self>, root: i64, title: &str) {
        crate::thread_dialog::show_at(self, Some((root, title.to_string())));
    }

    /// A thread view's list, given the timeline's messages newer than it was last given as they come (oldest first);
    /// it answers `false` once closed, and is dropped.
    pub fn watch_threads(&self, watcher: ThreadWatcher) {
        let newest = message::held_messages(&self.state.borrow().items).map(|message| message.id).max().unwrap_or(0);
        self.thread_watchers.borrow_mut().push((newest, watcher));
    }

    /// The timeline's new messages to the open thread views' lists.
    fn tell_thread_watchers(&self) {
        if self.thread_watchers.borrow().is_empty() {
            return;
        }
        let mut messages: Vec<Message> = message::held_messages(&self.state.borrow().items).cloned().collect();
        messages.sort_by_key(|message| message.id);
        let mut watchers = self.thread_watchers.take();
        watchers.retain_mut(|(seen, watcher)| {
            let from = messages.partition_point(|message| message.id <= *seen);
            *seen = messages.last().map_or(*seen, |message| message.id.max(*seen));
            watcher(&messages[from..])
        });
        self.thread_watchers.borrow_mut().extend(watchers);
    }

    pub fn open_poll(&self, poll_id: i64) {
        let root = self.root.root().map(|root| root.upcast::<gtk::Widget>());
        let moderator = self.conversation.borrow().participant_type.is_moderator();
        crate::poll_dialog::show(self.session.client.clone(), self.token.clone(), poll_id, moderator, self.session.account.user_id.clone(), root);
    }

    /// Scrolls a shown message into view; false when it is not shown.
    fn scroll_to_message(self: &Rc<Self>, id: i64) -> bool {
        let Some((_, row)) = self.state.borrow().rows.get(&format!("m{id}")).cloned() else { return false };
        let Some(position) = (0..self.rows_model.n_items()).find(|index| self.rows_model.item(*index).and_downcast::<RowObject>().as_ref() == Some(&row)) else { return false };
        self.stuck.set(false);
        self.scroll_rows(position);
        let widget = message::widget(self, &row);
        self.center_row(&widget, 10);
        widget.add_css_class("highlighted");
        glib::timeout_add_seconds_local_once(2, move || widget.remove_css_class("highlighted"));
        true
    }

    /// Puts a row gone to in the middle of the view (its top at the view's top when it is taller than the view), once
    /// the list has laid it out: `scroll_rows` brings it only as far as the view's edge. Tries again on the next frames
    /// while it is not laid out yet; the person scrolling first wins.
    fn center_row(self: &Rc<Self>, widget: &gtk::Widget, tries: u32) {
        let (weak, widget) = (Rc::downgrade(self), widget.downgrade());
        self.timeline.add_tick_callback(move |_, _| {
            let (Some(this), Some(widget)) = (weak.upgrade(), widget.upgrade()) else { return glib::ControlFlow::Break };
            if this.wheeled.get().is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
                return glib::ControlFlow::Break;
            }
            let height = this.scrolled.height() as f32;
            let bounds = widget.is_drawable().then(|| widget.compute_bounds(&this.scrolled)).flatten().filter(|bounds| bounds.y() + bounds.height() > 0.0 && bounds.y() < height);
            match bounds {
                Some(bounds) => {
                    let target = if bounds.height() >= height { 0.0 } else { (height - bounds.height()) / 2.0 };
                    let adjustment = this.scrolled.vadjustment();
                    let before = adjustment.value();
                    adjustment.set_value((before + f64::from(bounds.y() - target)).clamp(0.0, (adjustment.upper() - adjustment.page_size()).max(0.0)));
                    // Again on the next frame, as rows coming into view are measured and may move it.
                    if tries > 1 && (adjustment.value() - before).abs() >= 1.0 {
                        this.center_row(&widget, tries - 1);
                    }
                }
                None if tries > 1 => this.center_row(&widget, tries - 1),
                None => {}
            }
            glib::ControlFlow::Break
        });
    }

    // Calls.

    fn start_call(self: &Rc<Self>, video: bool) {
        let Some(window) = self.window.upgrade() else { return };
        window.start_call(self.session.clone(), self.conversation.borrow().clone(), video, vox_core::call_basics::Entry::Start);
    }
}

impl ConversationView {
    pub fn items(&self) -> Vec<Item> {
        self.state.borrow().items.clone()
    }

    /// Whether the timeline holds the notice that poll `poll_id` ended.
    pub fn poll_ended(&self, poll_id: i64) -> bool {
        message::ended_polls(&self.state.borrow().items).contains(&poll_id)
    }

    pub fn last_common_read(&self) -> Option<i64> {
        self.state.borrow().last_common_read
    }

    pub fn preview(&self, id: i64) -> Option<Option<PreviewState>> {
        self.state.borrow().previews.get(&id).cloned()
    }

    /// Asks for a message's link preview once, and remembers where to put it.
    pub fn want_preview(&self, id: i64, slot: &gtk::Box) {
        let mut state = self.state.borrow_mut();
        state.preview_slots.insert(id, slot.downgrade());
        if let std::collections::hash_map::Entry::Vacant(entry) = state.previews.entry(id) {
            entry.insert(None);
            drop(state);
            self.send(Command::Preview { id });
        }
    }

    /// Where an upload's progress shows.
    pub fn register_progress(&self, reference_id: &str, bar: &gtk::ProgressBar) {
        self.state.borrow_mut().progress_bars.insert(reference_id.to_string(), bar.downgrade());
    }

    /// A cached row for a key, if its fingerprint still matches.
    pub fn cached_row(&self, key: &str, fingerprint: u64) -> Option<RowObject> {
        self.state.borrow().rows.get(key).filter(|(known, _)| *known == fingerprint).map(|(_, row)| row.clone())
    }

    pub fn cache_row(&self, key: String, fingerprint: u64, row: &RowObject) {
        self.state.borrow_mut().rows.insert(key, (fingerprint, row.clone()));
    }

    /// A message's reactions in the order its chips show them: as first shown, new ones at the end.
    pub fn chip_order<'a>(&self, id: i64, present: impl Iterator<Item = &'a String>) -> Vec<String> {
        let present: Vec<&String> = present.collect();
        let mut orders = self.chip_order.borrow_mut();
        let order = orders.entry(id).or_default();
        order.retain(|emoji| present.contains(&emoji));
        for emoji in present {
            if !order.contains(emoji) {
                order.push(emoji.clone());
            }
        }
        order.clone()
    }

    /// The row cached under a key, whatever it shows.
    pub fn cached_row_any(&self, key: &str) -> Option<RowObject> {
        self.state.borrow().rows.get(key).map(|(_, row)| row.clone())
    }

    /// A row to be made again in place, its old widget given (`message::kept`).
    pub fn remake(&self, row: &RowObject, old: gtk::Widget) {
        self.remade.borrow_mut().push((row.clone(), old));
    }

    /// The rows whose message changed get their new widget in the list item that shows them, the item staying: the
    /// list keeps its place, where a new item would make it lose it by about the row's height. A row not in view is
    /// built as it comes into view. A row with a menu open on it (or the emoji chooser) keeps its old widget until the
    /// menu closes, as taking the widget away would close the menu under the pointer and the click would land on what
    /// is behind it; and a row that had the keyboard's focus gives it to its item, so the place is kept.
    fn remake_in_place(self: &Rc<Self>) {
        let remade = std::mem::take(&mut *self.remade.borrow_mut());
        for (row, old) in remade {
            let item = self.state.borrow().bound.get(&old).and_then(|item| item.upgrade());
            let Some(item) = item else { continue };
            let Some(container) = item.child().and_downcast::<gtk::Box>() else { continue };
            // The item shows another row since, or the old widget is gone from it: the row is built when it shows.
            if item.item().and_downcast::<RowObject>().as_ref() != Some(&row) || old.parent().as_ref() != Some(container.upcast_ref()) {
                self.state.borrow_mut().bound.remove(&old);
                continue;
            }
            if let Some(popover) = open_popover(&old) {
                self.remade.borrow_mut().push((row, old));
                let weak = Rc::downgrade(self);
                // Once the menu's own action has run, and its own idle has taken it from the row.
                popover.connect_closed(move |_| {
                    let weak = weak.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(this) = weak.upgrade() {
                            this.remake_in_place();
                        }
                    });
                });
                continue;
            }
            let focused = old.state_flags().contains(gtk::StateFlags::FOCUS_WITHIN);
            self.state.borrow_mut().bound.remove(&old);
            container.remove(&old);
            let widget = message::widget(self, &row);
            container.append(&widget);
            {
                let mut state = self.state.borrow_mut();
                if let Some(info) = state.info.get(&widget) {
                    item.set_accessible_label(&info.spoken());
                }
                state.bound.insert(widget, item.downgrade());
            }
            if focused {
                if let Some(item_widget) = container.parent() {
                    item_widget.grab_focus();
                }
            }
        }
    }
}

/// A popover open on a widget or anything in it: a menu, the emoji chooser.
fn open_popover(widget: &gtk::Widget) -> Option<gtk::Popover> {
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(popover) = current.downcast_ref::<gtk::Popover>().filter(|popover| popover.is_visible()) {
            return Some(popover.clone());
        }
        if let Some(found) = open_popover(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

/// What a drop or a paste brings (`ConversationView::brought`): files with whether the app wrote them (a picture
/// given as image data), links and text for the composer, and whether a picture could not be written.
#[derive(Default)]
struct Brought {
    files: Vec<(std::path::PathBuf, bool)>,
    text: Vec<String>,
    failed: bool,
}

/// What a drop from another app holds, as a value `ConversationView::take_drop` takes (on the conversation and on
/// its row): files where it names files on this machine; the picture where a browser drags an image, which comes as
/// its web address and as image data both, so it is sent as a picture rather than inserted as a link; else the
/// addresses (a dragged link), the picture, or text. `None` when nothing could be read.
pub async fn read_drop(drop: &gdk::Drop) -> Option<glib::Value> {
    let formats = drop.formats();
    let mut links = None;
    if formats.contains_type(gdk::FileList::static_type()) {
        if let Ok(value) = drop.read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT).await {
            let local = value.get::<gdk::FileList>().is_ok_and(|files| files.files().iter().any(|file| file.path().is_some()));
            if local {
                return Some(value);
            }
            links = Some(value);
        }
    }
    if formats.contains_type(gdk::Texture::static_type()) {
        if let Ok(value) = drop.read_value_future(gdk::Texture::static_type(), glib::Priority::DEFAULT).await {
            return Some(value);
        }
    }
    if links.is_some() {
        return links;
    }
    if formats.contains_type(glib::Type::STRING) {
        return drop.read_value_future(glib::Type::STRING, glib::Priority::DEFAULT).await.ok();
    }
    None
}

/// Files' (Nautilus's) list of copied or cut files: `copy` or `cut`, then a URI per line.
const GNOME_COPIED_FILES: &str = "x-special/gnome-copied-files";

/// The files in Files' list of copied files on the clipboard.
async fn copied_files(clipboard: &gdk::Clipboard) -> Vec<gio::File> {
    let Ok((stream, _)) = clipboard.read_future(&[GNOME_COPIED_FILES], glib::Priority::DEFAULT).await else { return Vec::new() };
    let mut bytes = Vec::new();
    while let Ok(chunk) = stream.read_bytes_future(64 * 1024, glib::Priority::DEFAULT).await {
        if chunk.is_empty() || bytes.len() > 1024 * 1024 {
            break;
        }
        bytes.extend_from_slice(&chunk);
    }
    parse_copied_files(&String::from_utf8_lossy(&bytes)).iter().map(|uri| gio::File::for_uri(uri)).collect()
}

/// The URIs in Files' list of copied files (its first line says whether they were copied or cut).
fn parse_copied_files(text: &str) -> Vec<String> {
    text.lines().skip(1).map(str::trim).filter(|line| line.contains(':')).map(str::to_string).collect()
}

/// A GtkSearchBar's close button, found among its children (GTK gives it the `close` style class).
fn close_button(widget: &gtk::Widget) -> Option<gtk::Button> {
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(button) = current.downcast_ref::<gtk::Button>() {
            if button.has_css_class("close") || button.icon_name().as_deref() == Some("window-close-symbolic") {
                return Some(button.clone());
            }
        }
        if let Some(found) = close_button(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

/// Whether the header counts the conversation's participants: a group's, public or not, and a former one-to-one's.
fn has_participant_line(conversation: &Conversation) -> bool {
    matches!(conversation.kind, ConversationType::Group | ConversationType::Public | ConversationType::FormerOneToOne)
}

/// The notices in the timeline that a message was pinned or unpinned (whose parent is the message as it is after),
/// threads' replies held included.
fn pin_notices(items: &[Item]) -> Vec<&Message> {
    let is_notice = |message: &&Message| matches!(message.system_message.as_str(), "message_pinned" | "message_unpinned");
    items
        .iter()
        .flat_map(|item| match item {
            Item::Message(message) | Item::ThreadReply(message) => vec![&**message],
            Item::Thread(thread) => thread.held.iter().collect(),
            _ => Vec::new(),
        })
        .filter(is_notice)
        .collect()
}

/// System messages that change what the conversation's settings are: a newer one fetches the conversation at once.
const SETTING_CHANGES: [&str; 21] = [
    "read_only",
    "read_only_off",
    "conversation_renamed",
    "description_set",
    "description_removed",
    "lobby_none",
    "lobby_non_moderators",
    "lobby_timer_reached",
    "listable_none",
    "listable_users",
    "listable_all",
    "guests_allowed",
    "guests_disallowed",
    "password_set",
    "password_removed",
    "message_expiration_enabled",
    "message_expiration_disabled",
    "avatar_set",
    "avatar_removed",
    "moderator_promoted",
    "moderator_demoted",
];

/// System messages that start or end the conversation's call: the call bar and the header's buttons follow the
/// conversation fetched after one, not the list's next refresh up to 30 seconds later.
const CALL_CHANGES: [&str; 5] = ["call_started", "call_ended", "call_ended_everyone", "call_missed", "call_tried"];

/// Whether a system message changes the conversation as the list has it, so that it is fetched at once.
fn changes_conversation(system_message: &str) -> bool {
    SETTING_CHANGES.contains(&system_message) || CALL_CHANGES.contains(&system_message)
}

/// System messages that change who is in a conversation: the header's count is fetched again after one.
const MEMBERSHIP_CHANGES: [&str; 8] = ["user_added", "user_removed", "group_added", "group_removed", "circle_added", "circle_removed", "federated_user_added", "federated_user_removed"];

/// How long the header's count of who is online stands before a refresh, with the window in use, fetches it again.
const PARTICIPANTS_FRESH: Duration = Duration::from_secs(300);

/// Why the server did not take an edit, in words: Talk answers `age` for a message older than a day.
fn edit_refusal(error: &vox_core::talk_api::Error) -> String {
    match error {
        vox_core::talk_api::Error::Status { status: 400, message: Some(message), .. } if message == "age" => {
            // Translators: why an edit was refused: Talk refuses edits to a message older than a day.
            tr("Talk lets a message be edited for a day only").to_string()
        }
        _ => error.to_string(),
    }
}

/// The session's own task: commands one at a time, a snapshot after each.
async fn run_commands(
    mut chat: ChatSession,
    mut commands: tokio::sync::mpsc::UnboundedReceiver<Command>,
    updates: async_channel::Sender<Update>,
    cursor: Arc<Mutex<(Option<i64>, Option<i64>)>>,
    store: Store,
    account: String,
) {
    let token = chat.token().to_string();
    chat.timeline_mut().restore_outbox(store.outbox(&account, &token));
    let mut flush = tokio::time::interval(Duration::from_secs(10));
    // Previews asked for before their message was loaded from the server (the view shows the cache first), or whose
    // request failed: asked again once the timeline changes, rather than answered with nothing for good.
    let mut held_previews: Vec<i64> = Vec::new();
    // When the server answered the person's own changes to a message (a reaction, an edit, a deletion, a pin).
    let mut answered: HashMap<i64, std::time::Instant> = HashMap::new();
    let mut uploading: Option<Uploading> = None;
    // The view closed while a file was on its way: the task ends once it is sent.
    let mut closing = false;
    loop {
        let upload_done = async {
            match uploading.as_mut() {
                Some(current) => current.upload.as_mut().await,
                None => std::future::pending().await,
            }
        };
        let command = tokio::select! {
            command = commands.recv(), if !closing => match command { Some(command) => command, None => break },
            result = upload_done => {
                let current = uploading.take().expect("an upload finished");
                Command::Uploaded { reference_id: current.reference_id, source: current.source, result }
            }
            _ = flush.tick() => Command::Flush,
        };
        let mut changed = true;
        let filled_gap = matches!(command, Command::FillGap { .. });
        let result: Result<(), String> = match command {
            Command::LoadLatest => match chat.load_latest(60).await {
                Err(error) if error.status() == Some(404) => {
                    let _ = updates.send(Update::Gone).await;
                    Ok(())
                }
                other => other.map(|_| ()).map_err(|error| error.to_string()),
            },
            Command::Gone => {
                changed = false;
                let _ = updates.send(Update::Gone).await;
                Ok(())
            }
            Command::LoadOlder => chat.load_older(60).await.map(|_| ()).map_err(|error| error.to_string()),
            Command::Reveal { id } => {
                let limit = 30;
                let found = match chat.timeline().folded_into(id) {
                    Some(thread) => chat.set_thread_open(thread, true).await.map(|_| Some(true)),
                    None => match chat.load_around(id, limit).await {
                        Ok(Some(_)) => match chat.timeline().folded_into(id) {
                            // Loaded, and in a thread whose first message came with it: opened under it.
                            Some(thread) => chat.set_thread_open(thread, true).await.map(|_| Some(true)),
                            None => Ok(Some(chat.timeline().message(id).is_some())),
                        },
                        other => other.map(|_| None),
                    },
                };
                // The snapshot goes first, so the view has the message's row when it hears.
                let _ = updates.send(Update::Snapshot(snapshot(&chat))).await;
                changed = false;
                match found {
                    Ok(found) => {
                        let _ = updates.send(Update::Revealed { id, found }).await;
                        Ok(())
                    }
                    // Not loaded: it opens where it would without a gap (the browser, for a search hit).
                    Err(error) => {
                        let _ = updates.send(Update::Revealed { id, found: None }).await;
                        Err(error.to_string())
                    }
                }
            }
            Command::OpenThread { id, open } => chat.set_thread_open(id, open).await.map(|_| ()).map_err(|error| error.to_string()),
            Command::FillGap { gap, edge } => chat.fill_gap(gap, edge, 60).await.map(|_| ()).map_err(|error| error.to_string()),
            Command::Apply { page, received } => {
                // A page that came before the answer to one of the person's own changes waited here behind it, and
                // has the message as it was: the answer stays (`Timeline::apply_new_keeping`). Pages come in the
                // order they arrived, so answers older than this one matter to none after it.
                let keep: std::collections::BTreeSet<i64> = answered.iter().filter(|(_, at)| **at > received).map(|(id, _)| *id).collect();
                answered.retain(|_, at| *at > received);
                let applied = chat.timeline_mut().apply_new_keeping(page, &keep);
                // A page may bring only a new common read, which changes one's own messages' marks.
                changed = !applied.is_empty();
                Ok(())
            }
            Command::SendText { text, reply_to } => {
                chat.queue_text(&text, reply_to, false);
                // Kept on disk before anything goes out, so a crash or Quit loses nothing (PRINCIPLES.md, 1).
                let _ = store.save_outbox(&account, &token, chat.timeline().outbox());
                let _ = updates.send(Update::Snapshot(snapshot(&chat))).await;
                let sent = send_all(&mut chat, &store, &account, &updates, &mut uploading).await;
                // Writing in a conversation reads it (the view jumps to the foot as it sends).
                if let Ok(Some(marker)) = chat.mark_read().await {
                    let _ = updates.send(Update::Read { marker }).await;
                }
                sent
            }
            Command::SendFile { path, reply_to } => {
                let mut name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
                let mut source = path;
                if store.settings().send_smaller_pictures {
                    if let Some((smaller, smaller_name)) = smaller_picture(source.clone(), name.clone(), store.outgoing_folder()).await {
                        // A pasted or dropped picture the app wrote is not needed once its smaller copy is made.
                        if source.starts_with(store.outgoing_folder()) {
                            let _ = std::fs::remove_file(&source);
                            if let Some(folder) = source.parent() {
                                let _ = std::fs::remove_dir(folder);
                            }
                        }
                        source = smaller;
                        name = smaller_name;
                    }
                }
                let size = std::fs::metadata(&source).ok().map(|metadata| metadata.len());
                chat.queue_file(&name, &source.to_string_lossy(), size, None, reply_to);
                let _ = store.save_outbox(&account, &token, chat.timeline().outbox());
                let _ = updates.send(Update::Snapshot(snapshot(&chat))).await;
                send_all(&mut chat, &store, &account, &updates, &mut uploading).await
            }
            Command::Edit { id, text } => match chat.edit(id, &text).await {
                Ok(_) => {
                    answered.insert(id, std::time::Instant::now());
                    Ok(())
                }
                Err(error @ vox_core::talk_api::Error::Unauthorized { .. }) => Err(error.to_string()),
                Err(error) => {
                    let _ = updates.send(Update::EditFailed { id, text, reason: edit_refusal(&error) }).await;
                    Ok(())
                }
            },
            Command::Delete { id } => chat.delete(id).await.map(|_| {
                answered.insert(id, std::time::Instant::now());
            }).map_err(|error| error.to_string()),
            Command::React { id, emoji } => chat.toggle_reaction(id, &emoji).await.map(|_| {
                answered.insert(id, std::time::Instant::now());
            }).map_err(|error| error.to_string()),
            Command::Pin { id, pinned } => {
                let result = if pinned { chat.pin(id, None).await } else { chat.unpin(id).await };
                if result.is_ok() {
                    answered.insert(id, std::time::Instant::now());
                    // Translators: toasts after pinning a message at the top of a conversation for every participant,
                    // or unpinning it.
                    let _ = updates.send(Update::Done(if pinned { tr("Pinned for everyone") } else { tr("Unpinned") })).await;
                }
                result.map(|_| ()).map_err(|error| error.to_string())
            }
            Command::MarkRead { up_to } => {
                changed = false;
                // Nothing from the server yet (a cached view): nothing to mark. A failure is not said: the view asks
                // again with what is seen next.
                if let Ok(Some(marker)) = chat.mark_read_up_to(up_to).await {
                    let _ = updates.send(Update::Read { marker }).await;
                }
                Ok(())
            }
            Command::MarkUnreadFrom { id } => {
                changed = false;
                match chat.mark_unread_from(id).await {
                    Ok(Some((marker, conversation))) => {
                        let _ = updates.send(Update::MarkedUnread { marker, conversation: conversation.map(Box::new) }).await;
                        Ok(())
                    }
                    failed => {
                        let _ = updates.send(Update::MarkUnreadFailed).await;
                        Err(failed.err().map_or_else(|| tr("The message is gone from the conversation").to_string(), |error| error.to_string()))
                    }
                }
            }
            Command::MoveReadMarker { to } => {
                changed = false;
                match chat.move_read_marker(to).await {
                    Ok(_) => {
                        let _ = updates.send(Update::Read { marker: to }).await;
                        Ok(())
                    }
                    Err(error) => Err(error.to_string()),
                }
            }
            Command::Retry { reference_id } => {
                chat.timeline_mut().retry(&reference_id);
                let _ = store.save_outbox(&account, &token, chat.timeline().outbox());
                send_all(&mut chat, &store, &account, &updates, &mut uploading).await
            }
            Command::Close if uploading.is_none() => break,
            Command::Close => {
                closing = true;
                changed = false;
                Ok(())
            }
            Command::Uploaded { reference_id, source, result } => {
                let posted = result.is_ok();
                let outcome = chat.finish_upload(&reference_id, result);
                vox_core::session::FileReferences::release(&vox_core::session::PathReferences, &source);
                // A picture made smaller for sending is not needed once it is sent.
                let sent_copy = std::path::Path::new(&source);
                if posted && sent_copy.starts_with(store.outgoing_folder()) {
                    let _ = std::fs::remove_file(sent_copy);
                    if let Some(folder) = sent_copy.parent() {
                        let _ = std::fs::remove_dir(folder);
                    }
                }
                match outcome {
                    vox_core::session::SendOutcome::Failed { reason, .. } => Err(reason),
                    // Posted: the queue waits for its echo.
                    _ => Ok(()),
                }
            }
            Command::Discard { reference_id } => {
                chat.timeline_mut().discard(&reference_id);
                Ok(())
            }
            Command::TakeBack { reference_id } => match chat.timeline_mut().take_back(&reference_id) {
                Some(Outgoing { content: OutgoingContent::Text(text), reply_to, .. }) => {
                    let _ = updates.send(Update::TakenBack { text, reply_to }).await;
                    Ok(())
                }
                // It left meanwhile: it is the server's now, and edited as a message once it shows.
                _ => Err(tr("The message was sent already").to_string()),
            },
            Command::Preview { id } => {
                changed = false;
                if chat.timeline().message(id).is_none() {
                    held_previews.push(id);
                } else {
                    match chat.preview_for(id).await {
                        Ok(state) => {
                            let _ = updates.send(Update::Preview { id, state }).await;
                        }
                        Err(_) => held_previews.push(id),
                    }
                }
                Ok(())
            }
            Command::Flush => {
                changed = false;
                if chat.timeline().outbox().is_empty() {
                    Ok(())
                } else {
                    changed = true;
                    send_all(&mut chat, &store, &account, &updates, &mut uploading).await
                }
            }
        };
        {
            // Only forward: the waiting task may be ahead with pages still queued here.
            let mut cursor = cursor.lock().expect("not poisoned");
            cursor.0 = match (cursor.0, chat.timeline().newest_seen()) {
                (Some(known), Some(seen)) => Some(known.max(seen)),
                (known, seen) => known.or(seen),
            };
            cursor.1 = chat.timeline().last_common_read();
        }
        let _ = store.save_outbox(&account, &token, chat.timeline().outbox());
        if let Err(problem) = result {
            let refused = problem.contains("refused the credential");
            let _ = updates.send(if refused { Update::SignedOut } else { Update::Problem(problem) }).await;
            if refused {
                break;
            }
        }
        if changed && !held_previews.is_empty() {
            for id in std::mem::take(&mut held_previews) {
                if chat.timeline().message(id).is_none() {
                    held_previews.push(id);
                    continue;
                }
                // A failure now waits for the next change again.
                match chat.preview_for(id).await {
                    Ok(state) => {
                        let _ = updates.send(Update::Preview { id, state }).await;
                    }
                    Err(_) => held_previews.push(id),
                }
            }
        }
        if changed {
            let mut current = snapshot(&chat);
            current.filled_gap = filled_gap;
            // The newest run only: what opening the conversation shows first next time.
            let messages: Vec<Message> = chat.timeline().newest_run().cloned().collect();
            let _ = store.cache_messages(&account, &token, &messages);
            if updates.send(Update::Snapshot(current)).await.is_err() && uploading.is_none() {
                break;
            }
        }
        if closing && uploading.is_none() {
            break;
        }
    }
}

/// Sends the queue in order (texts, and files read from where the person picked them) until it is empty or waits on
/// something. The outbox is on disk before each send, with the message about to go marked as sending, so a crash in
/// the middle comes back unconfirmed and is settled by its echo, never sent twice blindly. A file's upload is started
/// into `uploading`, and runs beside the view's other commands (`run_commands`); nothing after it leaves meanwhile.
async fn send_all(chat: &mut ChatSession, store: &Store, account: &str, updates: &async_channel::Sender<Update>, uploading: &mut Option<Uploading>) -> Result<(), String> {
    use vox_core::session::SendOutcome;
    use vox_core::timeline::OutgoingState;
    let token = chat.token().to_string();
    loop {
        let mut saved = chat.timeline().outbox().to_vec();
        if let Some(next) = chat.timeline().next_to_send() {
            if let Some(entry) = saved.iter_mut().find(|outgoing| outgoing.reference_id == next.reference_id) {
                entry.state = OutgoingState::Sending;
            }
        }
        let _ = store.save_outbox(account, &token, &saved);
        let outcome = chat.send_next().await.map_err(|error| error.to_string());
        let _ = store.save_outbox(account, &token, chat.timeline().outbox());
        match outcome? {
            SendOutcome::Sent { .. } => continue,
            SendOutcome::Failed { reason, .. } => return Err(reason),
            // One upload at a time; the queue does not offer another while one is on its way.
            SendOutcome::NeedsFile { .. } if uploading.is_some() => return Ok(()),
            SendOutcome::NeedsFile { reference_id, source } => {
                // Streamed from disk in chunks, never held whole, with its progress shown. The outbox keeps the file as a
                // path (`vox_core::session::FileReferences`).
                let files = vox_core::session::PathReferences;
                let (file, size) = match vox_core::session::open_file(&files, &source).await {
                    Ok(opened) => opened,
                    Err(error) => {
                        // Translators: why a file was not sent, after "Not sent:". {error} is the system's reason.
                        chat.timeline_mut().set_state(&reference_id, OutgoingState::Failed { reason: fill(tr("the file cannot be read: {error}"), &[("error", &error)]) });
                        let _ = store.save_outbox(account, &token, chat.timeline().outbox());
                        vox_core::session::FileReferences::release(&files, &source);
                        return Err(format!("{source}: {error}"));
                    }
                };
                let upload = match chat.begin_upload(&reference_id) {
                    Ok(upload) => upload,
                    Err(outcome) => {
                        let _ = store.save_outbox(account, &token, chat.timeline().outbox());
                        vox_core::session::FileReferences::release(&files, &source);
                        return match outcome {
                            SendOutcome::Failed { reason, .. } => Err(reason),
                            _ => Ok(()),
                        };
                    }
                };
                // Shown as sending first, so its row has the progress bar the upload fills.
                let _ = updates.send(Update::Snapshot(snapshot(chat))).await;
                let progress_updates = updates.clone();
                let progress_reference = reference_id.clone();
                let progress = move |transfer: vox_core::talk_api::files::Transfer| {
                    let _ = progress_updates.try_send(Update::Progress { reference_id: progress_reference.clone(), done: transfer.done, total: transfer.total.unwrap_or(size) });
                };
                *uploading = Some(Uploading { reference_id, source, upload: Box::pin(upload.run(file, size, progress)) });
                return Ok(());
            }
            _ => return Ok(()),
        }
    }
}

/// A large picture made smaller to send (`vox_core::pictures`), written into `folder` (a folder of its own in it, at
/// mode 0700, the file at 0600): its path and name, or `None` to send the original.
async fn smaller_picture(path: std::path::PathBuf, name: String, folder: std::path::PathBuf) -> Option<(std::path::PathBuf, String)> {
    /// Files larger than this are not read whole to try.
    const LARGEST: u64 = 100 * 1024 * 1024;
    tokio::task::spawn_blocking(move || {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
        use std::io::Write;
        if std::fs::metadata(&path).ok()?.len() > LARGEST {
            return None;
        }
        // A HEIC is decoded by the system's image loading (`crate::heif`), the core turning it into a JPEG.
        let smaller = vox_core::pictures::smaller(&std::fs::read(&path).ok()?, &name, &crate::heif::Decoder)?;
        let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
        let own = folder.join(format!("{stamp:x}"));
        std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&own).ok()?;
        let target = own.join(&smaller.name);
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&target).ok()?;
        file.write_all(&smaller.bytes).ok()?;
        Some((target, smaller.name))
    })
    .await
    .ok()
    .flatten()
}

/// Waits for new messages while the view is open, and hands them to the session's task.
async fn wait_for_messages(
    client: vox_core::talk_api::Client,
    token: String,
    commands: tokio::sync::mpsc::UnboundedSender<Command>,
    cursor: Arc<Mutex<(Option<i64>, Option<i64>)>>,
    alive: Arc<AtomicBool>,
    chat_wait: Arc<Mutex<vox_core::updates::ChatWait>>,
    wake: Arc<tokio::sync::Notify>,
) {
    while alive.load(Ordering::Relaxed) {
        let (after, read) = *cursor.lock().expect("not poisoned");
        let Some(after) = after else {
            tokio::time::sleep(Duration::from_millis(500)).await;
            continue;
        };
        let wait = chat_wait.lock().expect("not poisoned").take_next();
        let answer = tokio::select! {
            answer = client.wait_for_messages(&token, after, read, wait, 100) => answer,
            // The window showed again: this wait is given up for one that answers at once.
            _ = wake.notified() => continue,
        };
        match answer {
            Ok(page) => {
                let empty = page.messages.is_empty() && page.last_common_read.is_none();
                // The cursor moves here too, so a busy session task (an upload) does not make this ask again for
                // the same page.
                let newest = page.messages.iter().map(|message| message.id).chain(page.last_given).max();
                if let Some(newest) = newest {
                    let mut cursor = cursor.lock().expect("not poisoned");
                    cursor.0 = Some(cursor.0.map_or(newest, |known| known.max(newest)));
                }
                if !empty && commands.send(Command::Apply { page, received: std::time::Instant::now() }).is_err() {
                    break;
                }
            }
            // Signed out on the server: the window says so; this stops asking.
            Err(error) if error.status() == Some(401) => break,
            // Deleted, or the account removed from it: the view hears, and this stops asking.
            Err(error) if error.status() == Some(404) => {
                let _ = commands.send(Command::Gone);
                break;
            }
            Err(_) => tokio::time::sleep(Duration::from_secs(3)).await,
        }
    }
}

/// The chat's signaling session while the conversation is open, for typing: joins the conversation with a Nextcloud
/// session of its own, follows who is there, and hands typing messages to the view. Taken over or gone, it joins again
/// after a while; closed, it leaves.
async fn typing_signaling(
    client: vox_core::talk_api::Client,
    token: String,
    stop: Stop,
    shared: Arc<Mutex<Signaling>>,
    updates: async_channel::Sender<Update>,
) {
    use vox_core::talk_api::signaling::{InternalSignal, Signal};
    let Some(Ok(settings)) = stop.unless_closed(client.signaling_settings(&token)).await else { return };
    if settings.is_external() {
        return typing_over_hpb(client, token, settings, stop, shared, updates).await;
    }
    while stop.open() {
        let Ok(joined) = client.join_conversation(&token, false).await else {
            stop.unless_closed(tokio::time::sleep(Duration::from_secs(30))).await;
            continue;
        };
        shared.lock().expect("not poisoned").own = Some(joined.session_id.clone());
        while stop.open() {
            let Some(polled) = stop.unless_closed(client.poll_signaling(&token)).await else { break };
            match polled {
                Ok(signals) => {
                    for signal in signals {
                        match signal {
                            InternalSignal::UsersInRoom(sessions) => {
                                shared.lock().expect("not poisoned").sessions = sessions.into_iter().map(|session| (session.session_id, session.user_id)).collect();
                            }
                            InternalSignal::Message(message) => {
                                let typing = match message.signal() {
                                    Signal::StartedTyping => true,
                                    Signal::StoppedTyping => false,
                                    _ => continue,
                                };
                                if let Some(session) = message.from {
                                    let _ = updates.send(Update::Typing { session, typing }).await;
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
        shared.lock().expect("not poisoned").own = None;
        if stop.open() {
            stop.unless_closed(tokio::time::sleep(Duration::from_secs(10))).await;
        }
    }
    let _ = client.leave_conversation(&token).await;
}

/// How the chat's signaling session hears that its view closed: `alive` turned off, and `closing` told so a wait ends
/// at once. Dropped when the session has left, which `ConversationView::left` waits for.
struct Stop {
    alive: Arc<AtomicBool>,
    closing: Arc<tokio::sync::Notify>,
    _signaling_on: tokio::sync::watch::Sender<()>,
}

impl Stop {
    fn open(&self) -> bool {
        self.alive.load(Ordering::Relaxed)
    }

    /// `work`'s output, or None when the view closes first (or has closed).
    async fn unless_closed<T>(&self, work: impl std::future::Future<Output = T>) -> Option<T> {
        tokio::select! {
            biased;
            _ = self.closing.notified() => {
                // Kept for the next wait, which ends at once too.
                self.closing.notify_one();
                None
            }
            output = work => Some(output),
        }
    }
}

/// Keeps the signaling session's state (`set_session_state`) to whether the person is looking: inactive while the
/// window is minimised or hidden, so Talk notifies them (on their phone too) as it does for a hidden browser
/// tab. Each session the signaling joins starts active, and is told again.
async fn session_state(client: vox_core::talk_api::Client, token: String, alive: Arc<AtomicBool>, shared: Arc<Mutex<Signaling>>) {
    let mut told: Option<(String, bool)> = None;
    while alive.load(Ordering::Relaxed) {
        let wanted = {
            let shared = shared.lock().expect("not poisoned");
            shared.own.clone().map(|session| (session, shared.looking))
        };
        match wanted {
            Some(wanted) if told.as_ref() != Some(&wanted) => {
                // A new session starts active: nothing to say until the person looks away.
                let fresh = told.as_ref().is_none_or(|(session, _)| *session != wanted.0);
                if (fresh && wanted.1) || client.set_session_state(&token, wanted.1).await.is_ok() {
                    told = Some(wanted);
                } else {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                }
            }
            _ => {}
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

/// The same over the HPB: its room's joins and leaves say who is there, and typing travels over its connection.
async fn typing_over_hpb(
    client: vox_core::talk_api::Client,
    token: String,
    settings: vox_core::talk_api::signaling::SignalingSettings,
    stop: Stop,
    shared: Arc<Mutex<Signaling>>,
    updates: async_channel::Sender<Update>,
) {
    use vox_core::talk_api::hpb::{self, HpbEvent};
    use vox_core::talk_api::signaling::Signal;
    while stop.open() {
        let connected = match client.join_conversation(&token, false).await {
            Ok(joined) => hpb::connect(&client, &settings, &token, &joined.session_id).await.ok(),
            Err(_) => None,
        };
        let Some((session, sender, mut events)) = connected else {
            stop.unless_closed(tokio::time::sleep(Duration::from_secs(30))).await;
            continue;
        };
        {
            let mut shared = shared.lock().expect("not poisoned");
            shared.own = Some(session.session_id.clone());
            shared.hpb = Some(sender.clone());
            shared.sessions.clear();
        }
        while stop.open() {
            let Some(next) = stop.unless_closed(events.next()).await else { break };
            match next {
                Ok(HpbEvent::RoomJoined(sessions)) => {
                    let mut shared = shared.lock().expect("not poisoned");
                    for (session, user) in sessions {
                        if !shared.sessions.iter().any(|(known, _)| *known == session) {
                            shared.sessions.push((session, user.unwrap_or_default()));
                        }
                    }
                }
                Ok(HpbEvent::RoomLeft(sessions)) => shared.lock().expect("not poisoned").sessions.retain(|(known, _)| !sessions.contains(known)),
                Ok(HpbEvent::Message { from, message, .. }) => {
                    let typing = match message.signal() {
                        Signal::StartedTyping => true,
                        Signal::StoppedTyping => false,
                        _ => continue,
                    };
                    let _ = updates.send(Update::Typing { session: from, typing }).await;
                }
                Ok(HpbEvent::Closed { .. }) | Err(_) => break,
                Ok(_) => {}
            }
        }
        {
            let mut shared = shared.lock().expect("not poisoned");
            shared.own = None;
            shared.hpb = None;
        }
        let _ = sender.bye().await;
        if stop.open() {
            stop.unless_closed(tokio::time::sleep(Duration::from_secs(10))).await;
        }
    }
    let _ = client.leave_conversation(&token).await;
}

#[cfg(test)]
mod tests {
    use super::{changes_conversation, parse_copied_files};

    #[test]
    fn a_call_starting_or_ending_fetches_the_conversation() {
        for kind in ["call_started", "call_ended", "call_ended_everyone", "call_missed", "read_only", "lobby_none"] {
            assert!(changes_conversation(kind), "{kind}");
        }
        for kind in ["call_joined", "call_left", "reaction", ""] {
            assert!(!changes_conversation(kind), "{kind}");
        }
    }

    #[test]
    fn files_list_of_copied_files_is_read() {
        let copied = "copy\nfile:///home/tester/Pictures/a%20b.png\nfile:///home/tester/c.pdf\n";
        assert_eq!(parse_copied_files(copied), vec!["file:///home/tester/Pictures/a%20b.png", "file:///home/tester/c.pdf"]);
        assert_eq!(parse_copied_files("cut\r\nfile:///x\r\n"), vec!["file:///x"]);
        assert!(parse_copied_files("copy").is_empty());
    }

    #[test]
    fn up_edits_the_text_as_typed_not_its_placeholders() {
        // What `on_key` hands the composer for Up: mentions as `@id`, as the menu's Edit has them.
        let message: vox_core::talk_api::chat::Message = serde_json::from_value(serde_json::json!({
            "id": 7, "token": "t", "actorType": "users", "actorId": "alice", "actorDisplayName": "Alice",
            "timestamp": 1_765_990_000, "messageType": "comment", "message": "Hello {mention-user1} is the build ok",
            "messageParameters": { "mention-user1": { "type": "user", "id": "bob", "name": "Bob" } }
        }))
        .unwrap();
        assert_eq!(crate::message::editable_text(&message), "Hello @bob is the build ok");
    }
}
