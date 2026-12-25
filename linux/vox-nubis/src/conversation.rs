//! The open conversation (DESIGN.md, "The conversation"): its header, the timeline, the composer.
//!
//! The core's `ConversationDriver` runs the conversation (its commands one at a time, waiting for new messages, the
//! outbox, typing) and hands the view a snapshot of the timeline after each change. The view draws snapshots, reusing
//! a message's widget while it is unchanged and changing only the rows that changed, so the keyboard's focus, a screen
//! reader's place and an open menu stay.

use vox_core::talk_api::IntentTicket;
use crate::areas::Area;
use crate::message::{self, Item, RowObject};
use crate::tasks;
use crate::window::{Session, Window};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;
use vox_core::allowed::{Here, MessageActions, Offer};
use vox_core::calls::Buttons;
use vox_core::composer::{self, Context, Escape, Submit};
use vox_core::drafts::DraftStore;
use vox_core::conversation::{ConversationDriver, ConversationEvent, Snapshot};
pub use vox_core::conversation::Command;
use vox_core::links::PreviewState;
use vox_core::talk_api::chat::{MentionSuggestion, Message};
use vox_core::talk_api::conversations::{Conversation, ConversationType};
use vox_core::timeline::{Gap, GapEdge, ReadMarker};
use vox_linux::store::Store;
use vox_core::i18n::{fill, tr, tr_in, tr_n};
use vox_core::reading_place::ReadingPlace;

/// A thread view's list, given the timeline's new messages and all it holds (`ConversationView::watch_threads`); `false`
/// once closed.
pub type ThreadWatcher = Box<dyn Fn(&[Message], &[Message]) -> bool>;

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
    /// The newest message it reads for the read marker when it is seen (0 for a line between messages): a thread's
    /// summary its first message (`ThreadItem::reads`).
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

    /// The label with the state mark's words, as a screen reader reads the row: on one's newest message alone, where
    /// the mark shows.
    fn spoken(&self) -> String {
        match self.status.as_ref().and_then(|(_, image)| image.upgrade()).filter(|image| image.is_visible()).and_then(|image| image.tooltip_text()) {
            Some(state) => {
                let mut label = self.label.clone();
                vox_core::labels::add_sentence(&mut label, &state);
                label
            }
            None => self.label.clone(),
        }
    }
}

struct ViewState {
    /// A reply or an edit being written (the core's rules, `vox_core::composer`).
    composer: Context,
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
    /// Older messages were asked for: the view leaves its place to the list until they come.
    loading_older: bool,
    /// A message to go to once it is loaded or its thread opened, and where it opens when the server cannot load it.
    jump: Option<(i64, Option<String>)>,
    /// The place the conversation was left at in this session, to open at once its message is shown, and whether the
    /// messages around it were asked for (`go_back_to_place`).
    returning: Option<(ReadingPlace, bool)>,
    /// A page into a gap is on its way, and the place to keep when it comes.
    filling_gap: bool,
    place: Option<Place>,
    mention_generation: u64,
    /// The mention list's people as offered: each one's text (`@id`) and name.
    mention_offers: HashMap<String, String>,
    /// The mentions put in from the list (or a kept draft), with their names, so the draft keeps them and the list's
    /// row shows a mention by name (`composer::parts_of`).
    mentions_named: Vec<vox_core::drafts::DraftMention>,
}

/// The call window's chat panel (DESIGN.md, "The call window"): the call's conversation beside the stage, a view of
/// the same driver as the main window's (ARCHITECTURE.md, "One conversation in two places"). It has no header of the
/// conversation's own, no details panel and no call buttons; its toasts show over it.
pub struct Panel {
    /// The call window it is in, whose showing it follows.
    host: glib::WeakRef<gtk::Window>,
    bin: adw::BreakpointBin,
    toasts: adw::ToastOverlay,
    /// Whether the panel is open (the call window's Chat button).
    open: std::cell::Cell<bool>,
}

pub struct ConversationView {
    window: Weak<Window>,
    /// In the call window's chat panel rather than the main window.
    panel: Option<Panel>,
    /// Set while another view's draft is put into the composer, so it is not told back.
    following_draft: std::cell::Cell<bool>,
    pub session: Session,
    pub token: String,
    conversation: RefCell<Conversation>,
    /// What the person may do here, from the conversation as last fetched (`vox_core::allowed`).
    here: RefCell<Here>,
    /// The toast of a failure of the connection, taken away once the server answers again.
    connection_toast: RefCell<Option<(String, adw::Toast)>>,
    /// The conversation's driver in the core: its commands, waiting, the outbox and typing.
    driver: ConversationDriver,
    root: adw::ToolbarView,
    title: adw::WindowTitle,
    /// The conversation's picture left of the title, with the other person's presence dot in a one-to-one (DESIGN.md,
    /// "Presence and unread"). Left out for a screen reader, as the subtitle says the status.
    header_avatar: adw::Avatar,
    header_dot: gtk::Box,
    /// The timeline: a list view, so only the rows on screen are measured and drawn; its model holds each row's
    /// widget, reused while the message is unchanged.
    timeline: gtk::ListView,
    rows_model: gio::ListStore,
    scrolled: gtk::ScrolledWindow,
    composer: gtk::TextView,
    context_bar: gtk::Box,
    context_label: gtk::Label,
    /// The context bar's icon: a reply's arrow, or a pencil while editing.
    context_icon: gtk::Image,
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
    /// Counts the rows placed (`place_row`): only the newest is placed, as two snapshots drawn one after the other
    /// (the cached messages, then the server's) would otherwise move the view against each other.
    place_generation: std::cell::Cell<u64>,
    /// An older page landed with the view at the very top, where the list keeps the top in view rather than the rows
    /// that were there: the distance from the view's top to the list's foot, kept as the list grows (in rows' heights
    /// it measures) until the person scrolls or a few frames pass.
    edge_hold: std::cell::Cell<Option<f64>>,
    /// Catching up: the newest message read when the conversation was opened, or before the one Mark Unread from
    /// Here was chosen on (the "New messages" line goes after it), and whether the timeline was scrolled to that line
    /// yet.
    unread: std::cell::Cell<(i64, bool)>,
    /// The server's first snapshot of the messages was drawn: it decides once more where the conversation opens
    /// (`settle_place`).
    server_snapshot: std::cell::Cell<bool>,
    /// After Mark Unread from Here, for Undo or a failure: the server's read marker and the line as they were.
    unread_before: std::cell::Cell<Option<(i64, i64)>>,
    /// Back to the newest, shown while the person has scrolled up, with the number of unread messages below it.
    jump_down: gtk::Button,
    jump_revealer: gtk::Revealer,
    jump_badge: gtk::Label,
    /// The pill at the timeline's foot while threads have new replies ("New reply in Release date",
    /// `vox_core::threads::attention_line`): a click goes to the newest's summary and opens it there.
    thread_pill: gtk::Button,
    thread_pill_revealer: gtk::Revealer,
    /// The threads with new replies as the last layout counted them, the newest first.
    unread_threads: RefCell<Vec<vox_core::threads::Unread>>,
    /// What the person has seen, and what the server was told (PRINCIPLES.md, 2).
    read: std::cell::Cell<ReadMarker>,
    /// What the person has seen of the threads' replies (`vox_core::threads::Seen`): a reply folded into its summary is
    /// read only once that summary is on screen or the thread is open.
    seen_threads: RefCell<vox_core::threads::Seen>,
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
    /// The menu's Breakout Rooms, enabled (and shown) while the account may manage them here, so a role changed
    /// from another client shows or hides it (`update_conversation`).
    breakout_rooms: std::cell::OnceCell<gio::SimpleAction>,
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
    /// `vox_core::allowed::Here::silence` says.
    composer_area: std::cell::OnceCell<(adw::Clamp, gtk::Label)>,
    /// Narrow (a phone), Video Call moves from the header into the menu: the menu's section that holds it then.
    header_narrow: std::cell::Cell<bool>,
    video_menu: gio::Menu,
    video_action: std::cell::OnceCell<gio::SimpleAction>,
    /// Add's File… and Poll…, hidden where the person may not send files or make polls (`vox_core::allowed`).
    add_actions: std::cell::OnceCell<(gio::SimpleAction, gio::SimpleAction, gio::SimpleAction)>,
    /// Paste from Clipboard in the Add menu: offered while the clipboard holds an image (`crate::clipboard`) where
    /// files may be sent.
    paste_image: std::cell::OnceCell<gio::SimpleAction>,
    /// The message that had the keyboard's focus when it last left the timeline, for F6 to come back to
    /// (`focus_timeline`).
    last_focused: RefCell<Option<glib::WeakRef<RowObject>>>,
    /// libspelling's checker on the composer, where the system has it (`spelling`).
    spelling: std::cell::OnceCell<crate::spelling::Spelling>,
    /// Messages from others said by a screen reader as they arrive (`say_arrivals`).
    arrivals: RefCell<vox_core::arrivals::Arrivals>,
}

impl ConversationView {
    /// The conversation in the main window.
    pub fn new(window: &Rc<Window>, session: Session, conversation: Conversation) -> Rc<Self> {
        Self::make(window, session, conversation, None)
    }

    /// The conversation in the call window's chat panel, closed until `set_panel_open`; in `host`, the call window.
    pub fn panel(window: &Rc<Window>, session: Session, conversation: Conversation, host: &impl IsA<gtk::Window>) -> Rc<Self> {
        let toasts = adw::ToastOverlay::new();
        // Its own size request, which a breakpoint bin needs: the narrowest the panel goes.
        let bin = adw::BreakpointBin::builder().width_request(300).height_request(200).child(&toasts).build();
        let panel = Panel { host: host.upcast_ref::<gtk::Window>().downgrade(), bin, toasts, open: std::cell::Cell::new(false) };
        Self::make(window, session, conversation, Some(panel))
    }

    fn make(window: &Rc<Window>, session: Session, conversation: Conversation, panel: Option<Panel>) -> Rc<Self> {
        let token = conversation.token.clone();
        let talk = session.talk();
        let (updates, updates_receiver) = async_channel::unbounded::<ConversationEvent>();
        let store = window.store.clone();
        // The panel shows once opened.
        let shown = panel.is_none() && window.window.is_visible() && !window.window.is_suspended();
        let platform = Arc::new(Platform { updates, store: store.clone() });
        let opening = vox_core::conversation::Opening { local_previews: store.settings().local_link_previews, shown };
        // One driver for the main window's view and the panel's, when both show this conversation.
        let driver = window.open_conversations.open(tasks::runtime().handle().clone(), platform, Arc::new(vox_core::session::PathReferences), store.files().clone(), &session, &token, opening);
        // The "New Messages" line as the first view of the conversation placed it.
        let unread_from = driver.line(if conversation.unread_messages > 0 { conversation.last_read_message } else { 0 });
        let read_from = conversation.last_read_message;
        // Opened again where it was left, in this session or before it (the place kept with the cache), unless unread
        // messages open it at their line (`vox_core::reading_place`; a message gone to after opening wins too,
        // `reveal_message`). The panel opens at the newest, as a call's chat is read as it goes.
        window.reading_places.borrow_mut().keep_in(store.files().clone(), &session.account.key());
        let returning = match panel.is_none().then(|| window.reading_places.borrow_mut().open(&token, conversation.unread_messages > 0)) {
            Some(vox_core::reading_place::Opening::Place(place)) => Some((place, false)),
            _ => None,
        };
        let breakout_banner = crate::breakout_rooms::Banner::new(window, &session, &token);
        let call_bar = crate::call_bar::CallBar::new(window, session.client.clone(), &token);
        let host: gtk::Window = panel.as_ref().and_then(|panel| panel.host.upgrade()).unwrap_or_else(|| window.window.clone().upcast());
        let this = Rc::new(ConversationView {
            window: Rc::downgrade(window),
            panel,
            following_draft: std::cell::Cell::new(false),
            session,
            token,
            here: RefCell::new(Here::of(&conversation, &talk)),
            connection_toast: RefCell::new(None),
            conversation: RefCell::new(conversation),
            driver,
            root: adw::ToolbarView::new(),
            title: adw::WindowTitle::new("", ""),
            header_avatar: adw::Avatar::builder().size(32).show_initials(true).accessible_role(gtk::AccessibleRole::Presentation).build(),
            header_dot: crate::util::status_dot(),
            timeline: gtk::ListView::builder().css_classes(["background", "timeline"]).build(),
            rows_model: gio::ListStore::new::<RowObject>(),
            // External rather than Never: a row wider than a phone's window is cut at its end rather than make the
            // whole conversation (its header and composer too) wider than the window.
            scrolled: gtk::ScrolledWindow::builder().vexpand(true).hscrollbar_policy(gtk::PolicyType::External).build(),
            composer: crate::spelling::message_view(6),
            context_bar: gtk::Box::builder().spacing(6).visible(false).margin_start(12).margin_end(12).build(),
            context_label: gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build(),
            context_icon: gtk::Image::from_icon_name("mail-reply-sender-symbolic"),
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
                composer: Context::default(),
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
                jump: None,
                returning,
                filling_gap: false,
                place: None,
                mention_generation: 0,
                mention_offers: HashMap::new(),
                mentions_named: Vec::new(),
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
            place_generation: std::cell::Cell::new(0),
            edge_hold: std::cell::Cell::new(None),
            unread: std::cell::Cell::new((unread_from, false)),
            server_snapshot: std::cell::Cell::new(false),
            unread_before: std::cell::Cell::new(None),
            // Translators: the button that scrolls a conversation down to its newest message.
            jump_down: gtk::Button::builder().icon_name("go-down-symbolic").tooltip_text(tr("Jump to the Newest")).css_classes(["osd", "circular", "jump-down"]).build(),
            jump_revealer: gtk::Revealer::builder().transition_type(gtk::RevealerTransitionType::Crossfade).transition_duration(150).visible(false).build(),
            jump_badge: gtk::Label::builder().css_classes(["jump-badge", "numeric"]).halign(gtk::Align::Center).valign(gtk::Align::Start).visible(false).can_target(false).accessible_role(gtk::AccessibleRole::Presentation).build(),
            thread_pill: gtk::Button::builder().css_classes(["osd", "pill", "thread-pill"]).build(),
            thread_pill_revealer: gtk::Revealer::builder().transition_type(gtk::RevealerTransitionType::Crossfade).transition_duration(150).visible(false).build(),
            unread_threads: RefCell::new(Vec::new()),
            read: std::cell::Cell::new(ReadMarker::new(read_from)),
            seen_threads: RefCell::new(vox_core::threads::Seen::new(read_from)),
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
            find_bar: gtk::SearchBar::new(),
            find_entry: gtk::SearchEntry::builder().placeholder_text(tr("Find in conversation")).hexpand(true).search_delay(300).build(),
            find_position: gtk::Label::builder().css_classes(["dim-label", "numeric"]).width_chars(8).build(),
            find_hits: RefCell::new((Vec::new(), 0)),
            details: std::cell::OnceCell::new(),
            favorite: std::cell::OnceCell::new(),
            archiving: std::cell::OnceCell::new(),
            breakout_rooms: std::cell::OnceCell::new(),
            composer_hint: std::cell::OnceCell::new(),
            participants: RefCell::new(None),
            membership_seen: std::cell::Cell::new(0),
            settings_seen: std::cell::Cell::new(0),
            gone: std::cell::Cell::new(false),
            composer_area: std::cell::OnceCell::new(),
            header_narrow: std::cell::Cell::new(false),
            video_menu: gio::Menu::new(),
            video_action: std::cell::OnceCell::new(),
            add_actions: std::cell::OnceCell::new(),
            paste_image: std::cell::OnceCell::new(),
            last_focused: RefCell::new(None),
            spelling: std::cell::OnceCell::new(),
            arrivals: RefCell::new(vox_core::arrivals::Arrivals::default()),
        });
        {
            // The wait for new messages is shorter while the window shows, and gives up when it shows again; the
            // session's state follows it and the window's focus (`vox_core::attention`): minimised, hidden or closed
            // into the background, the window is not looked at; shown without the focus, a minute later, as Talk web
            // counts a browser tab. The panel shows while it is open in a call window that shows.
            let window = host.clone();
            let follow = glib::clone!(
                #[weak]
                this,
                move |_: &gtk::Window| this.follow_shown()
            );
            let handlers = RefCell::new(vec![window.connect_suspended_notify(follow.clone()), window.connect_visible_notify(follow.clone()), window.connect_is_active_notify(follow)]);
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
            let main_window = host.clone();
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
        crate::heif::start_probe();
        this.build();
        this.restore_draft();
        // The newest messages as last seen show at once, before the view is first drawn: the driver tells them as it
        // opens, before anything from the server.
        if let Ok(update) = updates_receiver.try_recv() {
            this.on_update(update);
        }
        // The view is looked up for each update, so the loop does not keep a closed view alive.
        let weak = Rc::downgrade(&this);
        glib::spawn_future_local(async move {
            while let Ok(update) = updates_receiver.recv().await {
                let Some(this) = weak.upgrade() else { break };
                this.on_update(update);
            }
        });
        this
    }

    /// The conversation with its details panel.
    /// A bar under the conversation's header (the window's connection banner).
    pub fn add_top_bar(&self, bar: &impl IsA<gtk::Widget>) {
        self.root.add_top_bar(bar);
    }

    pub fn widget(&self) -> &adw::BreakpointBin {
        match &self.panel {
            Some(panel) => &panel.bin,
            None => self.details.get().expect("built with the view").widget(),
        }
    }

    /// The call window's chat panel opened or closed: the conversation shows in it, or not.
    pub fn set_panel_open(self: &Rc<Self>, open: bool) {
        let Some(panel) = &self.panel else { return };
        if panel.open.replace(open) == open {
            return;
        }
        self.follow_shown();
        if open {
            // Opened at the newest; what shows reads it.
            self.came_back();
            self.schedule_seen();
        } else {
            self.typing_label.set_label("");
        }
    }

    /// Whether the conversation shows here (the main window shown and not minimised, or the panel open in a call
    /// window that is), and whether that window has the focus.
    fn follow_shown(&self) {
        let window = self.root.root().and_downcast::<gtk::Window>().or_else(|| self.panel.as_ref().and_then(|panel| panel.host.upgrade()));
        let window_shown = window.as_ref().is_some_and(|window| window.is_visible() && !window.is_suspended());
        let open = self.panel.as_ref().is_none_or(|panel| panel.open.get());
        self.driver.set_focused(window.is_some_and(|window| window.is_active()));
        self.driver.set_shown(window_shown && open);
    }

    pub fn send(&self, command: Command) {
        // Writing in the conversation reads it, after Mark Unread from Here too (`ReadMarker::release`).
        if matches!(command, Command::SendText { .. } | Command::SendFile { .. }) {
            self.release_read_hold();
        }
        self.driver.send(command);
    }

    pub fn close(&self) {
        // Not where it no longer shows (the window hid first, having kept it: `leave_place`). The panel keeps no
        // place: it opens at the newest.
        if self.root.is_mapped() && self.panel.is_none() {
            self.leave_place();
        }
        self.save_draft();
        self.clear_staged();
        self.driver.close();
        // Its row shows the draft left here, now that it is closed.
        if let Some(window) = self.window.upgrade() {
            window.refresh_row(&self.token);
        }
    }

    /// Keeps where the timeline is read, for opening the conversation there again, in this session or after a new
    /// start: the message at the view's top and where it is, unless the view is at the newest messages
    /// (`vox_core::reading_place`).
    pub fn leave_place(&self) {
        let Some(window) = self.window.upgrade() else { return };
        let on_screen: Vec<(i64, f64)> = {
            let rows = self.rows_on_screen();
            let state = self.state.borrow();
            rows.iter().map(|(row, top)| (message::built(row).and_then(|widget| state.info.get(&widget).map(|info| info.newest)).unwrap_or(0), f64::from(*top))).collect()
        };
        let place = vox_core::reading_place::left_at(self.stuck.get(), on_screen);
        window.reading_places.borrow_mut().leave(&self.token, place);
    }

    /// Done once the chat's signaling session, closed with the view, has left the conversation (or never joined), for
    /// Quit to wait on: otherwise Talk would list it in the conversation until the session expires.
    pub fn left(&self) -> impl std::future::Future<Output = ()> + 'static {
        self.driver.left()
    }

    pub fn focus_composer(&self) {
        self.composer.grab_focus();
    }

    /// The messages the timeline holds now, threads' replies too: what Go To's message mode finds at once.
    pub fn held_messages(&self) -> Vec<Message> {
        message::held_messages(&self.state.borrow().items).cloned().collect()
    }

    // The keyboard's areas (`crate::areas`).

    /// The view's areas that show, in F6's order: the timeline, the composer unless the conversation is read-only, and
    /// the details while they show.
    pub fn areas(&self) -> Vec<Area> {
        let mut areas = vec![Area::Timeline];
        if self.composer_area.get().is_some_and(|(composer, _)| composer.is_visible()) {
            areas.push(Area::Composer);
        }
        if self.details.get().is_some_and(|details| details.split().shows_sidebar()) {
            areas.push(Area::Details);
        }
        areas
    }

    /// The area `widget` is in: the details panel, the composer with its bars and buttons, or the timeline with the
    /// rest of the view (its header, the find bar, the banners).
    pub fn area_of(&self, widget: &gtk::Widget) -> Option<Area> {
        let within = |ancestor: &gtk::Widget| widget == ancestor || widget.is_ancestor(ancestor);
        if self.details.get().and_then(|details| details.split().sidebar()).is_some_and(|panel| within(&panel)) {
            return Some(Area::Details);
        }
        if self.composer_area.get().is_some_and(|(composer, _)| within(composer.upcast_ref())) {
            return Some(Area::Composer);
        }
        within(self.widget().upcast_ref()).then_some(Area::Timeline)
    }

    /// Gives one of the view's areas the focus, on its place for the keyboard. Whether it took it.
    pub fn focus_area(&self, area: Area) -> bool {
        match area {
            Area::Sidebar => false,
            Area::Timeline => self.focus_timeline(),
            Area::Composer => self.areas().contains(&Area::Composer) && self.composer.grab_focus(),
            // The panel's first control.
            Area::Details => self.details.get().and_then(|details| details.split().sidebar()).is_some_and(|panel| panel.child_focus(gtk::DirectionType::TabForward)),
        }
    }

    /// The timeline's place for the keyboard: the message focused last, while it is on screen; else the newest on
    /// screen. Nothing scrolls.
    fn focus_timeline(&self) -> bool {
        let height = self.scrolled.height() as f32;
        let mut on_screen: Vec<(u32, gtk::Widget, RowObject)> = {
            let state = self.state.borrow();
            state
                .bound
                .iter()
                .filter_map(|(widget, item)| {
                    let item = item.upgrade()?;
                    if !widget.is_drawable() || !item.is_focusable() {
                        return None;
                    }
                    let bounds = widget.compute_bounds(&self.scrolled)?;
                    if bounds.y() + bounds.height() <= 0.0 || bounds.y() >= height {
                        return None;
                    }
                    // The list's own widget for the item, which takes the focus: the box the row's widget is in, then
                    // the item's.
                    let item_widget = widget.parent()?.parent()?;
                    Some((item.position(), item_widget, item.item().and_downcast::<RowObject>()?))
                })
                .collect()
        };
        on_screen.sort_by_key(|(position, _, _)| *position);
        let last = self.last_focused.borrow().as_ref().and_then(|row| row.upgrade());
        let chosen = last.and_then(|last| on_screen.iter().find(|(_, _, row)| *row == last)).or(on_screen.last());
        match chosen {
            Some((_, item_widget, _)) => item_widget.grab_focus(),
            None => self.timeline.grab_focus(),
        }
    }

    /// The row a list item's widget shows.
    fn row_in_item(&self, item_widget: &gtk::Widget) -> Option<RowObject> {
        let widget = item_widget.first_child()?.first_child()?;
        let state = self.state.borrow();
        state.bound.get(&widget)?.upgrade()?.item().and_downcast::<RowObject>()
    }

    /// A key the timeline's focused widget left alone: Escape goes back to the composer, and a key that types a
    /// character goes into it with the focus, kept (`areas::types_into_composer`). Not from a menu open on a message
    /// or a field in one, and not while the conversation is read-only.
    fn timeline_key(&self, controller: &gtk::EventControllerKey, key: gdk::Key, modifiers: gdk::ModifierType) -> glib::Propagation {
        if !self.areas().contains(&Area::Composer) {
            return glib::Propagation::Proceed;
        }
        let Some(focus) = self.timeline.root().and_then(|root| root.focus()) else { return glib::Propagation::Proceed };
        if focus.native() != self.timeline.native() || focus.is::<gtk::Text>() || focus.is::<gtk::TextView>() {
            return glib::Propagation::Proceed;
        }
        let bare = (modifiers & gtk::accelerator_get_default_mod_mask()).is_empty();
        if key == gdk::Key::Escape && bare {
            self.composer.grab_focus();
            return glib::Propagation::Stop;
        }
        if !crate::areas::types_into_composer(key, modifiers) {
            return glib::Propagation::Proceed;
        }
        self.composer.grab_focus();
        // The composer's own handling of the key, so a dead key or an input method composes as it would there.
        if !controller.forward(&self.composer) {
            if let Some(character) = key.to_unicode() {
                self.composer.buffer().insert_at_cursor(&character.to_string());
            }
        }
        glib::Propagation::Stop
    }

    /// Runs one of the conversation's own actions (`conversation.<name>`), as its menu would: for Go To's commands.
    pub fn run_action(&self, name: &str) {
        let _ = self.root.activate_action(&format!("conversation.{name}"), None);
    }

    /// The details panel, for Go To's commands that act through it.
    pub fn details(&self) -> Option<Rc<crate::details::Details>> {
        self.details.get().cloned()
    }

    /// What the person may do here now (`vox_core::allowed::Here`).
    pub fn here(&self) -> Here {
        self.here.borrow().clone()
    }

    /// The conversation as the view has it now.
    pub fn conversation(&self) -> Conversation {
        self.conversation.borrow().clone()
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
        // The line goes before the first message from someone else after this; the message is one. The conversation's
        // other view (the call window's chat, or the main window's) moves it too.
        self.unread.set((id - 1, true));
        self.driver.move_line(id - 1);
        self.move_line();
        self.send(Command::MarkUnreadFrom { id });
    }

    /// The server took the marker Mark Unread from Here put back: the conversation's row shows the server's count,
    /// and a toast says so, with Undo.
    fn marked_unread(self: &Rc<Self>, marker: i64, conversation: Option<Conversation>) {
        let mut read = self.read.get();
        // Marked unread in the conversation's other view: what this one shows does not read it again either, until
        // the person writes here or comes back to it.
        if self.unread_before.get().is_none() {
            read.hold();
        }
        read.moved_back(marker);
        self.read.set(read);
        let Some(window) = self.window.upgrade() else { return };
        window.conversation_marked_unread(&self.token, conversation);
        let Some((before, _)) = self.unread_before.get() else { return };
        let (weak, token) = (Rc::downgrade(self), self.token.clone());
        // Translators: a toast after a conversation was marked unread from a message.
        window.toast_with_undo(tr("Marked unread"), move |window| match weak.upgrade().filter(|view| view.driver.is_open()) {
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
        self.driver.move_line(line);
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

    /// A one-to-one conversation (or one that was): its messages need no names over them.
    pub fn is_one_to_one(&self) -> bool {
        matches!(self.conversation.borrow().kind, ConversationType::OneToOne | ConversationType::FormerOneToOne)
    }

    /// What the person may do to `message` now; `own` when it is the account's.
    pub fn actions(&self, message: &Message, own: bool) -> MessageActions {
        self.here.borrow().message(message, own, vox_core::now_seconds())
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

    /// A toast in the window the view is in: over the panel in the call window.
    pub fn toast(&self, text: &str) {
        match &self.panel {
            Some(panel) => panel.toasts.add_toast(adw::Toast::new(text)),
            None => {
                if let Some(window) = self.window.upgrade() {
                    window.toast(text);
                }
            }
        }
    }

    /// A toast the caller keeps, to dismiss once what it announces is done.
    pub fn add_toast(&self, toast: adw::Toast) {
        match &self.panel {
            Some(panel) => panel.toasts.add_toast(toast),
            None => {
                if let Some(window) = self.window.upgrade() {
                    window.add_toast(toast);
                }
            }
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
        let header = match &self.panel {
            Some(_) => {
                self.add_actions();
                self.build_panel_header()
            }
            None => self.build_header(&conversation),
        };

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
        // Escape goes to the composer, and what is typed goes into it (docs/palette.md, 7). After what the focused
        // widget does with the key itself.
        let typing = gtk::EventControllerKey::new();
        typing.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, key, _, modifiers| this.timeline_key(controller, key, modifiers)
        ));
        self.timeline.add_controller(typing);
        // The message focused as the focus leaves, for F6 to come back to. The list still has it as its focus child
        // while it hears the focus go.
        let focus = gtk::EventControllerFocus::new();
        focus.connect_leave(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                let row = this.timeline.focus_child().and_then(|item| this.row_in_item(&item));
                if row.is_some() {
                    *this.last_focused.borrow_mut() = row.map(|row| row.downgrade());
                }
            }
        ));
        self.timeline.add_controller(focus);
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
                // Older messages are asked for a view's height before the top, as the Mac does, so they are there
                // before the person reaches it and scrolling up goes on through them.
                if up && by_hand && adjustment.value() < adjustment.page_size() {
                    this.load_older();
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
            move |_, _, dy| {
                this.handled.set(Some(std::time::Instant::now()));
                this.wheeled.set(Some(std::time::Instant::now()));
                this.edge_hold.set(None);
                // At the very top a wheel moves nothing, so neither the view's move nor the edge asks for older
                // messages: an older page that landed there while the wheel turned (the edge reached while the page
                // was on its way) would leave the view at the top with nothing more coming.
                if dy < 0.0 && this.scrolled.vadjustment().value() < 1.0 {
                    this.load_older();
                }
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
                if let Some(below) = this.edge_hold.get() {
                    adjustment.set_value(adjustment.upper() - below);
                } else if this.stuck.get() && !this.state.borrow().loading_older && !this.holds_still() {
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
        self.context_bar.append(&self.context_icon);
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
        // Add: a file (Ctrl+O goes straight to the chooser), a poll, a thread, or the message scheduled (Send Later,
        // also by a right click on Send).
        let attach_menu = gio::Menu::new();
        // Translators: the menu of the Add button beside the message field; Thread… starts a thread with a title.
        // Paste from Clipboard: shown while the clipboard holds an image (a picture, or a copied image file).
        for (label, action) in [(tr("File…"), "conversation.attach-file"), (tr("Paste from Clipboard"), "conversation.paste-image"), (tr("Poll…"), "conversation.new-poll"), (tr("Thread…"), "conversation.new-thread")] {
            let item = gio::MenuItem::new(Some(label), Some(action));
            // Not offered where it cannot be done (`show_composer` turns the actions off).
            item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
            attach_menu.append_item(&item);
        }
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
        ring_when_reached_by_keys(&self.composer, &composer_row);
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
        // Bold, italic and struck text, while the composer has the focus. Shortcuts rather than key presses, so the
        // keys follow GTK's matching on any keyboard layout.
        let emphasis = gtk::ShortcutController::new();
        for (accelerator, kind) in crate::shortcuts::EMPHASIS {
            let weak = Rc::downgrade(self);
            let action = gtk::CallbackAction::new(move |_, _| {
                if let Some(this) = weak.upgrade() {
                    this.emphasize(kind);
                }
                glib::Propagation::Stop
            });
            emphasis.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string(accelerator), Some(action)));
        }
        self.composer.add_controller(emphasis);
        // Ctrl+V and the context menu's Paste: a file or a picture on the clipboard waits in the bar above the
        // composer; text is the text view's to paste, as it always was.
        self.composer.connect_paste_clipboard(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |composer| {
                if this.paste(&composer.clipboard(), false) {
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
        self.attach_spelling();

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
        // The pill for threads' new replies, centred on the messages' column at its foot, in the jump button's family.
        let pill_box = gtk::Box::builder().spacing(8).build();
        pill_box.append(&gtk::Box::builder().css_classes(["thread-dot"]).valign(gtk::Align::Center).build());
        pill_box.append(&gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(40).build());
        self.thread_pill.set_child(Some(&pill_box));
        self.thread_pill_revealer.set_child(Some(&self.thread_pill));
        self.thread_pill_revealer.connect_child_revealed_notify(|revealer| {
            if !revealer.reveals_child() {
                revealer.set_visible(false);
            }
        });
        self.thread_pill.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                let first = this.unread_threads.borrow().first().map(|thread| thread.root);
                if let Some(root) = first {
                    this.go_to_thread(root);
                }
            }
        ));
        timeline_overlay.add_overlay(&self.thread_pill_revealer);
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
                if child == this.thread_pill_revealer.upcast_ref::<gtk::Widget>() {
                    let (_, natural) = child.preferred_size();
                    // Never wider than the column leaves beside the jump button's lane on both sides.
                    let lane = crate::message::INSET * 2 + 36;
                    let width = natural.width().min((column.width() as i32 - 2 * lane).max(120));
                    let x = column.x() as i32 + (column.width() as i32 - width) / 2;
                    let y = overlay.height() - crate::message::INSET - natural.height();
                    return Some(gdk::Rectangle::new(x.max(0), y.max(0), width, natural.height()));
                }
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
        let silence = gtk::Label::builder().css_classes(["dim-label"]).wrap(true).justify(gtk::Justification::Center).margin_bottom(12).margin_start(12).margin_end(12).build();
        column.append(&silence);
        let _ = self.composer_area.set((bottom, silence));
        self.show_composer();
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

    /// The main window's header: the conversation's picture, name and subtitle, the call buttons, details and the
    /// menu; and the details panel beside the conversation.
    fn build_header(self: &Rc<Self>, conversation: &Conversation) -> gtk::Widget {
        // The picture left of the name and subtitle, the three centred together, as GNOME's chat apps head a
        // conversation.
        let picture = gtk::Overlay::builder().child(&self.header_avatar).valign(gtk::Align::Center).build();
        picture.add_overlay(&self.header_dot);
        let heading = gtk::Box::builder().spacing(10).build();
        heading.append(&picture);
        heading.append(&self.title);
        self.show_header_picture(conversation);
        let header = adw::HeaderBar::builder().title_widget(&heading).build();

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
        let details = crate::details::Details::new(self, self.window.clone(), conversation, &self.root);
        // Translators: the panel beside a conversation with its participants, shared items and settings.
        let details_button = gtk::ToggleButton::builder().icon_name("vox-sidebar-right-symbolic").tooltip_text(tr("Conversation Details")).build();
        details.split().bind_property("show-sidebar", &details_button, "active").bidirectional().sync_create().build();
        // Closed with the focus in it (its own close, Escape, a shortcut), the panel gives the focus back to the button
        // that opens it, rather than leave it nowhere; closed for a message it went to, the message keeps it.
        details.split().connect_show_sidebar_notify(glib::clone!(
            #[weak]
            details_button,
            move |split| {
                if split.shows_sidebar() {
                    return;
                }
                let Some(sidebar) = split.sidebar() else { return };
                if split.root().and_then(|root| root.focus()).is_some_and(|focus| focus.is_ancestor(&sidebar)) {
                    details_button.grab_focus();
                }
            }
        ));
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
        let section = gio::Menu::new();
        // Translators: the conversation's menu, shown to those who may manage breakout rooms there.
        let item = gio::MenuItem::new(Some(tr("Breakout Rooms")), Some("conversation.breakout-rooms"));
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        section.append_item(&item);
        menu.append_section(None, &section);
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
        header.upcast()
    }

    /// The call window's chat panel's header: "Chat", as the call window's own header names the conversation. A
    /// phone's width is the panel's own: no hover toolbar beside bubbles, as in a narrow main window.
    fn build_panel_header(self: &Rc<Self>) -> gtk::Widget {
        let Some(panel) = &self.panel else { return gtk::Box::new(gtk::Orientation::Horizontal, 0).upcast() };
        panel.toasts.set_child(Some(&self.root));
        // Translators: the title of the call window's side panel with the call's conversation: its messages and the
        // message field.
        let header = adw::HeaderBar::builder().title_widget(&adw::WindowTitle::new(tr_in("noun", "Chat"), "")).build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 450sp").expect("a valid condition"));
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
        panel.bin.add_breakpoint(narrow);
        header.upcast()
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
        // Paste from Clipboard: the clipboard's image onto the shelf above the composer, as Ctrl+V puts it.
        let paste_image = gio::SimpleAction::new("paste-image", None);
        paste_image.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                this.paste(&this.composer.clipboard(), true);
            }
        ));
        group.add_action(&paste_image);
        let _ = self.paste_image.set(paste_image);
        let weak = Rc::downgrade(self);
        crate::clipboard::follow(move |_| {
            let Some(this) = weak.upgrade() else { return false };
            this.offer_paste_image();
            true
        });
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
                let view = Rc::downgrade(&this);
                // Made, the timeline goes to its foot, where the poll comes, as a sent message's does.
                crate::poll_dialog::create(this.session.client.clone(), this.token.clone(), root, move || {
                    if let Some(view) = view.upgrade() {
                        view.jump_to_foot();
                    }
                });
            }
        ));
        group.add_action(&new_poll);
        let new_thread = gio::SimpleAction::new("new-thread", None);
        new_thread.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| crate::threads_panel::start(&this)
        ));
        group.add_action(&new_thread);
        let _ = self.add_actions.set((attach_file.clone(), new_poll.clone(), new_thread.clone()));
        self.show_composer();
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
                crate::threads_panel::show(&this);
            }
        ));
        group.add_action(&threads);
        let breakout_rooms = gio::SimpleAction::new("breakout-rooms", None);
        breakout_rooms.set_enabled(crate::breakout_rooms::can_manage(&self.session, &self.conversation.borrow()));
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
        let _ = self.breakout_rooms.set(breakout_rooms);
        self.root.insert_action_group("conversation", Some(&group));
    }

    fn on_update(self: &Rc<Self>, update: ConversationEvent) {
        match update {
            ConversationEvent::Timeline(snapshot) => self.render(snapshot),
            ConversationEvent::Preview { id, state } => {
                self.state.borrow_mut().previews.insert(id, state.clone());
                let slot = self.state.borrow().preview_slots.get(&id).and_then(|weak| weak.upgrade());
                if let (Some(slot), Some(PreviewState::Ready(preview))) = (slot, state) {
                    message::fill_preview(self, &slot, &preview);
                }
            }
            ConversationEvent::Problem(text) => self.problem(text),
            ConversationEvent::ProblemOver(text) => {
                let shown = self.connection_toast.borrow_mut().take_if(|(shown, _)| *shown == text);
                if let Some((_, toast)) = shown {
                    toast.dismiss();
                }
                if let Some(window) = self.window.upgrade() {
                    window.server_answered();
                }
            }
            ConversationEvent::Changed(conversation) => {
                if let Some(window) = self.window.upgrade() {
                    window.apply_conversation(*conversation);
                }
            }
            ConversationEvent::Done(text) => self.toast(text),
            ConversationEvent::Progress { reference_id, done, total } => {
                let bar = self.state.borrow().progress_bars.get(&reference_id).and_then(|weak| weak.upgrade());
                if let (Some(bar), true) = (bar, total > 0) {
                    bar.set_fraction(done as f64 / total as f64);
                    bar.set_visible(true);
                }
            }
            ConversationEvent::Gone => self.gone(),
            ConversationEvent::SignedOut => {
                if let Some(window) = self.window.upgrade() {
                    window.signed_out_by_server();
                }
            }
            ConversationEvent::Typing(line) => self.typing_label.set_label(&line),
            ConversationEvent::MarkedUnread { marker, conversation } => self.marked_unread(marker, conversation.map(|conversation| *conversation)),
            ConversationEvent::MarkUnreadFailed => self.take_back_unread(false),
            ConversationEvent::Revealed { id, found } => self.revealed(id, found),
            ConversationEvent::TakenBack { text, reply_to, reply_from } => self.edit_taken_back(&text, reply_to, reply_from),
            ConversationEvent::EditFailed { id, text, reason } => self.edit_refused(id, &text, &reason),
            ConversationEvent::Draft(draft) => self.follow_draft(&draft),
            ConversationEvent::Line(after) => {
                self.unread.set((after, true));
                self.move_line();
            }
            ConversationEvent::Read { marker } => {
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
        let older_page = self.state.borrow().loading_older;
        let cached = snapshot.cached;
        let place = if snapshot.filled_gap { self.state.borrow_mut().place.take() } else { None };
        // Where the rows on screen are before the change, to keep them there (`hold_view`), unless the view goes
        // somewhere of its own (below).
        let on_screen = self.rows_on_screen();
        if older_page {
            // An older page: the rows on screen stay where they are, as the list view keeps the row it shows at the
            // place it shows it while rows come in above (DESIGN.md, "The timeline"). Nothing scrolls to a row: the
            // first, which older messages were asked for at, is the day's heading or the "New Messages" line, and
            // stays first. A fling under way would undo it, as GTK's deceleration sets the view's place from where
            // the fling started, the rows that came in above not counted (the view jumped up by the page's height):
            // it stops where the page lands.
            self.scrolled.set_kinetic_scrolling(false);
            self.scrolled.set_kinetic_scrolling(true);
            // At the very top the list keeps the top in view, the new rows under it: the place is kept by the
            // distance to the foot instead, then by the rows that were on screen.
            let adjustment = self.scrolled.vadjustment();
            if adjustment.value() < 1.0 {
                self.hold_at_edge(adjustment.upper() - adjustment.value(), on_screen.clone());
            }
        }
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
        if !cached && !self.server_snapshot.replace(true) {
            self.settle_place();
        }
        self.hold_arrivals(cached);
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
        let returned = !jumped && self.go_back_to_place(cached);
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
        let goes_elsewhere = place.is_some() || older_page || line.is_some() || jumped || returned || self.placing_line.get();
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

    /// Keeps the view `below` from the list's foot over the next frames, while an older page that landed at the very
    /// top is laid out (`edge_hold`), and then the lowest message of `rows` (on screen before, with where its top
    /// was) where it was: the first may lose height at its top (the sender's name, as the page continues their run).
    /// The person scrolling ends it sooner.
    fn hold_at_edge(self: &Rc<Self>, below: f64, rows: Vec<(RowObject, f32)>) {
        self.edge_hold.set(Some(below));
        let messages: Vec<(RowObject, f32)> = {
            let state = self.state.borrow();
            rows.into_iter().filter(|(row, _)| message::built(row).and_then(|widget| state.info.get(&widget).map(|info| info.newest > 0)).unwrap_or(false)).collect()
        };
        let weak = Rc::downgrade(self);
        let frames = std::cell::Cell::new(10);
        self.timeline.add_tick_callback(move |_, _| {
            let Some(this) = weak.upgrade() else { return glib::ControlFlow::Break };
            frames.set(frames.get() - 1);
            if frames.get() == 0 || this.edge_hold.get().is_none() {
                this.edge_hold.set(None);
                return glib::ControlFlow::Break;
            }
            let moved = messages.iter().rev().find_map(|(row, top)| {
                let widget = message::built(row).filter(|widget| widget.is_drawable())?;
                this.position_of(row)?;
                Some(widget.compute_bounds(&this.scrolled)?.y() - top)
            });
            if let Some(moved) = moved.filter(|moved| moved.abs() >= 0.5) {
                let adjustment = this.scrolled.vadjustment();
                adjustment.set_value(adjustment.value() + f64::from(moved));
                this.edge_hold.set(Some(adjustment.upper() - adjustment.value()));
            }
            glib::ControlFlow::Continue
        });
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

    /// One's own messages' marks, sent or read by everyone, as the server last said, on one's newest message alone
    /// (`vox_core::rows::state_shown_on`); a row whose mark changed or moved has its item's label changed with it.
    fn update_states(&self) {
        let state = self.state.borrow();
        let read = state.last_common_read;
        let shown_on = vox_core::rows::state_shown_on(&state.items, self.own_user());
        for (widget, info) in &state.info {
            let Some((id, image)) = &info.status else { continue };
            let Some(image) = image.upgrade() else { continue };
            let before = (image.icon_name(), image.is_visible());
            message::set_status(&image, read.is_some_and(|read| *id <= read));
            image.set_visible(shown_on == Some(*id));
            if (image.icon_name(), image.is_visible()) != before {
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

    /// A dialog over the window closed (Go To): what shows now is looked at, as when the window comes to the front.
    pub fn look_again(self: &Rc<Self>) {
        self.schedule_seen();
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
            let (on_screen, keys) = self.on_screen();
            let (threads_changed, foot) = {
                let state = self.state.borrow();
                let mut seen = self.seen_threads.borrow_mut();
                let changed = seen.see_rows(&state.items, keys.iter().map(String::as_str));
                // At the foot, everything shown on its own is seen, and a thread's folded replies as far as the thread
                // was seen (`vox_core::threads::newest_at_foot`).
                let foot = if self.stuck.get() { vox_core::threads::newest_at_foot(&state.items, &seen) } else { 0 };
                (changed, foot)
            };
            let mut read = self.read.get();
            if read.see(on_screen.max(foot)) {
                self.read.set(read);
            }
            if threads_changed {
                self.redraw();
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

    /// What is on screen: the newest message of the rows whose foot shows (or that fill the view), and those rows'
    /// keys, which say which threads' summaries and replies were seen (`vox_core::threads::Seen::see_rows`).
    fn on_screen(&self) -> (i64, Vec<String>) {
        let state = self.state.borrow();
        let height = self.scrolled.height() as f32;
        let mut newest = 0;
        let mut keys = Vec::new();
        for (widget, item) in &state.bound {
            let Some(info) = state.info.get(widget).filter(|info| info.newest > 0) else { continue };
            // Rows kept bound outside the view are not drawn, and keep the place they last had.
            if !widget.is_drawable() {
                continue;
            }
            let Some(bounds) = widget.compute_bounds(&self.scrolled) else { continue };
            let (top, bottom) = (bounds.y(), bounds.y() + bounds.height());
            let foot_shows = bottom > 8.0 && bottom <= height + 2.0;
            let fills = top < height && bottom > 0.0 && bounds.height() >= height;
            if foot_shows || fills {
                newest = newest.max(info.newest);
                if let Some(row) = item.upgrade().and_then(|item| item.item()).and_downcast::<RowObject>() {
                    keys.push(message::key(&row));
                }
            }
        }
        (newest, keys)
    }

    /// The pill at the foot and the details' Threads row follow the threads with new replies, as the last layout
    /// counted them (`message::layout`).
    pub fn set_unread_threads(&self, unread: Vec<vox_core::threads::Unread>) {
        let line = vox_core::threads::attention_line(&unread);
        let total: u32 = unread.iter().map(|thread| thread.replies).sum();
        self.unread_threads.replace(unread);
        if let Some(label) = self.thread_pill.child().and_then(|child| child.last_child()).and_downcast::<gtk::Label>() {
            label.set_label(line.as_deref().unwrap_or(""));
        }
        if let Some(line) = &line {
            self.thread_pill.set_tooltip_text(Some(tr("Go to the Thread")));
            self.thread_pill.update_property(&[gtk::accessible::Property::Label(line)]);
            self.thread_pill_revealer.set_visible(true);
        }
        self.thread_pill_revealer.set_reveal_child(line.is_some());
        // Room under the messages for the pill, so it never covers the newest one: the view at the foot stays there.
        let room = if line.is_some() { self.thread_pill.preferred_size().1.height().max(36) + crate::message::INSET } else { 0 };
        self.scrolled.set_margin_bottom(room);
        if let Some(details) = self.details.get() {
            details.set_thread_unread(total);
        }
        // The call window's chat panel leaves the list's row to the main window's view, whose count its own would
        // contradict (each view keeps what it has seen).
        if let (None, Some(window)) = (&self.panel, self.window.upgrade()) {
            window.threads_unread(&self.token, total);
        }
    }

    /// The threads with new replies, by their first messages, and how many each has: for the threads list's rows.
    pub fn unread_threads(&self) -> Vec<vox_core::threads::Unread> {
        self.unread_threads.borrow().clone()
    }

    /// What has been seen of the threads, for the layout.
    pub fn seen_threads(&self) -> std::cell::Ref<'_, vox_core::threads::Seen> {
        self.seen_threads.borrow()
    }

    /// The thread view shows a thread up to this reply: its summary no longer counts it as new. The conversation's read
    /// marker does not move for it, as the timeline may hold unread messages before it.
    pub fn saw_thread(self: &Rc<Self>, root: i64, up_to: i64) {
        if self.seen_threads.borrow_mut().see(root, up_to) {
            self.redraw();
            self.schedule_seen();
        }
    }

    /// The pill's click: the thread's summary gone to, highlighted, and the thread opened there, its newest replies
    /// under it, where they are seen.
    pub fn go_to_thread(self: &Rc<Self>, root: i64) {
        // The person's own move: the place the conversation opened at no longer wins over it.
        self.handled.set(Some(std::time::Instant::now()));
        self.state.borrow_mut().returning = None;
        self.send(Command::OpenThread { id: root, open: true });
        if !self.scroll_to_key(&format!("t{root}")) {
            self.reveal_message(root, None);
        }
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
        // A thread's folded replies are not below: the summary and the pill at the foot say them.
        let count = {
            let state = self.state.borrow();
            vox_core::timeline::count_unread(vox_core::rows::shown_messages(&state.items), seen, self.own_user())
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
            // What shows now is read. Where the view moved, its move looks too; in a conversation that fits in the
            // view it cannot move, and the last look was before the rows were laid out, which read nothing: the
            // conversation stayed unread until something moved (seen after opening one from Go To).
            if !this.placing_line.get() {
                this.schedule_seen();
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

    /// Back to the newest: everything on the way counts as seen. Also where a poll or a thread was just made, so it
    /// shows as it comes, as a sent message does.
    pub fn jump_to_foot(&self) {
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
                // As the menu's Edit has it: mentions as `@id`, never the raw `{mention-user1}` placeholders; only
                // where it may still be edited (`vox_core::allowed`).
                if let Some(message) = self.last_own_message().filter(|message| self.actions(message, true).edit) {
                    self.start_edit(message.id, &composer::editable_text(&message));
                }
                glib::Propagation::Stop
            }
            gdk::Key::Escape => {
                // The mention list took its Escape above.
                let escape = composer::escape(false, !self.staged.borrow().is_empty(), &self.state.borrow().composer);
                match escape {
                    Escape::Shelf => self.clear_staged(),
                    Escape::Context => self.clear_context(),
                    Escape::Mentions | Escape::Nothing => return glib::Propagation::Proceed,
                }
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
        let text = self.composer_text();
        let has_staged = !self.staged.borrow().is_empty();
        let submission = self.state.borrow_mut().composer.submit(&text, has_staged);
        let files_sent = submission.shelf && self.send_staged(submission.files_reply_to, submission.files_reply_from.clone());
        self.show_context();
        let (reply_to, editing) = match submission.text {
            Submit::Nothing => {
                if files_sent {
                    self.jump_to_foot();
                }
                return;
            }
            Submit::Edit { id, text } => {
                self.send(Command::Edit { id, text });
                (None, true)
            }
            Submit::Send { text, reply_to, reply_from } => {
                self.send(Command::SendText { text, reply_to, reply_from });
                (reply_to, false)
            }
        };
        // A reply into a thread open in place waits under it (`Entry::ThreadPending`): the view stays there.
        let into_open_thread = reply_to.is_some_and(|id| self.in_open_thread(id));
        self.composer.buffer().set_text("");
        self.save_draft();
        self.driver.typed(false);
        // An edit stays where its message is, so the person sees it change.
        if !into_open_thread && !editing {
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
        let menu = gio::Menu::new();
        let soon = gio::Menu::new();
        let morning = crate::util::morning_in(1);
        // Translators: the menu of the send button that schedules a message: in an hour, or tomorrow morning; {time}
        // is 9 o'clock in the desktop's clock format ("9:00", "9:00 AM").
        for (label, when) in [(tr("Send in an Hour").to_string(), vox_core::send_later::in_an_hour(vox_core::now_seconds())), (fill(tr("Send Tomorrow at {time}"), &[("time", &crate::util::clock(morning))]), morning)] {
            soon.append_item(&crate::menus::item(&label, "later.send", Some(&when.to_variant())));
        }
        menu.append_section(None, &soon);
        let custom = gio::Menu::new();
        // Translators: the last item of the send button's scheduling menu: a dialog to choose the day and the time.
        custom.append(Some(tr("Custom Time…")), Some("later.custom"));
        menu.append_section(None, &custom);
        let actions = gio::SimpleActionGroup::new();
        let schedule = gio::SimpleAction::new("send", Some(glib::VariantTy::INT64));
        let weak = Rc::downgrade(self);
        schedule.connect_activate(move |_, parameter| {
            if let (Some(this), Some(when)) = (weak.upgrade(), parameter.and_then(|parameter| parameter.get::<i64>())) {
                this.schedule(when);
            }
        });
        actions.add_action(&schedule);
        let custom = gio::SimpleAction::new("custom", None);
        let weak = Rc::downgrade(self);
        custom.connect_activate(move |_, _| {
            if let Some(this) = weak.upgrade() {
                crate::send_later_dialog::show(&this);
            }
        });
        actions.add_action(&custom);
        let popover = crate::menus::popover(send, &menu, "later", &actions);
        crate::menus::show(&popover, at);
    }

    /// New messages from others, said by a screen reader once a burst has gathered (`vox_core::arrivals`): while the
    /// conversation shows and the window has the focus.
    fn hold_arrivals(self: &Rc<Self>, cached: bool) {
        let first = {
            let state = self.state.borrow();
            self.arrivals.borrow_mut().hold(message::held_messages(&state.items), self.own_user(), cached, self.says_arrivals(), crate::heif::shows_as_picture)
        };
        if first {
            glib::timeout_add_local_once(vox_core::arrivals::GATHER, glib::clone!(
                #[weak(rename_to = this)]
                self,
                move || this.say_arrivals()
            ));
        }
    }

    /// Whether arrivals are said now: the conversation shows in the window that has the focus.
    fn says_arrivals(&self) -> bool {
        self.root.is_mapped() && self.root.root().and_downcast::<gtk::Window>().is_some_and(|window| window.is_active())
    }

    /// Says the burst gathered, at a low priority so it waits for what the screen reader is saying; forgotten where
    /// the window lost the focus meanwhile, or where the conversation's row in the sidebar has the focus: the screen
    /// reader reads that row's new last message itself, and would say it twice.
    fn say_arrivals(&self) {
        let row_focused = self.window.upgrade().is_some_and(|window| window.row_focused(&self.token));
        if !self.says_arrivals() || row_focused {
            self.arrivals.borrow_mut().forget();
            return;
        }
        let said = self.arrivals.borrow_mut().take();
        if let Some(said) = said {
            self.root.upcast_ref::<gtk::Widget>().announce(&said, gtk::AccessibleAnnouncementPriority::Low);
        }
    }

    /// Spell checking in the composer, where the system has libspelling (`spelling::attach_kept`).
    fn attach_spelling(self: &Rc<Self>) {
        let Some(window) = self.window.upgrade() else { return };
        if let Some(spelling) = crate::spelling::attach_kept(&window, &self.composer, true) {
            let _ = self.spelling.set(spelling);
        }
    }

    /// Check Spelling switched in Preferences.
    pub fn set_spell_checking(&self, enabled: bool) {
        if let Some(spelling) = self.spelling.get() {
            spelling.set_enabled(enabled);
        }
    }

    /// The composer's spell checking as the settings have it now, after Check Spelling or the language was changed
    /// in another text view's menu (Scheduled Messages' editor).
    pub fn follow_spelling(&self, settings: &vox_linux::store::Settings) {
        if let Some(spelling) = self.spelling.get() {
            spelling.follow(settings.check_spelling, &settings.spelling_language);
        }
    }

    /// The composer's keys for emphasis (Ctrl+B, Ctrl+I, Ctrl+Shift+X; `shortcuts::EMPHASIS`): Talk's Markdown marks
    /// around the selection, or around the caret, as one step that Undo takes back.
    fn emphasize(&self, emphasis: composer::Emphasis) {
        let buffer = self.composer.buffer();
        let (start, end) = buffer.selection_bounds().map(|(start, end)| (start.offset(), end.offset())).unwrap_or((buffer.cursor_position(), buffer.cursor_position()));
        let mark = emphasis.mark();
        buffer.begin_user_action();
        // The end first, so the start's offset still holds.
        buffer.insert(&mut buffer.iter_at_offset(end), mark);
        buffer.insert(&mut buffer.iter_at_offset(start), mark);
        let (from, to) = emphasis.selection_after(start as usize, end as usize);
        buffer.select_range(&buffer.iter_at_offset(from as i32), &buffer.iter_at_offset(to as i32));
        buffer.end_user_action();
    }

    /// The composer's text scheduled for `at`: Talk sends it then, and the composer empties once the server has it.
    pub fn schedule(self: &Rc<Self>, at: i64) {
        let text = self.composer_text().trim().to_string();
        // A private reply's quote is of another conversation, which a scheduled message cannot carry: its text goes
        // alone (ROADMAP.md).
        let reply_to = self.state.borrow().composer.reply_to().filter(|_| self.state.borrow().composer.reply_from().is_none());
        let message = vox_core::talk_api::scheduled::NewScheduledMessage { message: text, send_at: at, reply_to, ..Default::default() };
        let client = self.session.client.clone();
        let token = self.token.clone();
        tasks::run(async move { client.schedule_message(&IntentTicket::person(), &token, &message).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| match result {
                Ok(_) => {
                    this.composer.buffer().set_text("");
                    this.clear_context();
                    this.save_draft();
                    this.toast(&crate::util::scheduled_for(at));
                }
                // The text stays in the composer, so nothing typed is lost.
                Err(error) => this.toast(&vox_core::failure::say(vox_core::failure::Action::Schedule, &error)),
            }
        ));
    }

    pub fn start_reply(self: &Rc<Self>, message: &Message) {
        let text = vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters);
        let label = vox_core::drafts::reply_label(&message.actor_display_name, &text);
        self.state.borrow_mut().composer.start_reply(message.id, label);
        self.show_context();
        self.composer.grab_focus();
        self.save_draft();
    }

    /// Reply Privately from a message's menu: the one-to-one with its author opened or made, and the reply started
    /// there ([`reply_privately`]).
    pub fn reply_privately(self: &Rc<Self>, message: &Message) {
        if let Some(window) = self.window() {
            reply_privately(&window, &self.session.client, vox_core::private_reply::PrivateReply::of(message));
        }
    }

    /// A message of another conversation (a private reply's quote): that conversation opened at it.
    pub fn open_message_elsewhere(&self, token: &str, id: i64) {
        if let Some(window) = self.window() {
            crate::palette::open_message(&window, token, id, None);
        }
    }

    /// Reply Privately, in this one-to-one: a reply to the author's message in the group conversation it names.
    pub fn start_private_reply(self: &Rc<Self>, reply: &vox_core::private_reply::PrivateReply) {
        self.state.borrow_mut().composer.start_private_reply(reply.message_id, reply.from.clone(), reply.label.clone());
        self.show_context();
        self.composer.grab_focus();
        self.save_draft();
    }

    /// Whether the composer is free for a pending message taken back: nothing typed, pasted, or being edited there.
    pub fn composer_is_free(&self) -> bool {
        self.composer_text().trim().is_empty() && self.staged.borrow().is_empty() && self.state.borrow().composer.editing.is_none()
    }

    /// Edit on a pending or failed message: its text in the composer, replying to what it replied to, to send again.
    fn edit_taken_back(self: &Rc<Self>, text: &str, reply_to: Option<i64>, reply_from: Option<String>) {
        if !self.composer_is_free() {
            // Typed into meanwhile: what was typed stays, and the taken-back text goes on after it, so nothing is lost.
            let buffer = self.composer.buffer();
            buffer.insert(&mut buffer.end_iter(), &format!("\n{text}"));
            self.composer.grab_focus();
            return;
        }
        self.clear_context();
        if let (Some(id), Some(from)) = (reply_to, reply_from) {
            // A private reply: the message it answers is in the group, so the bar names it without its text.
            self.state.borrow_mut().composer.start_private_reply(id, from, String::new());
            self.show_context();
        } else if let Some(id) = reply_to {
            let message = self.state.borrow().items.iter().find_map(|item| match item {
                Item::Message(message) if message.id == id => Some((**message).clone()),
                _ => None,
            });
            match message {
                Some(message) => self.start_reply(&message),
                None => {
                    self.state.borrow_mut().composer.start_reply(id, String::new());
                    self.show_context();
                }
            }
        }
        self.composer.buffer().set_text(text);
        self.composer.grab_focus();
    }

    /// An edit the server refused: back in the composer to try again where the composer is free; where the person
    /// typed something else meanwhile, that stays, and the edit's text is a toast's Copy Text away.
    fn edit_refused(self: &Rc<Self>, id: i64, text: &str, reason: &str) {
        // Translators: a toast when the server refused an edit; Copy Text keeps what was typed. {reason} is why.
        let said = fill(tr("The edit was not saved: {reason}."), &[("reason", &reason)]);
        if self.composer_is_free() && self.here.borrow().write.usable() {
            self.start_edit(id, text);
            self.toast(&said);
            return;
        }
        let Some(window) = self.window.upgrade() else { return };
        let toast = adw::Toast::builder().title(said).button_label(tr("Copy Text")).timeout(10).build();
        let (composer, text) = (self.composer.downgrade(), text.to_string());
        toast.connect_button_clicked(move |_| {
            if let Some(composer) = composer.upgrade() {
                composer.clipboard().set_text(&text);
            }
        });
        window.add_toast(toast);
    }

    pub fn start_edit(self: &Rc<Self>, id: i64, text: &str) {
        self.state.borrow_mut().composer.start_edit(id);
        self.show_context();
        self.composer.buffer().set_text(text);
        self.composer.grab_focus();
    }

    fn clear_context(&self) {
        let was_editing = self.state.borrow_mut().composer.clear();
        self.context_bar.set_visible(false);
        if was_editing {
            self.composer.buffer().set_text("");
        }
        self.update_send_button();
    }

    /// The bar above the composer as the reply or the edit has it: a reply's arrow, or a pencil while editing.
    fn show_context(&self) {
        let bar = self.state.borrow().composer.bar();
        self.context_bar.set_visible(bar.is_some());
        if let Some(bar) = bar {
            self.context_label.set_label(&bar);
        }
        let editing = self.state.borrow().composer.editing.is_some();
        self.context_icon.set_icon_name(Some(if editing { "document-edit-symbolic" } else { "mail-reply-sender-symbolic" }));
        self.update_send_button();
    }

    fn last_own_message(&self) -> Option<Message> {
        composer::last_own_message(&self.state.borrow().items, &self.session.account.user_id).cloned()
    }

    /// A reply restored from a draft without its name: named once the message it answers is among those loaded.
    fn name_reply(&self) {
        let Some(id) = self.state.borrow().composer.reply.as_ref().filter(|reply| reply.label.is_empty()).map(|reply| reply.id) else { return };
        let found = self.state.borrow().items.iter().find_map(|item| match item {
            Item::Message(message) if message.id == id => Some(vox_core::drafts::reply_label(&message.actor_display_name, &vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters))),
            _ => None,
        });
        if let Some(label) = found {
            let named = self.state.borrow_mut().composer.name_reply(id, label);
            if named {
                self.show_context();
                self.save_draft();
            }
        }
    }

    fn restore_draft(self: &Rc<Self>) {
        // The draft as the conversation's other view has it, where one is open (the call window's chat beside the main
        // window), else the one kept.
        if let Some(draft) = self.driver.draft().or_else(|| self.store.load(&self.session.account.key(), &self.token)) {
            // The reply first: setting the text saves the draft, which would otherwise be kept without it. Named as
            // the draft kept it; a draft kept without its name has it once the message it answers is loaded
            // (`name_reply`). Linux keeps mentions as text; their names stay for the draft.
            let (context, _) = Context::from_draft(&draft);
            {
                let mut state = self.state.borrow_mut();
                state.composer = context;
                state.mentions_named = draft.mentions.clone();
            }
            self.show_context();
            self.composer.buffer().set_text(&draft.text);
        }
    }

    fn save_draft(&self) {
        let Ok(state) = self.state.try_borrow() else { return };
        // None while editing: an edit is not a new message's draft. Mentions put in from the list keep their names.
        let parts = composer::parts_of(&self.composer_text(), &state.mentions_named);
        let Some(draft) = state.composer.draft(&parts) else { return };
        drop(state);
        self.store.save(&self.session.account.key(), &self.token, &draft);
        if !self.following_draft.get() {
            self.driver.set_draft(draft);
        }
    }

    /// The conversation's other view changed the draft: this composer follows, its text and the reply being written,
    /// unless an edit is being written here (an edit is no draft, and stays in its view).
    fn follow_draft(self: &Rc<Self>, draft: &vox_core::drafts::Draft) {
        if self.state.borrow().composer.editing.is_some() {
            return;
        }
        let parts = composer::parts_of(&self.composer_text(), &self.state.borrow().mentions_named);
        if self.state.borrow().composer.draft(&parts).as_ref() == Some(draft) {
            return;
        }
        self.following_draft.set(true);
        let (context, _) = Context::from_draft(draft);
        {
            let mut state = self.state.borrow_mut();
            state.composer = context;
            state.mentions_named = draft.mentions.clone();
        }
        self.show_context();
        if self.composer_text() != draft.text {
            let buffer = self.composer.buffer();
            buffer.set_text(&draft.text);
            buffer.place_cursor(&buffer.end_iter());
        }
        self.following_draft.set(false);
        self.name_reply();
        self.update_send_button();
    }

    pub fn choose_file(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::builder().title(tr("Attach File")).build();
        let parent = self.root.root().and_downcast::<gtk::Window>();
        dialog.open_multiple(parent.as_ref(), None::<&gio::Cancellable>, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                // The keys go on in the composer. Left on the Add button, as the menu leaves them, a Return that came
                // after the dialog closed (pressed twice, or held) opened the menu again, and the next one a second
                // Attach File dialog, which took what was typed next.
                this.focus_composer();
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
    /// above the composer. `false` leaves the paste to the text view. `image`: Paste from Clipboard, which takes the
    /// picture though the clipboard holds text beside it (a browser's image copied with its address).
    fn paste(self: &Rc<Self>, clipboard: &gdk::Clipboard, image: bool) -> bool {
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
        if types.contains_type(gdk::Texture::static_type()) && (image || !types.contains_type(glib::Type::STRING)) {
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
                let (reply_to, reply_from) = { let state = this.state.borrow(); (state.composer.reply_to(), state.composer.reply_from()) };
                if this.send_staged(reply_to, reply_from) {
                    this.clear_context();
                }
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

    /// Sends what waits in the bar, in the order it was pasted, the first replying to `reply_to`. Whether there was
    /// anything.
    fn send_staged(self: &Rc<Self>, reply_to: Option<i64>, reply_from: Option<String>) -> bool {
        let staged = self.staged.take();
        if staged.is_empty() {
            return false;
        }
        for (at, (path, _)) in staged.into_iter().enumerate() {
            let (reply_to, reply_from) = if at == 0 { (reply_to, reply_from.clone()) } else { (None, None) };
            self.send_file_replying(path, reply_to, reply_from);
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
        // A check mark while editing, as the edit replaces the message rather than sending a new one.
        let editing = self.state.try_borrow().map(|state| state.composer.editing.is_some()).unwrap_or(false);
        // Translators: the send button's tooltip while editing a message: it saves the edit.
        let (icon, name) = if editing { ("object-select-symbolic", tr("Save Edit")) } else { ("vox-send-symbolic", tr("Send")) };
        if self.send_button.icon_name().as_deref() != Some(icon) {
            self.send_button.set_icon_name(icon);
            self.send_button.set_tooltip_text(Some(name));
            self.send_button.update_property(&[gtk::accessible::Property::Label(name)]);
        }
    }

    /// Text put into the composer at its cursor, with a space before it when it would run on from a word.
    fn insert_into_composer(&self, text: &str) {
        let buffer = self.composer.buffer();
        let cursor = buffer.iter_at_mark(&buffer.get_insert());
        let mut before = cursor;
        let before = before.backward_char().then(|| before.char());
        buffer.insert_at_cursor(&composer::spaced(before, text));
        self.composer.grab_focus();
    }

    /// Sends a file (chosen, dropped or pasted), and brings the view to the foot where it waits, as sending text does.
    /// A chosen or dropped file takes the reply being written, and ends it.
    fn send_file(self: &Rc<Self>, path: std::path::PathBuf) {
        let (reply_to, reply_from) = { let state = self.state.borrow(); (state.composer.reply_to(), state.composer.reply_from()) };
        self.send_file_replying(path, reply_to, reply_from);
        self.clear_context();
    }

    fn send_file_replying(self: &Rc<Self>, path: std::path::PathBuf, reply_to: Option<i64>, reply_from: Option<String>) {
        let into_open_thread = reply_to.is_some_and(|id| self.in_open_thread(id));
        let name = path.file_name().map(|name| name.to_string_lossy().to_string()).unwrap_or_else(|| "file".into());
        self.send(Command::SendFile { source: path.to_string_lossy().to_string(), name, reply_to, reply_from });
        if !into_open_thread {
            self.jump_to_foot();
        }
    }

    // Mentions: `@` and a few letters ask the server who matches.

    /// The word after an `@` at the caret (the core's rule), and where its `@` is.
    fn mention_query(&self) -> Option<(String, gtk::TextIter)> {
        let buffer = self.composer.buffer();
        let cursor = buffer.iter_at_mark(&buffer.get_insert());
        let query = composer::mention_query(&buffer.text(&buffer.start_iter(), &cursor, false))?;
        let mut start = cursor;
        start.backward_chars(query.chars().count() as i32 + 1);
        Some((query, start))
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
        let own_user = self.session.account.user_id.clone();
        // Oneself left out (the core's rule).
        tasks::run(async move { composer::mention_choices(client.mention_suggestions(&token, &query, 8).await.unwrap_or_default(), &own_user) }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |suggestions: Vec<MentionSuggestion>| {
                if this.state.borrow().mention_generation != generation {
                    return;
                }
                while let Some(child) = this.mention_list.first_child() {
                    this.mention_list.remove(&child);
                }
                this.state.borrow_mut().mention_offers = suggestions.iter().map(|suggestion| (suggestion.mention_text(), suggestion.label.clone())).collect();
                if suggestions.is_empty() {
                    this.mentions.popdown();
                    return;
                }
                for suggestion in suggestions {
                    let row_box = gtk::Box::builder().spacing(8).margin_top(4).margin_bottom(4).build();
                    let avatar = adw::Avatar::new(24, Some(&suggestion.label), true);
                    // A person's own picture, as the timeline shows them; initials for groups, guests and everyone.
                    if suggestion.source == "users" {
                        crate::message::load_user_avatar(&this, &vox_core::talk_api::chat::ActorType::Users, &suggestion.id, &avatar);
                    }
                    row_box.append(&avatar);
                    row_box.append(&gtk::Label::new(Some(&suggestion.label)));
                    if let Some(details) = &suggestion.details {
                        row_box.append(&gtk::Label::builder().label(details).css_classes(["dim-label"]).build());
                    }
                    let row = gtk::ListBoxRow::builder().child(&row_box).build();
                    row.set_widget_name(&suggestion.mention_text());
                    this.mention_list.append(&row);
                }
                // The first is chosen, so it shows what Enter or Tab takes.
                if let Some(first) = this.mention_list.row_at_index(0) {
                    this.mention_list.select_row(Some(&first));
                }
                this.point_mentions_at_caret();
                this.mentions.popup();
            }
        ));
    }

    /// Points the mention suggestions at the composer's caret, where the name is being typed, rather than at the
    /// composer's middle.
    fn point_mentions_at_caret(&self) {
        let Some(parent) = self.mentions.parent() else { return };
        let buffer = self.composer.buffer();
        let caret = self.composer.iter_location(&buffer.iter_at_mark(&buffer.get_insert()));
        let (x, y) = self.composer.buffer_to_window_coords(gtk::TextWindowType::Widget, caret.x(), caret.y());
        let Some(point) = self.composer.compute_point(&parent, &gtk::graphene::Point::new(x as f32, y as f32)) else { return };
        self.mentions.set_pointing_to(Some(&gdk::Rectangle::new(point.x() as i32, point.y() as i32, 1, caret.height().max(1))));
    }

    fn insert_mention(self: &Rc<Self>, text: &str) {
        let Some((_, mut start)) = self.mention_query() else { return };
        {
            // Its name first: changing the text saves the draft.
            let mut state = self.state.borrow_mut();
            if let Some(name) = state.mention_offers.get(text).cloned() {
                state.mentions_named.retain(|known| known.text != text);
                state.mentions_named.push(vox_core::drafts::DraftMention { text: text.to_string(), name });
            }
        }
        let buffer = self.composer.buffer();
        let mut cursor = buffer.iter_at_mark(&buffer.get_insert());
        buffer.delete(&mut start, &mut cursor);
        buffer.insert(&mut start, &format!("{text} "));
        self.mentions.popdown();
    }

    /// The open conversation changed on the server (the list's refresh): its name, status, call and pin.
    pub fn update_conversation(self: &Rc<Self>, conversation: Conversation) {
        self.title.set_title(&conversation.display_name);
        self.show_header_picture(&conversation);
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
        let here = Here::of(&conversation, &self.session.talk());
        if let Some(breakout_rooms) = self.breakout_rooms.get() {
            breakout_rooms.set_enabled(here.breakout_rooms);
        }
        let changed = here != *self.here.borrow();
        *self.here.borrow_mut() = here;
        *self.conversation.borrow_mut() = conversation;
        self.show_composer();
        if changed {
            // The rows' actions follow what the person may do now (reacting, replying).
            self.redraw_times();
        }
        self.show_subtitle();
        if participant_line && (membership || (stale && looking)) {
            self.load_participants();
        }
        self.update_call_buttons();
    }

    /// The composer while the account can write here; else a dim line in its place that says why (read-only, the
    /// chat permission taken, the lobby: `vox_core::allowed::Silence`). It follows a change made from another client
    /// as the conversation's update brings it.
    fn show_composer(&self) {
        let Some((composer, silence_line)) = self.composer_area.get() else { return };
        let silence = self.here.borrow().silence;
        let can_chat = silence.is_none();
        if composer.is_visible() && !can_chat {
            self.mentions.popdown();
            // Nothing typed is lost: the draft stays, and shows again once the account can write.
            self.save_draft();
        }
        composer.set_visible(can_chat);
        if let Some((attach_file, new_poll, new_thread)) = self.add_actions.get() {
            attach_file.set_enabled(self.here.borrow().attach);
            new_poll.set_enabled(self.here.borrow().polls);
            new_thread.set_enabled(self.here.borrow().start_thread());
        }
        self.offer_paste_image();
        silence_line.set_label(silence.map_or("", |silence| silence.line()));
        silence_line.set_visible(!can_chat);
    }

    /// Paste from Clipboard is offered while the clipboard holds an image, where files may be sent.
    fn offer_paste_image(&self) {
        if let Some(action) = self.paste_image.get() {
            action.set_enabled(self.here.borrow().attach && crate::clipboard::holds_image());
        }
    }

    /// Something the person asked for failed (the core's words, `vox_core::failure`): a toast. A failure of the
    /// connection is kept, to go once the server answers again (`ConversationEvent::ProblemOver`).
    fn problem(&self, text: String) {
        // The line in the composer's place already says it (the lobby holding the history back).
        if self.here.borrow().silence.is_some_and(|silence| silence.line() == text) {
            return;
        }
        let toast = adw::Toast::builder().title(&text).timeout(8).build();
        if let Some(window) = self.window.upgrade() {
            window.add_toast(toast.clone());
        }
        *self.connection_toast.borrow_mut() = Some((text, toast));
    }

    /// A system message that changed the conversation's settings (made read-only, renamed, the lobby) or its call
    /// (started, ended) came into the timeline: the conversation is fetched at once, and its header, composer, details,
    /// call bar and row follow it. The list would bring it only with its next refresh, as Client Push says nothing of
    /// such changes.
    fn follow_settings(self: &Rc<Self>) {
        let newest = message::held_messages(&self.state.borrow().items)
            .filter(|message| vox_core::conversations::changes_conversation(&message.system_message))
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

    /// The header's picture and its presence dot: a one-to-one's other person's (`vox_core::statuses::dot`), none on a
    /// group's.
    fn show_header_picture(&self, conversation: &Conversation) {
        self.header_avatar.set_text(Some(&conversation.display_name));
        if let Some(window) = self.window.upgrade() {
            window.load_conversation_avatar(conversation, &self.header_avatar);
        }
        crate::util::show_status(&self.header_dot, conversation.status.as_deref().filter(|_| conversation.kind == ConversationType::OneToOne));
    }

    /// The header's subtitle (DESIGN.md, "The main window"): in a one-to-one the other person's status, its message
    /// and when they are back; in a group how many people and how many online, from the participants last fetched;
    /// "In a call" first while this client is in the conversation's call, and "Archived" before all while it is archived.
    /// The description is the details panel's.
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
        self.title.set_subtitle(&vox_core::conversations::header_subtitle(in_call, conversation.is_archived, one_to_one, &line));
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
        // Go To finds a group by two of its members' names, among those seen.
        if let Some(window) = self.window() {
            window.palette.remember_members(&self.token, participants, &self.session.account.user_id);
        }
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
            Snapshot { items: state.items.clone(), has_older: state.has_older, last_common_read: state.last_common_read, filled_gap: false, cached: false }
        };
        self.render(snapshot);
        self.show_subtitle();
    }

    fn set_narrow(&self, narrow: bool) {
        self.header_narrow.set(narrow);
        self.update_call_buttons();
    }

    /// Video Call in the menu while the layout is narrow, worded as the header's button would be.
    fn update_video_menu(&self, buttons: Buttons, calls: bool) {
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
        tasks::run(async move { client.hide_pinned_message(&IntentTicket::person(), &token, id).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if let Err(error) = result {
                    this.pin_hidden.set(before);
                    this.show_pin();
                    this.toast(&vox_core::failure::say(vox_core::failure::Action::HidePin, &error));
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
        let own = window.call_buttons(&self.token, has_call, can_start);
        let in_call = matches!(own, Buttons::Joining | Buttons::InCall);
        // What the person may do here (`vox_core::allowed`): no call buttons where they can never be in a call (a
        // read-only conversation, the join permission taken), disabled with why while it is only for now (the lobby).
        // Their own call shows whatever the conversation says now.
        let call = self.here.borrow().call;
        let buttons = match (in_call, call) {
            (true, _) | (false, Offer::Yes) => own,
            (false, _) => Buttons::Start { enabled: false },
        };
        let (audio, video) = (&self.call_button, &self.video_button);
        let shown = in_call || call.shown();
        audio.set_visible(shown);
        match buttons {
            Buttons::Start { enabled } => {
                audio.remove_css_class("suggested-action");
                // Translators: the tooltip of the disabled call buttons where the server says the person may not
                // start a call.
                let why = call.reason().unwrap_or(tr("You cannot start a call here"));
                audio.set_tooltip_text(Some(if enabled { tr("Start Audio Call") } else { why }));
                video.set_tooltip_text(Some(if enabled { tr("Start Video Call") } else { why }));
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
        self.show_subtitle();
        video.set_visible(shown && !in_call);
        self.leave_button.set_visible(in_call);
        self.update_video_menu(buttons, shown);
        self.call_bar.update(buttons);
    }

    // Typing: told to everyone in the conversation, when the person's typing privacy is public and the setting is on
    // (the driver checks both, `Platform::sends_typing`).

    fn typed(self: &Rc<Self>) {
        self.driver.typed(!self.composer_text().trim().is_empty());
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
        // Going to a message wins over the place the conversation was left at.
        self.state.borrow_mut().returning = None;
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

    /// A message as the timeline holds it now (folded into a summary too), if it does: a thread's page draws it so.
    pub fn held_message(&self, id: i64) -> Option<Message> {
        message::held_messages(&self.state.borrow().items).find(|message| message.id == id).cloned()
    }

    /// Whether a message is held, folded into its thread's summary.
    fn is_folded(&self, id: i64) -> bool {
        self.state.borrow().items.iter().any(|item| matches!(item, Item::Thread(thread) if thread.held.iter().any(|message| message.id == id)))
    }

    /// After `Command::Reveal`: the snapshot with the message has been drawn (and gone to, `render`); a message the
    /// server no longer has, or a server that cannot load around one, is said so.
    fn revealed(self: &Rc<Self>, id: i64, found: Option<bool>) {
        // The place left at, not found (deleted, in a thread, a server without `chat-get-context`): the conversation
        // stays at the newest messages, without a word.
        let returning = self.state.borrow().returning.is_some_and(|(place, _)| place.message_id == id);
        if returning {
            self.state.borrow_mut().returning = None;
            return;
        }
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
        self.state.borrow_mut().composer.start_thread_reply(root, title);
        self.show_context();
        self.send(Command::OpenThread { id: root, open: true });
        self.composer.grab_focus();
        self.save_draft();
    }

    /// The thread view, in the details panel, at one thread: for a thread longer than the timeline shows in place.
    pub fn open_thread_view(self: &Rc<Self>, root: i64, title: &str) {
        crate::threads_panel::show_at(self, Some((root, title.to_string())));
    }

    /// A thread view's list, given the timeline's messages newer than it was last given as they come (oldest first),
    /// and every message the timeline holds (a thread's first message renamed is not new); it answers `false` once
    /// closed, and is dropped.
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
            watcher(&messages[from..], &messages)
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
        self.scroll_to_key(&format!("m{id}"))
    }

    /// Scrolls to the row under this key (`vox_core::rows::Row::key`) and highlights it a moment, if it is shown.
    fn scroll_to_key(self: &Rc<Self>, key: &str) -> bool {
        let Some((_, row)) = self.state.borrow().rows.get(key).cloned() else { return false };
        let Some(position) = (0..self.rows_model.n_items()).find(|index| self.rows_model.item(*index).and_downcast::<RowObject>().as_ref() == Some(&row)) else { return false };
        self.stuck.set(false);
        self.scroll_rows(position);
        let widget = message::widget(self, &row);
        self.place_row(&row, None, 10);
        widget.add_css_class("highlighted");
        glib::timeout_add_seconds_local_once(2, move || widget.remove_css_class("highlighted"));
        true
    }

    /// The server's first snapshot decides again where a conversation opened at its place goes
    /// (`vox_core::reading_place::settle`): messages from others past the read marker, which the list's count did not
    /// know yet, open it at the "New Messages" line instead, as `render` places it; unless the person moved the view
    /// first.
    fn settle_place(&self) {
        let Some((place, _)) = self.state.borrow().returning else { return };
        if self.handled.get().is_some() {
            return;
        }
        let read_marker = self.conversation.borrow().last_read_message;
        let opening = {
            let state = self.state.borrow();
            vox_core::reading_place::settle(vox_core::reading_place::Opening::Place(place), read_marker, self.own_user(), message::held_messages(&state.items))
        };
        if opening == vox_core::reading_place::Opening::Unread {
            self.state.borrow_mut().returning = None;
            self.unread.set((read_marker, false));
            self.stuck.set(true);
            // The cached messages' place, still being put in view, gives way to the line.
            self.place_generation.set(self.place_generation.get() + 1);
        }
    }

    /// Opened again where it was left (`returning`): the message that was at the view's top, where it was, once the
    /// timeline shows it; else the messages around it are asked for, once (`revealed` drops the place where they do
    /// not come). Whether it went there. Found among the `cached` messages the conversation opens with, the place is
    /// kept for the server's, which replace them and may not reach it; the person moving the view first wins.
    fn go_back_to_place(self: &Rc<Self>, cached: bool) -> bool {
        let Some((place, asked)) = self.state.borrow().returning else { return false };
        if self.handled.get().is_some() {
            self.state.borrow_mut().returning = None;
            return false;
        }
        let row = self.state.borrow().rows.get(&format!("m{}", place.message_id)).map(|(_, row)| row.clone());
        let Some(position) = row.as_ref().and_then(|row| self.position_of(row)) else {
            if !asked {
                self.state.borrow_mut().returning = Some((place, true));
                self.send(Command::Reveal { id: place.message_id });
            }
            return false;
        };
        if !cached {
            self.state.borrow_mut().returning = None;
        }
        self.stuck.set(false);
        self.scroll_rows(position);
        let row = row.expect("found above");
        message::widget(self, &row);
        self.place_row(&row, Some(place.offset as f32), 10);
        true
    }

    /// Puts a row gone to in the middle of the view (its top at the view's top when it is taller than the view), or
    /// with its top at `top` in the view, once the list has laid it out: `scroll_rows` brings it only as far as the
    /// view's edge. Tries again on the next frames while it is not laid out yet, bringing it into view again each time:
    /// a view just opened may not have its size yet, and the list then loses where `scroll_rows` sent it. The person
    /// scrolling first wins.
    fn place_row(self: &Rc<Self>, row: &RowObject, top: Option<f32>, tries: u32) {
        let generation = self.place_generation.get() + 1;
        self.place_generation.set(generation);
        self.place_row_again(row, top, tries, generation);
    }

    fn place_row_again(self: &Rc<Self>, row: &RowObject, top: Option<f32>, tries: u32, generation: u64) {
        let (weak, row) = (Rc::downgrade(self), row.downgrade());
        self.timeline.add_tick_callback(move |_, _| {
            let (Some(this), Some(row)) = (weak.upgrade(), row.upgrade()) else { return glib::ControlFlow::Break };
            if this.place_generation.get() != generation {
                return glib::ControlFlow::Break;
            }
            if this.wheeled.get().is_some_and(|at| at.elapsed() < Duration::from_millis(500)) {
                return glib::ControlFlow::Break;
            }
            let height = this.scrolled.height() as f32;
            let bounds = message::built(&row).filter(|widget| widget.is_drawable()).and_then(|widget| widget.compute_bounds(&this.scrolled)).filter(|bounds| bounds.y() + bounds.height() > 0.0 && bounds.y() < height);
            match bounds {
                Some(bounds) => {
                    let target = top.unwrap_or(if bounds.height() >= height { 0.0 } else { (height - bounds.height()) / 2.0 });
                    let adjustment = this.scrolled.vadjustment();
                    let before = adjustment.value();
                    adjustment.set_value((before + f64::from(bounds.y() - target)).clamp(0.0, (adjustment.upper() - adjustment.page_size()).max(0.0)));
                    // Again on the next frame, as rows coming into view are measured and may move it.
                    if tries > 1 && (adjustment.value() - before).abs() >= 1.0 {
                        this.place_row_again(&row, top, tries - 1, generation);
                    }
                }
                None if tries > 1 => {
                    if let Some(position) = this.position_of(&row) {
                        this.scroll_rows(position);
                    }
                    this.place_row_again(&row, top, tries - 1, generation);
                }
                None => {}
            }
            glib::ControlFlow::Break
        });
    }

    // Calls.

    /// Starts or joins the call (Go To's Start Call and Join Call).
    pub fn start_call(self: &Rc<Self>, video: bool) {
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

    /// The message whose foot carries one's read state: one's own newest that the server has.
    pub fn state_shown_on(&self) -> Option<i64> {
        vox_core::rows::state_shown_on(&self.state.borrow().items, self.own_user())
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
pub const GNOME_COPIED_FILES: &str = "x-special/gnome-copied-files";

/// The files in Files' list of copied files on the clipboard.
pub async fn copied_files(clipboard: &gdk::Clipboard) -> Vec<gio::File> {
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

/// System messages that change who is in a conversation: the header's count is fetched again after one.
const MEMBERSHIP_CHANGES: [&str; 8] = ["user_added", "user_removed", "group_added", "group_removed", "circle_added", "circle_removed", "federated_user_added", "federated_user_removed"];

/// How long the header's count of who is online stands before a refresh, with the window in use, fetches it again.
const PARTICIPANTS_FRESH: Duration = Duration::from_secs(300);

/// The conversation's driver's platform on Linux: its events to the main loop, the person's settings, and a large
/// picture made smaller before it is sent.
struct Platform {
    updates: async_channel::Sender<ConversationEvent>,
    store: Store,
}

impl vox_core::conversation::ConversationPlatform for Platform {
    fn event(&self, event: ConversationEvent) {
        let _ = self.updates.try_send(event);
    }

    fn sends_typing(&self) -> bool {
        self.store.settings().send_typing
    }

    fn prepare_file(&self, source: &str, name: &str, _files: &dyn vox_core::session::FileReferences) -> vox_core::conversation::PreparedFile {
        let (mut source, mut name) = (std::path::PathBuf::from(source), name.to_string());
        if self.store.settings().send_smaller_pictures {
            if let Some((smaller, smaller_name)) = smaller_picture(&source, &name, &self.store.outgoing_folder()) {
                // A pasted or dropped picture the app wrote is not needed once its smaller copy is made.
                if source.starts_with(self.store.outgoing_folder()) {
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
        vox_core::conversation::PreparedFile { source: source.to_string_lossy().to_string(), name, size }
    }

    fn file_sent(&self, source: &str) {
        // A picture made smaller for sending is not needed once it is sent.
        let sent_copy = std::path::Path::new(source);
        if sent_copy.starts_with(self.store.outgoing_folder()) {
            let _ = std::fs::remove_file(sent_copy);
            if let Some(folder) = sent_copy.parent() {
                let _ = std::fs::remove_dir(folder);
            }
        }
    }
}

/// A large picture made smaller to send (`vox_core::pictures`), written into `folder` (a folder of its own in it, at
/// mode 0700, the file at 0600): its path and name, or `None` to send the original. Blocks.
fn smaller_picture(path: &std::path::Path, name: &str, folder: &std::path::Path) -> Option<(std::path::PathBuf, String)> {
    use std::io::Write;
    use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
    /// Files larger than this are not read whole to try.
    const LARGEST: u64 = 100 * 1024 * 1024;
    if std::fs::metadata(path).ok()?.len() > LARGEST {
        return None;
    }
    // A HEIC is decoded by the system's image loading (`crate::heif`), the core turning it into a JPEG.
    let smaller = vox_core::pictures::smaller(&std::fs::read(path).ok()?, name, &crate::heif::Decoder)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let own = folder.join(format!("{stamp:x}"));
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&own).ok()?;
    let target = own.join(&smaller.name);
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&target).ok()?;
    file.write_all(&smaller.bytes).ok()?;
    Some((target, smaller.name))
}


/// A signal of a window, connected to, to let go of.
type Connected = (glib::WeakRef<gtk::Window>, glib::SignalHandlerId);

/// The message field reached by the keyboard (F6, Alt+3, Ctrl+L, Escape from the messages, Tab) is ringed as
/// libadwaita rings a focused entry (`.composer.keyboard-focus` in style.css); a click shows the caret alone. It
/// follows GTK's "focus visible": set once a key has moved the focus, cleared by a click, so typing after a click
/// does not ring it either. The text view alone: a button of the composer has its own ring.
fn ring_when_reached_by_keys(composer: &gtk::TextView, frame: &gtk::Box) {
    let update: Rc<dyn Fn(Option<bool>)> = {
        let (composer, frame) = (composer.downgrade(), frame.downgrade());
        Rc::new(move |focused: Option<bool>| {
            let (Some(composer), Some(frame)) = (composer.upgrade(), frame.upgrade()) else { return };
            let focused = focused.unwrap_or_else(|| composer.has_focus());
            let visible = composer.root().and_downcast::<gtk::Window>().is_some_and(|window| window.gets_focus_visible());
            if focused && visible {
                frame.add_css_class("keyboard-focus");
            } else {
                frame.remove_css_class("keyboard-focus");
            }
        })
    };
    let focus = gtk::EventControllerFocus::new();
    let on_enter = update.clone();
    focus.connect_enter(move |_| on_enter(Some(true)));
    let on_leave = update.clone();
    focus.connect_leave(move |_| on_leave(Some(false)));
    composer.add_controller(focus);
    // The window's "focus visible", while the composer is in it: connected as it is realized, let go as it goes.
    let handler: Rc<RefCell<Option<Connected>>> = Rc::default();
    let (connected, on_visible) = (handler.clone(), update);
    composer.connect_realize(move |composer| {
        let Some(window) = composer.root().and_downcast::<gtk::Window>() else { return };
        let on_visible = on_visible.clone();
        let id = window.connect_focus_visible_notify(move |_| on_visible(None));
        if let Some((old, id)) = connected.replace(Some((window.downgrade(), id))) {
            if let Some(old) = old.upgrade() {
                old.disconnect(id);
            }
        }
    });
    composer.connect_unrealize(move |_| {
        if let Some((window, id)) = handler.take() {
            if let Some(window) = window.upgrade() {
                window.disconnect(id);
            }
        }
    });
}

/// Reply Privately (`vox_core::private_reply`), from a message's menu or Go To: the one-to-one with the message's
/// author, opened or made (the server answers the one there is), shown, and the reply started in its composer. A
/// refusal (the author's account gone, say) is a toast in the core's words.
pub fn reply_privately(window: &Rc<Window>, client: &vox_core::talk_api::Client, reply: vox_core::private_reply::PrivateReply) {
    let client = client.clone();
    let plan = vox_core::people::Plan::OneToOne { user_id: reply.author.clone() };
    tasks::run(async move { vox_core::people::start(&client, &plan, "").await }, glib::clone!(
        #[weak]
        window,
        move |result| match result {
            Ok(started) => {
                window.show_conversation(started.conversation);
                if let Some(view) = window.open_view() {
                    view.start_private_reply(&reply);
                }
            }
            Err(error) => window.toast(&vox_core::failure::say(vox_core::failure::Action::StartConversation, &error)),
        }
    ));
}

#[cfg(test)]
mod tests {
    use super::parse_copied_files;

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
        assert_eq!(vox_core::composer::editable_text(&message), "Hello @bob is the build ok");
    }
}
