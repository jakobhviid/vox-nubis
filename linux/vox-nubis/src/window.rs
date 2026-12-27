//! The main window (DESIGN.md, "The main window"): sign-in, or the conversations beside the open one.

use vox_core::talk_api::IntentTicket;
use crate::areas::Area;
use crate::conversation::ConversationView;
use crate::tasks;
use crate::util;
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;
use vox_core::account::{self, Account};
use vox_core::calls::{Buttons, Generation, LeaveFailure, Start};
use vox_core::conversations::SortOrder;
use vox_core::list_filter::{ListFilter, Show};
use vox_core::driver::{AccountDriver, AccountEvent, Acted};
use vox_core::store::calls::CallEffect;
use vox_core::store::{Action as StoreAction, ConversationKey, Gesture, Origin};
use vox_core::failure::{self, Action};
use vox_core::product;
use vox_core::talk_api::conversations::{Conversation, ConversationType};
use vox_core::talk_api::{Client, Credentials};
use vox_linux::store::Store;
use vox_core::i18n::{fill, to_translate, tr, tr_in, tr_n};

/// A signed-in account, ready to use: the core's (`vox_core::driver`).
pub use vox_core::driver::Session;

pub fn user_agent() -> String {
    product::user_agent("Linux")
}

struct State {
    open: Option<(ConversationKey, Rc<ConversationView>)>,
    avatars: HashMap<String, gtk::gdk::Texture>,
    /// What the list's filter shows (`vox_core::list_filter`), and the rows it showed last, by token, for the row one
    /// opened staying once read (`vox_core::store::views::rows`); emptied when the filter changes.
    show: Show,
    filter_shown: Vec<vox_core::store::ConversationKey>,
}

/// What the window shows, for AI agents (`Window::agents_shown`).
pub struct AgentsShown {
    pub open: Option<String>,
    pub rows: Vec<String>,
    pub filter: String,
    pub order: String,
    pub panels: Vec<String>,
    pub connection: &'static str,
}

pub struct Window {
    pub window: adw::ApplicationWindow,
    stack: gtk::Stack,
    split: adw::NavigationSplitView,
    list_box: gtk::ListBox,
    /// Each listed conversation's row, kept while the conversation is in the list: a refresh changes what differs in
    /// place, so the keyboard's focus, a screen reader's place and an open menu stay (`render_list`).
    rows: RefCell<HashMap<String, Rc<ConversationRow>>>,
    /// Show Favorites as a Grid (Preferences, Appearance; off by default): the favourites as round pictures in a grid
    /// above the list, under its own "Favorites" heading, each kept as a row is (`render_list`).
    favorites_grid: gtk::FlowBox,
    favorites_heading: gtk::Label,
    tiles: RefCell<HashMap<String, Rc<FavoriteTile>>>,
    /// Where each conversation was left in this session, for opening it there again (`vox_core::reading_place`).
    pub reading_places: RefCell<vox_core::reading_place::ReadingPlaces>,
    /// Where each row goes in the list, by its widget's name: the list box sorts by it, so rows move without being
    /// taken out.
    positions: Rc<RefCell<HashMap<String, usize>>>,
    /// Where each row is to go, put into `positions` when the rows are sorted (`sort_rows`).
    wanted_positions: RefCell<HashMap<String, usize>>,
    /// The rows' names in the order last shown, to sort again only when it changed.
    shown_order: RefCell<Vec<String>>,
    /// While the selection is being put on the open conversation's row (`sync_selection`).
    syncing_selection: Cell<bool>,
    /// The pointer over the list, and when it last moved there: rows do not move under a pointer in use
    /// (`sort_rows`), and a sort waits in `sort_pending` until it leaves or rests.
    pointer_in_list: Cell<bool>,
    pointer_moved: Cell<std::time::Instant>,
    sort_pending: Cell<bool>,
    favorites_header: gtk::ListBoxRow,
    conversations_header: gtk::ListBoxRow,
    /// The sidebar header's title: the app's name.
    sidebar_title: adw::WindowTitle,
    /// The sidebar's column: the filter's title while it narrows the list (`filter_bar`), then the list, in
    /// `list_scroller`, or the filter's empty state (`list_stack`).
    sidebar_box: gtk::Box,
    list_scroller: gtk::ScrolledWindow,
    list_stack: gtk::Stack,
    /// The filter at the sidebar header's end (DESIGN.md, "The main window"): Show (All Conversations, Unread,
    /// Mentions, Favorites, Archived where the server archives) and Sort By, a menu of radio items; its look while it
    /// narrows the list, and the Archived badge riding on it.
    filter_button: gtk::MenuButton,
    filter_badge: gtk::Label,
    /// What the filter's menu was made for (Archived offered, the accounts), to make it again only when that changes.
    filter_menu_key: RefCell<String>,
    /// The filter's name over the list while it narrows it, with Show All.
    filter_bar: gtk::Box,
    filter_title: gtk::Label,
    /// What the list says while the filter keeps nothing.
    filter_empty: adw::StatusPage,
    /// Says that the network is down or the server cannot be reached, at the top of the sidebar, until it answers
    /// again (`show_connection`).
    connection_banner: adw::Banner,
    /// The same under the open conversation's header, shown while the split view is collapsed and the sidebar out of
    /// sight.
    view_banner: RefCell<Option<adw::Banner>>,
    content: adw::NavigationPage,
    account_avatar: adw::Avatar,
    /// One's status as a dot on the avatar's lower end (`vox_core::statuses::Own::dot`).
    account_dot: gtk::Box,
    /// The account at the sidebar's foot: its name, and its status with the status message.
    account_name: gtk::Label,
    account_status: gtk::Label,
    /// Each account's status as its server last told it (status, message, whether it has statuses), by key: the
    /// foot's line names those that differ (`vox_core::statuses::line_for_all`).
    statuses: RefCell<std::collections::HashMap<String, Told>>,
    /// Who is signed in, at the top of the account's menu: their name alone, with one account.
    account_card_name: gtk::Label,
    toasts: adw::ToastOverlay,
    pub store: Store,
    /// Go To: what it learned on this device, the members seen, its window (`crate::palette`).
    pub palette: Rc<crate::palette::Palette>,
    /// The app's store above the accounts (`vox_core::store::app::AppStore`): one per app run, handed to each
    /// account's driver, with the call manager, whose messages are one's own, and the merged list.
    pub app: Arc<vox_core::store::app::AppStore>,
    /// Each account while it runs (`vox_core::driver`), in the order they were added: its session, list,
    /// notifications, rings and heartbeat, and its open conversations' drivers. The first is there before any account
    /// is signed in, for the sign-in page; the window renders from them, and gives them what only the window knows.
    accounts: RefCell<Vec<AccountEntry>>,
    /// Every account's label, worked out again as accounts come and go or their settings change (`relabel`).
    labels: RefCell<vox_core::accounts::Labels>,
    /// The account menu's section of accounts, made again as they change (`show_accounts_menu`), and its Sign Out…,
    /// there while one account is.
    accounts_section: gio::Menu,
    leaving_section: gio::Menu,
    /// Add Account… shows the sign-in page over the list: while it does, a sign-in adds an account beside the first,
    /// and its Cancel (`sign_in_cancel`) goes back. The address field, filled when signing in to an account again.
    adding: Cell<bool>,
    /// Accounts added in this run that have not connected yet: as each connects it is given the app's values of
    /// Talk's settings (`vox_core::unified`), with a notice and Undo.
    just_added: RefCell<Vec<vox_core::store::AccountKey>>,
    /// Accounts that need signing in again (their server signed them out, or no credential is kept), until they
    /// connect: the first of them gives way to one that does not (`Window::first_signed_out`).
    needs_sign_in: RefCell<Vec<vox_core::store::AccountKey>>,
    sign_in_cancel: gtk::Button,
    sign_in_entry: RefCell<Option<adw::EntryRow>>,
    /// The sign-in page's heading: the welcome, or Add an Account while one is added.
    sign_in_status: RefCell<Option<adw::StatusPage>>,
    state: RefCell<State>,
    /// The call's window: the current call's, or the last one's while it says how it ended or why it failed.
    call: RefCell<Option<Rc<crate::call_window::CallWindow>>>,
    /// The call on hold (call waiting's Hold & Answer), its window hidden while another call is current.
    held: RefCell<Option<Rc<crate::call_window::CallWindow>>>,
    /// The row last drawn with the call on hold's mark, by its id (`show_held_rows`).
    held_row: RefCell<Option<String>>,
    /// Moves calls when breakout rooms open and close, read off the list (`crate::breakout_rooms::follow`).
    pub breakout: RefCell<vox_core::breakout::Follower>,
    /// The conversation that was open when the window was closed into the background: its view closes with the
    /// window, so nothing waits on its messages or its typing for a window nobody sees, and opens again with it.
    suspended: RefCell<Option<String>>,
    /// The conversation open when the app last quit (the settings' `open_conversation`), to open again once the first
    /// list from the server has it; taken by that list, or by any conversation opened before it.
    reopen: RefCell<Option<String>>,
    /// Calls being left: hung up here, their leave not yet answered. Quitting waits for them as for the current call
    /// (`QUIT_DEADLINE`), or a call hung up just before (its window the last one) would be cut short with the process.
    leaving_calls: RefCell<Vec<Arc<vox_call::call::Call>>>,
}

/// One account in the window: its driver, and the drivers of its open conversations, one each however many views show
/// it, the main window's and the call window's chat panel's (ARCHITECTURE.md, "One conversation in two places").
#[derive(Clone)]
pub struct AccountEntry {
    pub driver: AccountDriver,
    pub views: vox_core::conversation::OpenConversations,
}

/// A new account's driver in the app's store, with its open conversations' drivers watching its read state
/// (`ConversationEvent::ReadChanged`), and its events.
fn account_entry(app: &Arc<vox_core::store::app::AppStore>, store: &Store) -> (AccountEntry, async_channel::Receiver<AccountEvent>) {
    let (driver, events) = crate::platform::driver(app, store.clone());
    let views = vox_core::conversation::OpenConversations::default();
    driver.watch_views(views.clone());
    (AccountEntry { driver, views }, events)
}

/// How long quitting (the app's Quit, the last window closed, or SIGTERM, SIGINT and SIGHUP) waits for the calls being
/// left (Talk told, the HPB's session said goodbye to, and the conversation left) and for the open conversation's own
/// session to leave it. Without it a session would stay in the call over the HPB until its expiry, a tile of oneself
/// for the others.
pub const QUIT_DEADLINE: Duration = Duration::from_secs(2);

impl Window {
    pub fn create(app: &adw::Application) -> adw::ApplicationWindow {
        let store = Store::new();
        let settings = store.settings();
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title(product::NAME)
            .default_width(if settings.window_width > 0 { settings.window_width } else { 1100 })
            .default_height(if settings.window_height > 0 { settings.window_height } else { 760 })
            .maximized(settings.window_maximized)
            .build();
        let stack = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).build();
        let split = adw::NavigationSplitView::builder().min_sidebar_width(280.0).max_sidebar_width(380.0).build();
        let list_box = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Single).css_classes(["navigation-sidebar"]).build();
        let content = adw::NavigationPage::builder().title(product::NAME).child(&empty_content()).build();
        let toasts = adw::ToastOverlay::new();
        let app_store = vox_core::store::app::AppStore::new();
        app_store.set_in_call_for_all(store.settings().in_call_for_all);
        let (first, events) = account_entry(&app_store, &store);
        let this = Rc::new(Window {
            window: window.clone(),
            stack,
            split,
            list_box,
            content,
            account_avatar: adw::Avatar::new(32, None, true),
            account_dot: util::status_dot(),
            account_name: gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build(),
            statuses: RefCell::default(),
            account_status: gtk::Label::builder().label(vox_core::statuses::Own::Connecting.line()).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption", "dim-label"]).build(),
            account_card_name: gtk::Label::builder().xalign(0.0).css_classes(["heading"]).build(),
            toasts,
            palette: crate::palette::Palette::new(store.palette_path()),
            store,
            app: app_store,
            accounts: RefCell::new(vec![first.clone()]),
            labels: RefCell::new(Default::default()),
            accounts_section: gio::Menu::new(),
            leaving_section: gio::Menu::new(),
            adding: Cell::new(false),
            just_added: RefCell::default(),
            needs_sign_in: RefCell::default(),
            sign_in_cancel: gtk::Button::builder().label(tr("Cancel")).visible(false).build(),
            sign_in_entry: RefCell::new(None),
            sign_in_status: RefCell::new(None),
            call: RefCell::new(None),
            held: RefCell::new(None),
            held_row: RefCell::new(None),
            breakout: RefCell::new(Default::default()),
            suspended: RefCell::new(None),
            reopen: RefCell::new(Some(settings.open_conversation.clone()).filter(|token| !token.is_empty())),
            leaving_calls: RefCell::new(Vec::new()),
            state: RefCell::new(State { open: None, avatars: HashMap::new(), show: Show::at_launch(&settings.conversation_filter), filter_shown: Vec::new() }),
            rows: RefCell::new(HashMap::new()),
            favorites_grid: gtk::FlowBox::builder()
                .selection_mode(gtk::SelectionMode::Single)
                .homogeneous(true)
                .min_children_per_line(1)
                .max_children_per_line(3)
                .column_spacing(2)
                .row_spacing(2)
                .margin_start(6)
                .margin_end(6)
                .visible(false)
                .css_classes(["navigation-sidebar", "favorites-grid"])
                .build(),
            favorites_heading: {
                let heading = section_label(tr("Favorites"));
                heading.set_margin_start(24);
                heading.set_visible(false);
                heading
            },
            tiles: RefCell::new(HashMap::new()),
            reading_places: RefCell::new(Default::default()),
            positions: Rc::new(RefCell::new(HashMap::new())),
            wanted_positions: RefCell::new(HashMap::new()),
            shown_order: RefCell::new(Vec::new()),
            syncing_selection: Cell::new(false),
            pointer_in_list: Cell::new(false),
            pointer_moved: Cell::new(std::time::Instant::now()),
            sort_pending: Cell::new(false),
            sidebar_title: adw::WindowTitle::new(product::NAME, ""),
            sidebar_box: gtk::Box::new(gtk::Orientation::Vertical, 0),
            list_scroller: gtk::ScrolledWindow::builder().vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build(),
            list_stack: gtk::Stack::builder().vexpand(true).build(),
            filter_button: gtk::MenuButton::builder().build(),
            filter_badge: gtk::Label::builder().css_classes(["unread-badge", "filter-badge"]).halign(gtk::Align::End).valign(gtk::Align::Start).can_target(false).visible(false).build(),
            filter_menu_key: RefCell::new(String::new()),
            filter_bar: gtk::Box::builder().spacing(6).margin_start(18).margin_end(10).margin_top(6).margin_bottom(2).visible(false).build(),
            filter_title: gtk::Label::builder().xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build(),
            filter_empty: adw::StatusPage::builder().css_classes(["compact"]).vexpand(true).build(),
            connection_banner: adw::Banner::builder().button_label(tr("Retry")).build(),
            view_banner: RefCell::new(None),
            // Translators: the headings of the conversation list: favourite conversations first, then the rest.
            favorites_header: section_header(tr("Favorites"), "vox:header:favorites"),
            conversations_header: section_header(tr("Conversations"), "vox:header:conversations"),
        });
        this.build();
        this.add_actions(app);
        crate::search_provider::attach(&this);
        crate::restart::attach(&this);
        crate::mcp::attach(&this);
        // Times follow the desktop's clock format, redrawn where they show when it changes.
        let weak = Rc::downgrade(&this);
        util::follow_clock_format(move || {
            if let Some(this) = weak.upgrade() {
                this.clock_format_changed();
            }
        });
        // The window's `dark` class, for the colours CSS takes from the style (the unread badges' text, `style.css`),
        // as the timeline has it.
        let follow_style = |window: &adw::ApplicationWindow| {
            if adw::StyleManager::default().is_dark() {
                window.add_css_class("dark");
            } else {
                window.remove_css_class("dark");
            }
        };
        follow_style(&this.window);
        // Pictures are fetched for the style (Talk draws generated avatars light or dark): again when it changes.
        adw::StyleManager::default().connect_dark_notify(glib::clone!(
            #[weak]
            this,
            move |_| {
                follow_style(&this.window);
                this.state.borrow_mut().avatars.clear();
                this.render_list();
                if let Some(session) = this.session() {
                    this.load_account_avatar(&session);
                }
                if let Some(view) = this.open_view() {
                    view.restyle_details();
                }
            }
        ));
        // The first account's events, on the main loop.
        this.follow_events(&first.driver, events);
        // The banner says at once when the network goes, and connecting is tried again when it comes back.
        let monitor = gio::NetworkMonitor::default();
        this.driver().network_changed(monitor.is_network_available());
        this.show_connection();
        let weak = Rc::downgrade(&this);
        monitor.connect_network_changed(move |_, available| {
            if let Some(this) = weak.upgrade() {
                for driver in this.drivers() {
                    driver.network_changed(available);
                }
            }
        });
        // Whether the window is in use: the heartbeat says "online" or "away" by it, and a notification about the
        // conversation open in it does not alert. A call ringing when the window comes to the front: its banner has
        // gone, so the dialog shows.
        this.driver().set_in_use(window.is_active());
        // A call that rings while someone types waits for a pause before its dialog (`incoming_call`).
        util::track_keys(&window);
        window.connect_is_active_notify(glib::clone!(
            #[weak(rename_to = this)]
            this,
            move |window| {
                for driver in this.drivers() {
                    driver.set_in_use(window.is_active());
                }
                if window.is_active() {
                    crate::incoming_call::show_ringing(&this);
                }
            }
        ));
        this.start();
        this.set_background(settings.run_in_background);
        crate::tray::start(&this);
        if settings.run_in_background && vox_linux::autostart::sandboxed() {
            this.ask_to_run_in_background(|_| {});
        }
        // The entry follows the program, should it have moved since it was written.
        if settings.start_at_login && !vox_linux::autostart::sandboxed() {
            let _ = vox_linux::autostart::set(true);
        }
        // Quitting leaves the call and the open conversation, so nobody is left waiting on a participant who is gone:
        // a moment for the server to hear it, and no longer. Calls hung up just before are waited for too.
        app.connect_shutdown(glib::clone!(
            #[weak(rename_to = this)]
            this,
            move |_| {
                crate::ring_notification::withdraw_all();
                this.palette.save_now();
                // The call window's chat panel closes first: its conversation's driver ends with its last view.
                let chat_left = this.call.borrow().as_ref().and_then(|window| window.close_chat());
                // A call on hold is left as any hung up call, and waited for with them.
                this.hang_up_held();
                let leave = this.hang_up_for_quit();
                let leaving: Vec<Arc<vox_call::call::Call>> = this.leaving_calls.borrow_mut().drain(..).collect();
                // The open conversation's own session (for typing) leaves it as well.
                let view_left = this.open_view().map(|view| {
                    view.close();
                    view.left()
                });
                // In a Call on Every Account's put-back of a call left just before (an update's restart follows
                // the last call's end) goes too, rather than leave the other accounts "In a call".
                let app = this.driver().app();
                tasks::runtime().block_on(async move {
                    // Each leave runs on its own task, so waiting for one after another takes as long as the
                    // slowest.
                    let all = async move {
                        if let Some(leave) = leave {
                            leave.await;
                        }
                        app.statuses_settled().await;
                        for call in &leaving {
                            call.ended().await;
                        }
                        if let Some(left) = view_left {
                            left.await;
                        }
                        if let Some(left) = chat_left {
                            left.await;
                        }
                    };
                    let _ = tokio::time::timeout(QUIT_DEADLINE, all).await;
                });
            }
        ));
        window.connect_close_request(glib::clone!(
            #[weak(rename_to = this)]
            this,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |window| {
                let mut settings = this.store.settings();
                settings.window_maximized = window.is_maximized();
                if !window.is_maximized() {
                    settings.window_width = window.default_width();
                    settings.window_height = window.default_height();
                }
                let _ = this.store.save_settings(&settings);
                // Where the open conversation was read, while it still shows (the window may hide below).
                if let Some(view) = this.open_view() {
                    view.leave_place();
                }
                // Running in the background, closing hides the window; the app stays for notifications and calls.
                // In a Flatpak the Background portal is asked first, as the portal stops a sandboxed app without
                // leave the moment its last window hides: refused, the window stays and says closing quits.
                if settings.run_in_background && vox_linux::autostart::sandboxed() {
                    this.ask_to_run_in_background(|this| {
                        this.window.set_visible(false);
                        this.closed_into_background();
                    });
                    return glib::Propagation::Stop;
                }
                if settings.run_in_background {
                    window.set_visible(false);
                    this.closed_into_background();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        // Shown again: the conversation that was open when it was closed opens again, unless what showed it (a
        // notification) opened another.
        window.connect_visible_notify(glib::clone!(
            #[weak(rename_to = this)]
            this,
            move |window| {
                if !window.is_visible() {
                    return;
                }
                glib::idle_add_local_once(glib::clone!(
                    #[weak]
                    this,
                    move || {
                        let suspended = this.suspended.borrow_mut().take();
                        if let Some(token) = suspended.filter(|_| this.state.borrow().open.is_none()) {
                            this.open_conversation(&token);
                        }
                    }
                ));
            }
        ));
        // The window keeps the controller alive for its lifetime.
        unsafe { window.set_data("vox-window", this) };
        window
    }

    fn build(self: &Rc<Self>) {
        // The sidebar: its header with Search (Go To) at its start, the filter and New Conversation at its end, the
        // list, and the account at its foot.
        let header = adw::HeaderBar::new();
        let new_button = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text(tr("New Conversation")).action_name("app.new-conversation").build();
        header.pack_end(&new_button);
        // Translators: the tooltip of the sidebar's search button, which opens Go To (Ctrl+K).
        let search_button = gtk::Button::builder().icon_name("system-search-symbolic").tooltip_text(tr("Go To")).action_name("app.go-to").build();
        header.pack_start(&search_button);
        header.set_title_widget(Some(&self.sidebar_title));
        // The filter: one button for what the list shows and its order (the HIG's menu button, radio items on
        // stateful actions), the Archived badge riding on its corner.
        let filter_face = gtk::Overlay::builder().child(&gtk::Image::from_icon_name("vox-filter-symbolic")).build();
        filter_face.add_overlay(&self.filter_badge);
        filter_face.set_measure_overlay(&self.filter_badge, false);
        self.filter_button.set_child(Some(&filter_face));
        self.filter_button.add_css_class("filter-button");
        // An icon's button, flat in the header as the others are: a child of its own does not make it one by itself.
        if let Some(inner) = self.filter_button.first_child() {
            inner.add_css_class("image-button");
        }
        self.filter_button.set_menu_model(Some(&self.filter_menu(false, &[])));
        header.pack_end(&self.filter_button);

        // Typing in the list searches, as GNOME's lists do: Go To opens with the letters typed.
        let typing = gtk::EventControllerKey::new();
        typing.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| {
                let Some(letter) = crate::palette::typed(key, modifiers) else { return glib::Propagation::Proceed };
                this.palette.open(&this, &letter.to_string());
                glib::Propagation::Stop
            }
        ));
        self.list_box.add_controller(typing);
        let typing = gtk::EventControllerKey::new();
        typing.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, modifiers| {
                let Some(letter) = crate::palette::typed(key, modifiers) else { return glib::Propagation::Proceed };
                this.palette.open(&this, &letter.to_string());
                glib::Propagation::Stop
            }
        ));
        self.favorites_grid.add_controller(typing);
        // Tiles are sorted as rows are, by the same places, so they too hold still under the pointer.
        let positions = self.positions.clone();
        self.favorites_grid.set_sort_func(move |left, right| {
            let positions = positions.borrow();
            let place = |tile: &gtk::FlowBoxChild| positions.get(tile.widget_name().as_str()).copied().unwrap_or(usize::MAX);
            place(left).cmp(&place(right)).into()
        });
        self.favorites_grid.connect_selected_children_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.sync_selection()
        ));
        self.favorites_grid.connect_child_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, tile| this.open_conversation(&tile.widget_name())
        ));
        // A flow box rings the bell where Down finds no tile below; the grid goes on into the list's first row, as
        // a list box moves the focus on where it ends.
        self.favorites_grid.connect_keynav_failed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, direction| {
                if direction == gtk::DirectionType::Down && this.list_box.child_focus(gtk::DirectionType::TabForward) {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        // Rows stay in the list box across refreshes and are sorted into place (`render_list`).
        let positions = self.positions.clone();
        self.list_box.set_sort_func(move |left, right| {
            let positions = positions.borrow();
            let place = |row: &gtk::ListBoxRow| positions.get(row.widget_name().as_str()).copied().unwrap_or(usize::MAX);
            place(left).cmp(&place(right)).into()
        });
        let scrolled = self.list_scroller.clone();
        // The grid of favourites (when chosen) over the list, scrolling with it: the list's arrow keys go on into the
        // grid above its first row, as GTK moves the focus on where a list ends.
        let list_column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        list_column.append(&self.favorites_heading);
        list_column.append(&self.favorites_grid);
        list_column.append(&self.list_box);
        scrolled.set_child(Some(&list_column));
        // The filter's name over the list while it narrows it, with Show All, as a list's heading; its empty state in
        // the list's place.
        self.filter_bar.append(&self.filter_title);
        // Translators: beside the filter's name over the conversation list (Unread, Mentions, Favorites, Archived):
        // back to every conversation.
        let show_all = gtk::Button::builder().label(tr("Show All")).css_classes(["flat", "small"]).valign(gtk::Align::Center).build();
        show_all.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.set_accounts_shown(None);
                this.set_show(Show::All);
            }
        ));
        self.filter_bar.append(&show_all);
        self.list_stack.add_named(&scrolled, Some("list"));
        self.list_stack.add_named(&self.filter_empty, Some("empty"));
        let sidebar_box = self.sidebar_box.clone();
        sidebar_box.append(&self.filter_bar);
        sidebar_box.append(&self.list_stack);
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_top_bar(&header);
        sidebar_view.add_top_bar(&self.connection_banner);
        self.connection_banner.connect_button_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.retry_connection()
        ));
        // Rows do not move under a pointer in use: a click aimed at one row would open another (`sort_rows`).
        let motion = gtk::EventControllerMotion::new();
        motion.connect_enter(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _, _| {
                this.pointer_in_list.set(true);
                this.pointer_moved.set(std::time::Instant::now());
            }
        ));
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _, _| this.pointer_moved.set(std::time::Instant::now())
        ));
        motion.connect_leave(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                this.pointer_in_list.set(false);
                this.apply_pending_sort();
            }
        ));
        scrolled.add_controller(motion);
        sidebar_view.set_content(Some(&sidebar_box));
        // The account at the sidebar's foot.
        let sidebar_column = adw::ToolbarView::builder().content(&sidebar_view).build();
        sidebar_column.add_bottom_bar(&self.account_foot());
        self.split.set_sidebar(Some(&adw::NavigationPage::new(&sidebar_column, tr("Conversations"))));
        self.split.set_content(Some(&self.content));
        // The selection is the open conversation's row: GTK moves it with the keyboard's focus, and it is put back,
        // so browsing the list leaves the highlight where the conversation is (`sync_selection`).
        self.list_box.connect_row_selected(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.sync_selection()
        ));
        // The list's selection changing is told to screen readers only when the selected row has the keyboard's
        // focus. Orca moves its focus to a list whose selection changes and reads the selected row, so a conversation
        // opened from Go To, a notification or a search read the list ("Conversations, grouping, List with 8 items"
        // and the row) while the focus is in the composer, and a step down the list read the open conversation's row
        // again after the row stepped to, as the selection is put back there (GTK says the step's change after that).
        // GTK tells screen readers from this signal, in a handler of its own connected when the window is shown, after
        // this one, which ends the emission first. The rows' own selected state still changes, and the focus on the
        // row stepped to is told as before.
        self.list_box.connect_selected_rows_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |list| {
                let focus = gtk::prelude::GtkWindowExt::focus(&this.window);
                let focused = list.selected_row().is_some_and(|row| focus.is_some_and(|focus| focus == *row.upcast_ref::<gtk::Widget>() || focus.is_ancestor(&row)));
                if !focused {
                    list.stop_signal_emission_by_name("selected-rows-changed");
                }
            }
        ));
        // Collapsed to one page at a time, the list shows no selected row (the HIG's sidebars); widened, the open
        // conversation's row is selected again. The banner under the conversation's header shows only then.
        self.split.connect_collapsed_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |split| {
                let mode = if split.is_collapsed() { gtk::SelectionMode::None } else { gtk::SelectionMode::Single };
                this.list_box.set_selection_mode(mode);
                this.favorites_grid.set_selection_mode(mode);
                this.sync_selection();
                this.show_connection();
            }
        ));

        self.list_box.connect_row_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, row| {
                this.open_conversation(&row.widget_name());
            }
        ));

        self.stack.add_named(&self.sign_in_page(), Some("sign-in"));
        self.stack.add_named(&self.split, Some("main"));
        // Translators: while the window connects to the server as it starts.
        let loading = adw::StatusPage::builder().title(tr("Connecting")).child(&adw::Spinner::new()).build();
        self.stack.add_named(&with_bare_header(&loading), Some("loading"));
        self.toasts.set_child(Some(&self.stack));
        self.window.set_content(Some(&self.toasts));

        let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 640sp").expect("a valid condition"));
        breakpoint.add_setter(&self.split, "collapsed", Some(&true.to_value()));
        self.window.add_breakpoint(breakpoint);
        // F6 and Shift+F6 between the areas, Ctrl+L to the composer.
        crate::areas::install(self, &self.split);
    }

    fn add_actions(self: &Rc<Self>, app: &adw::Application) {
        let about = gio::SimpleAction::new("about", None);
        about.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.show_about()
        ));
        app.add_action(&about);
        let preferences = gio::SimpleAction::new("preferences", None);
        preferences.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| crate::preferences::show(&this)
        ));
        app.add_action(&preferences);
        // Preferences at a setting's row, by its id in `vox_core::settings_rows` ("start-at-login"): what Go To does
        // with a setting found by name. An id it does not know opens Preferences as they open.
        let preferences_row = gio::SimpleAction::new("preferences-row", Some(glib::VariantTy::STRING));
        preferences_row.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| match parameter.and_then(|value| value.get::<String>()).as_deref().and_then(vox_core::settings_rows::SettingId::parse) {
                Some(id) => crate::preferences::show_row(&this, id),
                None => crate::preferences::show(&this),
            }
        ));
        app.add_action(&preferences_row);
        // No item marked until the server tells the status (`vox_core::statuses::Own::key`).
        let status = gio::SimpleAction::new_stateful("status", Some(glib::VariantTy::STRING), &"".to_variant());
        status.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |action, parameter| {
                let Some(value) = parameter.and_then(|value| value.get::<String>()) else { return };
                if this.session().is_none() {
                    return;
                }
                let status = vox_core::statuses::parse(&value);
                if vox_core::statuses::key(status).is_none() {
                    return;
                }
                action.set_state(&value.to_variant());
                // The foot, the menu and the top bar icon show the server's status once it answers (put back where
                // it refused).
                let app = this.driver().app();
                tasks::run(async move { app.set_status(Origin::Person(Gesture::Menu), status).await }, glib::clone!(
                    #[weak]
                    this,
                    move |outcome| {
                        // The accounts it failed for are named, with more than one.
                        if let Some(words) = outcome.say(Action::SetPresence, &this.labels()) {
                            this.toast(&words);
                        }
                    }
                ));
            }
        ));
        app.add_action(&status);
        let add_account = gio::SimpleAction::new("add-account", None);
        add_account.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.add_account(None)
        ));
        app.add_action(&add_account);
        // An account's settings in Preferences, by its key.
        let account_settings = gio::SimpleAction::new("account-settings", Some(glib::VariantTy::STRING));
        account_settings.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                if let Some(key) = parameter.and_then(|value| value.get::<String>()) {
                    crate::preferences::show_account(&this, &vox_core::store::AccountKey::from_kept(key));
                }
            }
        ));
        app.add_action(&account_settings);
        // Signing in again to an account the server signed out, by its key: the sign-in page with its server.
        let sign_in_again = gio::SimpleAction::new("sign-in-again", Some(glib::VariantTy::STRING));
        sign_in_again.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                let Some(key) = parameter.and_then(|value| value.get::<String>()) else { return };
                if let Some(account) = this.store.files().accounts().into_iter().find(|account| account.key() == key) {
                    this.add_account(Some(&account.server));
                }
            }
        ));
        app.add_action(&sign_in_again);
        let sign_out = gio::SimpleAction::new("sign-out", None);
        sign_out.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.sign_out()
        ));
        app.add_action(&sign_out);
        let new_conversation = gio::SimpleAction::new("new-conversation", None);
        new_conversation.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.new_conversation()
        ));
        app.add_action(&new_conversation);
        // Notifications open their conversation; one that launched the app, once the account is connected.
        let open = gio::SimpleAction::new("open-conversation", Some(glib::VariantTy::STRING));
        open.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                if let Some(token) = parameter.and_then(|value| value.get::<String>()) {
                    this.window.present();
                    this.when_ready(move |this| this.open_conversation(&token));
                }
            }
        ));
        app.add_action(&open);
        // A message's notification opens its conversation at the message, as Go To's message hits do.
        let open_message = gio::SimpleAction::new("open-message", Some(glib::VariantTy::new("(sx)").expect("a valid type")));
        open_message.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                if let Some((token, id)) = parameter.and_then(|value| value.get::<(String, i64)>()) {
                    this.window.present();
                    this.when_ready(move |this| crate::palette::open_message(this, &token, id, None));
                }
            }
        ));
        app.add_action(&open_message);
        // A message's notification's Mark as Read: the conversation read up to its last message, the window left as
        // it is.
        let mark_read = gio::SimpleAction::new("mark-read", Some(glib::VariantTy::STRING));
        mark_read.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                if let Some(token) = parameter.and_then(|value| value.get::<String>()) {
                    this.when_ready(move |this| this.mark_read_here(&token));
                }
            }
        ));
        app.add_action(&mark_read);
        // An incoming call's Answer, and Answer with Video: answering joins at once, without the sheet before joining.
        for (name, video) in [("join-call", false), ("join-call-video", true)] {
            let join = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            join.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, parameter| {
                    if let Some(token) = parameter.and_then(|value| value.get::<String>()) {
                        this.join_call(&token, video, vox_core::call_basics::Entry::Answer);
                    }
                }
            ));
            app.add_action(&join);
        }
        // A click on the missed call of a call that rang out: its conversation, and the desktop takes the notification
        // away, so the call's end does not bring it back.
        let open_missed = gio::SimpleAction::new("open-missed-call", Some(glib::VariantTy::STRING));
        open_missed.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                if let Some(token) = parameter.and_then(|value| value.get::<String>()) {
                    this.driver_for(&token).forget_missed(ConversationKey::token_of(&token));
                    this.window.present();
                    this.open_conversation(&token);
                }
            }
        ));
        app.add_action(&open_missed);
        // A missed call's Join, for a call that rang out: joins it as Answer does while it goes on; once it has ended,
        // opens its conversation and says so, rather than starting a new call.
        let join_missed = gio::SimpleAction::new("join-missed-call", Some(glib::VariantTy::STRING));
        join_missed.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                let Some(token) = parameter.and_then(|value| value.get::<String>()) else { return };
                if this.driver_for(&token).missed_goes_on(ConversationKey::token_of(&token)) {
                    this.join_call(&token, false, vox_core::call_basics::Entry::Answer);
                } else {
                    this.window.present();
                    this.open_conversation(&token);
                    this.toast(tr("The call has ended"));
                }
            }
        ));
        app.add_action(&join_missed);
        // A waiting call's Hold & Answer (call waiting): the call this client is in goes on hold, and this one is answered.
        let hold_and_answer = gio::SimpleAction::new("hold-and-answer", Some(glib::VariantTy::STRING));
        hold_and_answer.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                if let Some(token) = parameter.and_then(|value| value.get::<String>()) {
                    this.hold_and_answer(&token, false);
                }
            }
        ));
        app.add_action(&hold_and_answer);
        let dismiss = gio::SimpleAction::new("dismiss-call", Some(glib::VariantTy::STRING));
        dismiss.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                if let Some(token) = parameter.and_then(|value| value.get::<String>()) {
                    this.dismiss_call(&token);
                }
            }
        ));
        app.add_action(&dismiss);
        let sort_order = gio::SimpleAction::new_stateful("sort-order", Some(glib::VariantTy::STRING), &self.sort_order().key().to_variant());
        sort_order.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |action, parameter| {
                let Some(key) = parameter.and_then(|value| value.get::<String>()) else { return };
                action.set_state(&key.to_variant());
                this.set_sort_order(SortOrder::parse(&key));
            }
        ));
        app.add_action(&sort_order);
        // What the list shows: the filter's Show section, one at a time.
        let list_filter = gio::SimpleAction::new_stateful("list-filter", Some(glib::VariantTy::STRING), &self.state.borrow().show.key().to_variant());
        list_filter.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |action, parameter| {
                let Some(key) = parameter.and_then(|value| value.get::<String>()) else { return };
                action.set_state(&key.to_variant());
                this.set_show(Show::parse(&key));
            }
        ));
        app.add_action(&list_filter);
        // The filter's Accounts section: every account's conversations (an empty key), or one account's.
        let list_accounts = gio::SimpleAction::new_stateful("list-accounts", Some(glib::VariantTy::STRING), &self.store.settings().account_filter.to_variant());
        list_accounts.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |action, parameter| {
                let Some(key) = parameter.and_then(|value| value.get::<String>()) else { return };
                action.set_state(&key.to_variant());
                this.set_accounts_shown((!key.is_empty()).then(|| vox_core::store::AccountKey::from_kept(key)));
            }
        ));
        app.add_action(&list_accounts);
        // Find in the open conversation, and search them all, wherever the focus is.
        let find = gio::SimpleAction::new("find", None);
        find.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                if let Some(view) = this.open_view() {
                    view.show_search();
                }
            }
        ));
        app.add_action(&find);
        // Search Messages (Ctrl+Shift+K), and Ctrl+Shift+F quietly for the same: Go To's message mode, with the text
        // selected in the timeline.
        for name in ["search-messages", "search-all"] {
            let search_all = gio::SimpleAction::new(name, None);
            search_all.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _| this.palette.open_messages(&this, crate::palette::selected_text(&this))
            ));
            app.add_action(&search_all);
        }
        let shortcuts = gio::SimpleAction::new("shortcuts", None);
        shortcuts.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| crate::shortcuts::show(&this.window)
        ));
        app.add_action(&shortcuts);
        // Moving between conversations: the next or previous in the list as shown, or only those unread.
        for (name, by, unread) in [("previous-conversation", -1, false), ("next-conversation", 1, false), ("previous-unread", -1, true), ("next-unread", 1, true)] {
            let action = gio::SimpleAction::new(name, None);
            action.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _| this.step_conversation(by, unread)
            ));
            app.add_action(&action);
        }
        let attach = gio::SimpleAction::new("attach", None);
        attach.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                if let Some(view) = this.open_view() {
                    view.choose_file();
                }
            }
        ));
        app.add_action(&attach);
        let status_message = gio::SimpleAction::new("status-message", None);
        status_message.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                let Some(session) = this.session() else { return };
                let client = session.client.clone();
                // The message as the server has it now, set elsewhere too.
                tasks::run(async move { client.own_status().await.ok().flatten() }, glib::clone!(
                    #[weak]
                    this,
                    move |status| {
                        let (icon, message) = status.map(|status| (status.icon, status.message)).unwrap_or_default();
                        crate::status_dialog::show(&this, icon, message);
                    }
                ));
            }
        ));
        app.add_action(&status_message);
        let search = gio::SimpleAction::new("go-to", None);
        search.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.palette.toggle(&this)
        ));
        app.add_action(&search);
    }

    /// Starts or joins the conversation's call, or brings its window forward when this client is in it already.
    /// A call this client is in elsewhere is hung up first: one call at a time. How it is entered (`entry`) says
    /// whether the sheet before joining comes first (`vox_core::call_basics::shows_sheet`).
    pub fn start_call(self: &Rc<Self>, session: Session, conversation: Conversation, video: bool, entry: vox_core::call_basics::Entry) {
        self.start_call_holding(session, conversation, video, entry, false);
    }

    /// As [`Window::start_call`]; with `holding` (a waiting call's Hold & Answer) the call this client is in, where it
    /// is up and none is held, goes on hold rather than being hung up: its window hides, muted, and the new call's
    /// window says "On hold: …" with Resume.
    fn start_call_holding(self: &Rc<Self>, session: Session, conversation: Conversation, video: bool, entry: vox_core::call_basics::Entry, holding: bool) {
        let token = conversation.token.clone();
        // Its ring is answered, and a call that rang out here and is joined now is no longer missed: what shows them
        // goes at the store's next take (`draw_calls`).
        let sheet = vox_core::call_basics::shows_sheet(entry, crate::call_window::needs_consent(&session, &conversation));
        let driver = self.entry_of(&session).driver;
        // The call on hold's own conversation: joining it is Resume.
        if driver.held_call().is_some_and(|(held, _)| Some(held) == driver.key(&token)) {
            self.resume_call();
            return;
        }
        let start = match holding {
            false => driver.start_call(&token, sheet),
            true => {
                let answered = driver.answer_holding(&token, sheet);
                if let Some((_, held)) = answered.held {
                    let window = self.call.borrow_mut().take().filter(|window| window.generation() == held);
                    if let Some(window) = window {
                        window.set_held(true);
                        *self.held.borrow_mut() = Some(window);
                    }
                }
                answered.start
            }
        };
        match start {
            Start::Present(_) => {
                let window = self.call.borrow().clone();
                if let Some(window) = window {
                    window.present();
                }
            }
            Start::Begin { generation, replaces } => {
                // The call this replaces (here or elsewhere, joining, in it, or failed) is hung up and its window
                // closed; one that ended already only closes.
                let previous = self.call.borrow_mut().take();
                if let Some(previous) = previous {
                    let tells_server = replaces.as_ref().is_some_and(|(_, replaced, phase)| *replaced == previous.generation() && phase.tells_server());
                    self.tear_down(&previous, tells_server);
                }
                let window = crate::call_window::CallWindow::start(self, generation, session, conversation, video, sheet);
                *self.call.borrow_mut() = Some(window);
            }
        }
        self.show_hold_lines();
        self.refresh_call_buttons();
    }

    /// A waiting call's Hold & Answer (its dialog or notification): as [`Window::join_call`], with the call this
    /// client is in put on hold rather than hung up.
    pub fn hold_and_answer(self: &Rc<Self>, token: &str, video: bool) {
        let driver = self.driver_for(token);
        let (Some(session), Some(conversation)) = (driver.session(), driver.conversation(ConversationKey::token_of(token))) else {
            self.toast(tr("The call's conversation is not in the list"));
            return;
        };
        self.start_call_holding(session, conversation, video, vox_core::call_basics::Entry::Answer, true);
    }

    /// Resume, beside "On hold: …" (or in the held call's own window): the call on hold is this client's call again,
    /// its window in front and unmuted as the person had it, and the current one, where one is up, goes on hold in
    /// its place. Nothing while the current call is on its way in.
    pub fn resume_call(self: &Rc<Self>) {
        let Some(swap) = self.call_driver().resume_held() else {
            self.toast(tr("Join or hang up the current call first"));
            return;
        };
        let resumed = self.held.borrow_mut().take().filter(|window| window.generation() == swap.resumed.1);
        let current = self.call.borrow_mut().take();
        if let Some(current) = current {
            if swap.held.as_ref().is_some_and(|(_, held)| *held == current.generation()) {
                current.set_held(true);
                *self.held.borrow_mut() = Some(current);
            } else {
                *self.call.borrow_mut() = Some(current);
            }
        }
        if let Some(resumed) = resumed {
            resumed.set_held(false);
            resumed.present();
            *self.call.borrow_mut() = Some(resumed);
        }
        self.show_hold_lines();
        self.refresh_call_buttons();
    }

    /// The call windows' lines for the call on hold: "On hold: …" with Resume in the current call's window; with no
    /// call current, the held call's own window back in front, saying it is on hold, so it is not left unseen.
    fn show_hold_lines(self: &Rc<Self>) {
        self.show_held_rows();
        let held = self.held.borrow().clone();
        let current = self.call.borrow().clone();
        if let Some(current) = &current {
            current.show_hold_line(held.as_ref().map(|held| vox_core::calls::on_hold_line(held.name())));
        }
        if let Some(held) = &held {
            held.show_hold_line(current.is_none().then(|| vox_core::calls::on_hold_subtitle().to_string()));
            if current.is_none() {
                held.present();
            }
        }
    }

    /// The rows of the conversation whose call is on hold, and of the one that was, drawn again: their call marks
    /// follow the call manager's held call (`CallManager::call_mark`).
    fn show_held_rows(self: &Rc<Self>) {
        let now = self.app.calls().held().map(|(key, _)| key.id());
        let before = self.held_row.replace(now.clone());
        if before != now {
            for id in [before, now].into_iter().flatten() {
                self.refresh_row(&id);
            }
        }
    }

    /// Hangs up the call on hold, if any (Quit).
    fn hang_up_held(self: &Rc<Self>) {
        let generation = self.held.borrow().as_ref().map(|window| window.generation());
        if let Some(generation) = generation {
            self.hang_up(generation);
        }
    }

    /// Joins a conversation's call by its token (an incoming call's Join, or Join with Video; the call bar's Join):
    /// opens the conversation and joins.
    /// With the window closed into the background, the call's window opens alone, as answering a phone shows the
    /// call rather than the app.
    pub fn join_call(self: &Rc<Self>, token: &str, video: bool, entry: vox_core::call_basics::Entry) {
        let shown = self.window.is_visible();
        let driver = self.driver_for(token);
        let (Some(session), Some(conversation)) = (driver.session(), driver.conversation(ConversationKey::token_of(token))) else {
            self.window.present();
            self.toast(tr("The call's conversation is not in the list"));
            return;
        };
        if shown {
            self.window.present();
            self.open_conversation(token);
        }
        self.start_call(session, conversation, video, entry);
    }

    /// The call's window, while it is the one in front: Go To shows over it then (Ctrl+K pressed there).
    pub fn call_window_in_front(&self) -> Option<adw::Window> {
        self.call.borrow().as_ref().and_then(|call| call.active_window())
    }

    /// Brings the call's window forward (the top bar icon's Show Call).
    pub fn show_call(&self) {
        let window = self.call.borrow().clone();
        match window {
            Some(window) => window.present(),
            None => self.window.present(),
        }
    }

    /// Preferences, Calls' Global Mute Key: a cancel kept from an earlier call is forgotten, and the desktop is asked
    /// now (its own dialog, where no key is chosen yet). During a call, the call binds it; outside one it is let go
    /// once chosen, and a toast says the key the desktop tells.
    pub fn choose_mute_key(self: &Rc<Self>) {
        let mut settings = self.store.settings();
        if settings.mute_key_declined {
            settings.mute_key_declined = false;
            let _ = self.store.save_settings(&settings);
        }
        let call = self.call.borrow().clone();
        if let Some(call) = call {
            call.bind_mute_shortcut();
            return;
        }
        // Translators: what the system's keyboard shortcut dialog says the app's global key does.
        let description = tr("Mute or unmute the call").to_string();
        tasks::run(
            vox_linux::shortcuts::choose_mute(description),
            glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |chosen| match chosen {
                    // Translators: a toast after Preferences' Global Mute Key: {key} is the key as the desktop words it.
                    Ok(Some(key)) => {
                        let toast = adw::Toast::new(&fill(tr("The global mute key is {key}"), &[("key", &key_words(&key))]));
                        toast.set_use_markup(false);
                        this.add_toast(toast);
                    }
                    Ok(None) => {}
                    Err(vox_linux::shortcuts::ShortcutError::Declined) => {
                        log::info!("no global mute key: its question was cancelled, kept until Preferences asks again");
                        let mut settings = this.store.settings();
                        settings.mute_key_declined = true;
                        let _ = this.store.save_settings(&settings);
                    }
                    Err(error) => {
                        log::warn!("no global mute key: {error}");
                        // Translators: a toast after Preferences' Global Mute Key, where the desktop has no global keys
                        // (no GlobalShortcuts portal) or refused.
                        this.toast(tr("This desktop offers no global keys"));
                    }
                }
            ),
        );
    }

    /// Mutes or unmutes this client's call (the top bar icon's Mute and Unmute, the global mute key).
    pub fn toggle_call_mute(&self) {
        let window = self.call.borrow().clone();
        if let Some(window) = window {
            window.toggle_mute();
        }
    }

    /// Leaves this client's call (the top bar icon's Leave Call).
    pub fn leave_call(self: &Rc<Self>) {
        let generation = self.call_driver().calls(|controls| controls.current().map(|(_, generation, _)| generation));
        if let Some(generation) = generation {
            self.hang_up(generation);
        }
    }

    /// Dismisses an incoming call (its notification's or its dialog's Dismiss): that call stops ringing here, and its
    /// sound, dialog and notification go at the store's next take (`draw_calls`); other calls ring on. A call that
    /// rang out already stays missed. A notification of a ring that is over goes at once.
    pub fn dismiss_call(&self, token: &str) {
        if !self.driver_for(token).decline_call(ConversationKey::token_of(token)) {
            if let Some(app) = self.window.application() {
                crate::ring_notification::withdraw(&app, token);
            }
        }
    }

    /// Hangs up the call of `generation` (its window's Hang Up or close button, Ctrl+W): over here at once, the
    /// media stopped and the window closed, then the server is told. Hanging up a call that is no longer the
    /// current one (it ended, or another replaced it) only closes its window.
    pub fn hang_up(self: &Rc<Self>, generation: Generation) {
        let phase = self.driver().calls(|controls| controls.hang_up(generation));
        let window = self.call.borrow().clone().filter(|window| window.generation() == generation);
        if let Some(window) = window {
            self.call.borrow_mut().take();
            self.tear_down(&window, phase.is_some_and(|phase| phase.tells_server()));
        }
        // The call on hold, hung up from its own window: it was in the call, so the server is told.
        let held = self.held.borrow().clone().filter(|window| window.generation() == generation);
        if let Some(window) = held {
            self.held.borrow_mut().take();
            let was_held = self.driver().held_over(generation);
            self.tear_down(&window, was_held);
        }
        self.show_hold_lines();
        self.refresh_call_buttons();
    }

    /// Hangs up whatever call this client has in `token` (the conversation header's Leave), the call on hold too.
    pub fn hang_up_in(self: &Rc<Self>, token: &str) {
        let bare = ConversationKey::token_of(token);
        let held = self.held.borrow().as_ref().filter(|held| held.token() == bare).map(|held| held.generation());
        if let Some(generation) = held {
            self.hang_up(generation);
            return;
        }
        let generation = self.driver_for(token).calls(|controls| controls.current().filter(|(current, _, _)| *current == bare).map(|(_, generation, _)| generation));
        if let Some(generation) = generation {
            self.hang_up(generation);
        }
    }

    /// Ends the call of `generation` for everyone (a moderator's End Call for Everyone, asked about first). Local
    /// first, as hanging up is; then Talk is asked over the call's own Nextcloud session, the one that is in the call
    /// (`DELETE call` with `all`). Talk ends a call for everyone only for a session that is in it, so the call's own
    /// leave (which takes its session out of the conversation) waits until Talk has answered. Refused or
    /// unanswered, the person has still left: the leave goes on as any other, and a toast says the call goes on.
    pub fn end_call_for_everyone(self: &Rc<Self>, generation: Generation) {
        let phase = self.driver().calls(|controls| controls.hang_up(generation));
        let window = self.call.borrow().clone().filter(|window| window.generation() == generation);
        let Some(window) = window else { return };
        self.call.borrow_mut().take();
        let leaving = window.tear_down();
        window.close_window();
        self.refresh_call_buttons();
        let (Some(phase), Some((call, client))) = (phase, leaving) else { return };
        if !phase.tells_server() {
            return;
        }
        let token = window.token().to_string();
        let driver = self.entry(&window.account()).map_or_else(|| self.driver(), |entry| entry.driver);
        driver.leaving(generation, &token, client.clone(), call.over_hpb());
        let session = call.nextcloud_session();
        driver.calls(|controls| controls.left_behind(generation, session));
        self.leaving_calls.borrow_mut().push(call.clone());
        let left = call.clone();
        tasks::run(async move {
            let ended = match tokio::time::timeout(vox_core::driver::LEAVE_DEADLINE, client.leave_call(&IntentTicket::person(), &token, true)).await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err(format!("no answer within {} seconds", vox_core::driver::LEAVE_DEADLINE.as_secs())),
            };
            // Ended or not, this client leaves: the call's own leave closes its connections and its session.
            let left = if ended.is_ok() { Ok(()) } else { AccountDriver::leave_call(&IntentTicket::person(), &client, &token).await };
            call.leave(&IntentTicket::person(), false);
            drop(call);
            (ended, left)
        }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |(ended, outcome): (Result<(), String>, Result<(), LeaveFailure>)| {
                this.leaving_calls.borrow_mut().retain(|call| !Arc::ptr_eq(call, &left));
                if let Err(error) = ended {
                    // The words are plain; the request's error, with its address, goes to the log.
                    glib::g_warning!("vox-nubis", "ending the call for everyone: {error}");
                    this.toast(tr("The call could not be ended for everyone. You left it; it goes on for the others."));
                }
                this.leave_answered(&driver, generation, outcome);
            }
        ));
    }

    /// Stops a call window's media and closes it; with `tells_server`, the server hears that this client left.
    fn tear_down(self: &Rc<Self>, window: &Rc<crate::call_window::CallWindow>, tells_server: bool) {
        let leaving = window.tear_down();
        window.close_window();
        if let (true, Some((call, client))) = (tells_server, leaving) {
            let driver = self.entry(&window.account()).map_or_else(|| self.driver(), |entry| entry.driver);
            self.leave_on_server(&driver, window.generation(), window.token().to_string(), call, client);
        }
    }

    /// On Quit: the call hung up, and its leave, for the shutdown to wait on briefly: the call's own leave (the call,
    /// the HPB's session, the conversation) seen through, Talk told once.
    fn hang_up_for_quit(self: &Rc<Self>) -> Option<impl std::future::Future<Output = ()>> {
        let (generation, phase) = self.call_driver().calls(|controls| controls.current().map(|(_, generation, phase)| (generation, phase)))?;
        self.driver().calls(|controls| controls.hang_up(generation));
        let window = self.call.borrow_mut().take()?;
        let (call, client) = window.tear_down()?;
        let token = window.token().to_string();
        if !phase.tells_server() {
            return None;
        }
        let answer = call.leave_answered(&vox_core::driver::LEAVE_ON_QUIT);
        // The other accounts shown in the call get their earlier status back in the same few seconds.
        let driver = self.call_driver();
        let statuses = driver.key(&token).map(|key| driver.app().call_ended(key));
        Some(async move {
            let statuses = async move {
                if let Some(statuses) = statuses {
                    statuses.await;
                }
            };
            let _ = tokio::join!(AccountDriver::leave_through_call(&vox_core::driver::LEAVE_ON_QUIT, &client, &token, answer), call.ended(), statuses);
            drop(call);
        })
    }

    /// The person chose to join in the sheet before joining: joining the call of `generation` goes on, unless it was
    /// hung up.
    pub fn call_ready(self: &Rc<Self>, generation: Generation) -> bool {
        let current = self.driver().calls(|controls| controls.ready(generation));
        self.refresh_call_buttons();
        current
    }

    /// The join of `generation` came through with `call`. False when the person hung up or moved on meanwhile:
    /// the call that arrived is left at once, rather than stay in it unseen.
    pub fn call_joined(self: &Rc<Self>, generation: Generation, token: &str, call: Arc<vox_call::call::Call>, client: Client) -> bool {
        let driver = self.call_driver();
        let current = driver.call_joined(generation);
        if current {
            self.refresh_call_buttons();
        } else {
            self.leave_on_server(&driver, generation, token.to_string(), call, client);
        }
        current
    }

    /// Joining the call of `generation` failed (the window says why).
    pub fn call_failed(self: &Rc<Self>, generation: Generation) {
        if self.driver().calls(|controls| controls.failed(generation)) {
            self.refresh_call_buttons();
        }
    }

    /// The call of `generation` ended without this client leaving: everyone else left, a moderator ended it for
    /// everyone, or the signaling was lost.
    pub fn call_ended(self: &Rc<Self>, generation: Generation) {
        let driver = self.driver();
        if driver.calls(|controls| controls.ended(generation)) {
            self.refresh_call_buttons();
        } else if driver.held_over(generation) {
            // The call on hold ended for the others: its hidden window goes at once, and with it the line naming it.
            let window = self.held.borrow_mut().take();
            if let Some(window) = window {
                self.tear_down(&window, false);
            }
            self.show_hold_lines();
            self.refresh_call_buttons();
        }
    }

    /// Tells the server this client left the call, within a deadline. The call's own session (`client`) is kept
    /// until the server confirms, so an unconfirmed leave can be told again at the next refresh.
    fn leave_on_server(self: &Rc<Self>, driver: &AccountDriver, generation: Generation, token: String, call: Arc<vox_call::call::Call>, client: Client) {
        driver.leaving(generation, &token, client.clone(), call.over_hpb());
        let session = call.nextcloud_session();
        driver.calls(|controls| controls.left_behind(generation, session));
        let driver = driver.clone();
        // The call's own leave tells Talk, then closes its connections and its session; its answer, within a
        // deadline, confirms it. Only the one leave goes, as Talk posts "left the call" for each.
        let answer = call.leave_answered(&IntentTicket::person());
        self.leaving_calls.borrow_mut().push(call.clone());
        let left = call.clone();
        tasks::run(async move {
            let outcome = AccountDriver::leave_through_call(&IntentTicket::person(), &client, &token, answer).await;
            drop(call);
            outcome
        }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |outcome| {
                this.leaving_calls.borrow_mut().retain(|call| !Arc::ptr_eq(call, &left));
                this.leave_answered(&driver, generation, outcome)
            }
        ));
    }

    fn leave_answered(self: &Rc<Self>, driver: &AccountDriver, generation: Generation, outcome: Result<(), LeaveFailure>) {
        // Told at most once, and not at all where the HPB takes the session out itself (`CallControls::leave_failed`);
        // tried again at each refresh while the call is on. The driver fetches the list again.
        let notice = driver.leave_answered(generation, outcome);
        self.leave_told(notice);
    }

    /// A leave was answered (here, or told again by the driver at a refresh): the person hears of a failure once, and
    /// the conversation's call is counted again as the server has it now (over when this client was the last in it,
    /// or ended for everyone): the header, the call bar and the row follow it, and the call bar's count of those still
    /// in it no longer includes this client.
    fn leave_told(&self, notice: Option<&str>) {
        if let Some(notice) = notice {
            self.toast(notice);
        }
        if let Some(view) = self.open_view() {
            view.recount_call();
        }
    }

    /// A list asked for after the call came up says its conversation has no call: the call is over here too, whether
    /// or not the signaling said so (the internal signaling does not tell a call ended for everyone).
    fn call_over(self: &Rc<Self>, generation: Generation) {
        let window = self.call.borrow().clone().filter(|window| window.generation() == generation);
        if let Some(window) = window {
            let ender = self.call_ender(window.token());
            window.ended(tr("The call has ended"), vox_core::mini_call::Ending::from_reason("", ender));
        }
        self.refresh_call_buttons();
    }

    /// Who ended a conversation's call for everyone, where its newest message in the list tells it.
    pub fn call_ender(&self, token: &str) -> Option<String> {
        let list = self.driver_for(token).list();
        let token = ConversationKey::token_of(token);
        vox_core::mini_call::ender(list.get(token).and_then(|conversation| conversation.last_message.as_ref()))
    }

    /// Redraws the open conversation's call buttons from the call's state.
    fn refresh_call_buttons(&self) {
        if let Some(view) = self.open_view() {
            view.update_call_buttons();
        }
        self.update_tray();
        crate::restart::call_changed(self);
    }

    /// Whether this client is in a call on any account, joining one or before joining, or holds one: what a restart
    /// for an update waits for (`crate::restart`).
    pub fn in_any_call(&self) -> bool {
        self.app.calls().any_call()
    }

    /// What a conversation's call buttons show.
    pub fn call_buttons(&self, token: &str, has_call: bool, can_start: bool) -> Buttons {
        self.driver_for(token).calls(|controls| controls.buttons(ConversationKey::token_of(token), has_call, can_start))
    }

    /// The sessions this client left in the conversation's call whose leave the server has not confirmed.
    pub fn sessions_left_behind(&self, token: &str) -> Vec<String> {
        let mut sessions = self.driver_for(token).calls(|controls| controls.sessions_left_behind(ConversationKey::token_of(token)));
        // The call on hold is this client's too, not the account's on another device; its Join is Resume.
        if let Some(held) = self.held.borrow().as_ref().filter(|held| held.token() == ConversationKey::token_of(token)) {
            sessions.extend(held.session());
        }
        sessions
    }

    /// Whether this client is in the conversation's call, or joining it.
    pub fn in_call(&self, token: &str) -> bool {
        self.driver_for(token).calls(|controls| controls.in_call(ConversationKey::token_of(token)))
    }

    /// The conversation's call window, while this client is in its call.
    pub fn call_window(&self, token: &str) -> Option<Rc<crate::call_window::CallWindow>> {
        if !self.in_call(token) {
            return None;
        }
        self.call.borrow().clone()
    }

    /// The raised hands in the call in `token` changed: the conversation's people list follows, where it is open.
    pub fn call_hands_changed(&self, token: &str) {
        if let Some(view) = self.open_view().filter(|view| view.token == token) {
            view.show_call_hands();
        }
    }

    /// The raised hands of this client's call in `token`, by Talk session: each one's place and how many are up.
    pub fn call_hands(&self, token: &str) -> HashMap<String, (usize, usize)> {
        self.call_window(token).map(|window| window.hand_positions()).unwrap_or_default()
    }

    /// The conversations whose call this client is in (at most one).
    pub fn open_calls(&self) -> Vec<String> {
        self.call_driver().calls(|controls| controls.current().filter(|(_, _, phase)| phase.is_active()).map(|(token, _, _)| token.to_string()).into_iter().collect())
    }

    /// Closes the open conversation's view, back to the empty one and the list.
    pub fn close_conversation(&self) {
        let open = self.state.borrow_mut().open.take();
        if let Some((key, view)) = open {
            if let Some(entry) = self.entry(&key.account) {
                entry.driver.set_open(None);
            }
            view.close();
        }
        self.content.set_title(product::NAME);
        self.content.set_child(Some(&empty_content()));
        *self.view_banner.borrow_mut() = None;
        self.split.set_show_content(false);
        self.sync_selection();
    }

    // The keyboard's areas (`crate::areas`).

    /// The areas that show, in F6's order: the sidebar, then the open conversation's; collapsed to one page at a
    /// time, only that page's.
    pub fn areas(&self) -> Vec<Area> {
        if self.stack.visible_child_name().as_deref() != Some("main") {
            return Vec::new();
        }
        let collapsed = self.split.is_collapsed();
        let mut areas = Vec::new();
        if !collapsed || !self.split.shows_content() {
            areas.push(Area::Sidebar);
        }
        if !collapsed || self.split.shows_content() {
            if let Some(view) = self.open_view() {
                areas.extend(view.areas());
            }
        }
        areas
    }

    /// The area with the keyboard's focus.
    pub fn focused_area(&self) -> Option<Area> {
        let focus = gtk::prelude::RootExt::focus(&self.window)?;
        if self.split.sidebar().is_some_and(|sidebar| focus.is_ancestor(&sidebar)) {
            return Some(Area::Sidebar);
        }
        self.open_view()?.area_of(&focus)
    }

    /// Gives an area the focus, on its place for the keyboard. Whether it took it.
    pub fn focus_area(&self, area: Area) -> bool {
        match area {
            Area::Sidebar => self.focus_sidebar(),
            _ => self.open_view().is_some_and(|view| view.focus_area(area)),
        }
    }

    /// The sidebar's place for the keyboard: the open conversation's row; else the list's, on its first row; else the
    /// sidebar's first control.
    fn focus_sidebar(&self) -> bool {
        let open = self.open_id();
        if open.and_then(|token| self.conversation_widget(&token)).is_some_and(|widget| widget.grab_focus()) {
            return true;
        }
        if self.favorites_grid.is_drawable() && self.favorites_grid.child_focus(gtk::DirectionType::TabForward) {
            return true;
        }
        if self.list_box.is_drawable() && self.list_box.child_focus(gtk::DirectionType::TabForward) {
            return true;
        }
        self.sidebar_box.child_focus(gtk::DirectionType::TabForward)
    }

    /// Whether the conversation's row in the sidebar has the keyboard's focus: a screen reader then reads the row's
    /// new last message as it changes, so the open conversation does not say a new message itself as well.
    pub fn row_focused(&self, token: &str) -> bool {
        let Some(focus) = gtk::prelude::RootExt::focus(&self.window) else { return false };
        self.conversation_widget(token).is_some_and(|widget| focus == widget || focus.is_ancestor(&widget))
    }

    /// The conversation's tile in the grid or its row in the list, where it shows now.
    fn conversation_widget(&self, named: &str) -> Option<gtk::Widget> {
        let id = self.key_of(named)?.id();
        let tile = self.tiles.borrow().get(&id).map(|tile| tile.child.clone().upcast::<gtk::Widget>());
        let row = self.rows.borrow().get(&id).map(|row| row.row.clone().upcast::<gtk::Widget>());
        tile.into_iter().chain(row).find(|widget| widget.is_drawable())
    }

    /// Alt+1 to Alt+4 (and Go To's Go to Sidebar and the rest): an area, from anywhere in the window, on its place for
    /// the keyboard. Collapsed to one page at a time, its page is brought forward first, as Ctrl+L brings the
    /// conversation's; Alt+4 opens the details when they are closed. Nothing for an area that has nothing to show: the
    /// conversation's three while none is open, the composer while it is read-only.
    pub fn go_to_area(self: &Rc<Self>, area: Area) -> bool {
        if self.stack.visible_child_name().as_deref() != Some("main") {
            return false;
        }
        let collapsed = self.split.is_collapsed();
        let mut shown_now = false;
        if area == Area::Sidebar {
            if collapsed && self.split.shows_content() {
                self.split.set_show_content(false);
                shown_now = true;
            }
        } else {
            let open = self.state.borrow().open.clone();
            let Some((key, view)) = open else { return false };
            if area == Area::Composer && !view.areas().contains(&Area::Composer) {
                return false;
            }
            if collapsed && !self.split.shows_content() {
                self.open_conversation(&key.id());
                shown_now = true;
            }
            if area == Area::Details && !view.areas().contains(&Area::Details) {
                let Some(details) = view.details() else { return false };
                details.show();
                shown_now = true;
            }
        }
        if self.focus_area(area) {
            return true;
        }
        if !shown_now {
            return false;
        }
        // A page or panel just brought forward takes the focus once it is on screen.
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(this) = weak.upgrade() {
                this.focus_area(area);
            }
        });
        true
    }

    /// Shows a page of the app's own where a conversation would be (Go To's composer for someone without a
    /// one-to-one), closing the open conversation's view.
    pub fn show_page(&self, title: &str, page: &impl IsA<gtk::Widget>) {
        let open = self.state.borrow_mut().open.take();
        self.driver().set_open(None);
        if let Some((_, view)) = open {
            view.close();
        }
        *self.view_banner.borrow_mut() = None;
        self.content.set_title(title);
        self.content.set_child(Some(page));
        self.split.set_show_content(true);
        self.sync_selection();
    }

    /// The open conversation's view, if one is open.
    pub fn open_view(&self) -> Option<Rc<ConversationView>> {
        self.state.borrow().open.as_ref().map(|(_, view)| view.clone())
    }

    /// Every account's conversations.
    pub fn conversations(&self) -> Vec<Conversation> {
        self.drivers().iter().flat_map(|driver| driver.list().all().cloned().collect::<Vec<_>>()).collect()
    }

    /// What AI agents are told the window shows (`crate::mcp`, `vox_core::mcp::views`): the conversation open, the
    /// rows the sidebar lists in their order (each named as `views::window_name` names it: the first account's by its
    /// token, another's by its id), its filter and order, and the panels open beside the conversation.
    pub fn agents_shown(&self) -> AgentsShown {
        let first = self.driver().account_key();
        let named = |key: &ConversationKey| vox_core::mcp::views::window_name(first.as_ref(), key);
        let state = self.state.borrow();
        let mut panels = Vec::new();
        if let Some(details) = state.open.as_ref().and_then(|(_, view)| view.details()) {
            if details.split().shows_sidebar() {
                panels.push("details".to_owned());
                // A page opened from the details (participants, shared items) besides their own first page.
                if let Some(tag) = details.navigation().visible_page().and_then(|page| page.tag()).filter(|tag| tag != "details") {
                    panels.push(tag.to_string());
                }
            }
        }
        AgentsShown {
            open: state.open.as_ref().map(|(key, _)| named(key)),
            rows: state.filter_shown.iter().map(named).collect(),
            filter: state.show.key().to_owned(),
            order: self.sort_order().key().to_owned(),
            panels,
            connection: if self.session().is_none() {
                "signed-out"
            } else if self.driver().is_ready() {
                "connected"
            } else {
                "connecting"
            },
        }
    }

    /// The sensitive conversations' rows and favourites' tiles on show, which a picture of the window covers.
    /// Rows and tiles are keyed by their conversation's id (`ConversationKey::id`), on every account.
    pub fn sensitive_widgets(&self) -> Vec<gtk::Widget> {
        let sensitive = |named: &str| self.is_sensitive(named);
        let rows = self.rows.borrow();
        let tiles = self.tiles.borrow();
        rows.iter()
            .filter(|(token, _)| sensitive(token))
            .map(|(_, row)| row.row.clone().upcast::<gtk::Widget>())
            .chain(tiles.iter().filter(|(token, _)| sensitive(token)).map(|(_, tile)| tile.child.clone().upcast::<gtk::Widget>()))
            .filter(|widget| widget.is_drawable())
            .collect()
    }

    /// Whether the conversation `named` (its id, or a bare token as [`Window::key_of`] takes it) is sensitive, on
    /// whichever account it is, by its own flag or its federated pair's: its row is covered in a picture, and no
    /// picture of the window is taken while it is open or in the call.
    pub fn is_sensitive(&self, named: &str) -> bool {
        self.key_of(named).is_some_and(|key| self.app.is_sensitive(&key))
    }

    /// Opens a conversation fetched on its own on `driver`'s account (a breakout room the list has not brought yet, one
    /// just made, New Conversation "As" an account): into that account's list, then open.
    pub fn show_conversation_in(self: &Rc<Self>, driver: &AccountDriver, conversation: Conversation) {
        let named = driver.key(&conversation.token).map(|key| key.id()).unwrap_or_else(|| conversation.token.clone());
        driver.answer(conversation);
        self.render_list();
        self.open_conversation(&named);
    }

    /// The server no longer accepts the app password (revoked, or the user removed): everything stops, and sign-in
    /// shows, rather than retrying into Nextcloud's brute-force throttle.
    pub fn signed_out_by_server(self: &Rc<Self>) {
        self.driver().signed_out_by_server();
    }

    /// The driver says the server no longer accepts the app password: sign-in shows.
    fn show_signed_out_by_server(self: &Rc<Self>) {
        self.driver().set_open(None);
        let open = self.state.borrow_mut().open.take();
        if let Some((_, view)) = open {
            view.close();
        }
        self.forget_kept_conversation();
        self.content.set_child(Some(&empty_content()));
        self.stack.set_visible_child_name("sign-in");
        self.toast(tr("The server no longer accepts this sign-in: sign in again"));
        self.update_tray();
        crate::search_provider::signed_out();
    }

    /// Keeps the app running while its window is hidden (or lets it end with the window).
    pub fn set_background(&self, on: bool) {
        thread_local! {
            static HOLD: std::cell::RefCell<Option<gio::ApplicationHoldGuard>> = const { std::cell::RefCell::new(None) };
        }
        let Some(app) = self.window.application() else { return };
        HOLD.with(|hold| {
            let mut hold = hold.borrow_mut();
            if on && hold.is_none() {
                *hold = Some(app.hold());
            } else if !on {
                *hold = None;
            }
        });
    }

    /// What the top bar icon and the launcher's count show (`crate::tray`): who is signed in and their status, how many
    /// conversations have unread messages that alert and the newest of them (the store's summary, breakout rooms
    /// counted in their main conversation), the call ringing and the call this client is in, and the icon's settings.
    pub fn tray_view(&self) -> vox_linux::tray::View {
        let settings = self.store.settings();
        // A ring on any account the filter keeps, named by its id (`ConversationKey::id`).
        let accounts = self.accounts_shown();
        let ringing = self.drivers().into_iter().filter(|driver| driver.account_key().is_some_and(|key| accounts.keeps(&key))).find_map(|driver| {
            let (key, list, ringing_tokens) = (driver.account_key()?, driver.list(), driver.ringing());
            let conversation = list.all().find(|conversation| ringing_tokens.contains(&conversation.token))?;
            let announcement = vox_core::calls::announce(conversation);
            let (answer, _, decline) = announcement.buttons();
            Some(vox_linux::tray::Ringing { token: key.conversation(conversation.token.clone()).id(), title: announcement.notification_title(), answer: answer.into(), decline: decline.into() })
        });
        let call_driver = self.call_driver();
        let list = call_driver.list();
        let call = call_driver
            .calls(|controls| controls.current().filter(|(_, _, phase)| phase.is_active()).map(|(token, _, _)| token.to_string()))
            .and_then(|token| list.get(&token).map(|conversation| conversation.display_name.clone()));
        let call_muted = call.is_some() && self.call.borrow().as_ref().is_some_and(|window| window.is_muted());
        let status = self.driver().own_status().and_then(vox_core::statuses::key).unwrap_or_default();
        let summary = self.app.summary(&accounts);
        vox_linux::tray::View {
            signed_in: self.session().map(|session| session.account.display_name),
            status: status.into(),
            unread_conversations: summary.unread_conversations,
            first_unread: summary.first_unread.map(|key| key.id()),
            ringing,
            call,
            call_muted,
            colour: settings.tray_colour,
            shown: settings.tray_show,
            icon_folder: crate::tray_icon_folder().unwrap_or_default(),
        }
    }

    /// Brings the top bar icon up to date; it says nothing on the bus while nothing changed.
    pub fn update_tray(&self) {
        crate::tray::show(self.tray_view());
        // The call window's Compact View badges its conversation's unread messages, from the same list.
        if let Some(window) = self.call.borrow().as_ref() {
            let unread = self.driver_for(window.token()).list().get(window.token()).map_or(0, |conversation| conversation.unread_messages);
            window.set_unread(unread);
        }
    }

    /// The window was closed while the app runs on: the open conversation's view closes until the window shows
    /// again, and the first time, a notification says the app is still running and how to quit it, as the window
    /// that would say it in a toast is gone.
    fn closed_into_background(self: &Rc<Self>) {
        let open = self.open_id();
        if let Some(token) = open {
            self.close_conversation();
            *self.suspended.borrow_mut() = Some(token);
        }
        if vox_linux::autostart::sandboxed() {
            // Translators: what GNOME's quick settings say under the app while it runs with no window (in a Flatpak).
            tasks::runtime().spawn(vox_linux::autostart::background_status(tr("Waiting for messages and calls")));
        }
        let mut settings = self.store.settings();
        if settings.told_running_in_background {
            return;
        }
        settings.told_running_in_background = true;
        let _ = self.store.save_settings(&settings);
        let Some(app) = self.window.application() else { return };
        // Translators: the notification the first time the window closes and the app goes on in the background. {app}
        // is Vox Nubis.
        let notification = gio::Notification::new(&fill(tr("{app} is still running"), &[("app", &product::NAME)]));
        let body = if crate::tray::is_shown() && util::on_plasma() {
            // Translators: the body of the notification after the window closed: where to quit (KDE Plasma's system
            // tray icon, GNOME's top bar icon, or the account menu at the foot of the conversation list).
            tr("Messages and calls still reach you. Quit from its system tray icon or with Ctrl+Q.")
        } else if crate::tray::is_shown() {
            tr("Messages and calls still reach you. Quit from its top bar icon or with Ctrl+Q.")
        } else {
            tr("Messages and calls still reach you. Quit from the account menu or with Ctrl+Q.")
        };
        notification.set_body(Some(body));
        notification.set_priority(gio::NotificationPriority::Low);
        notification.add_button(tr("Quit"), "app.quit");
        app.send_notification(Some("running-in-background"), &notification);
    }

    /// In a Flatpak, asks the Background portal for leave to run with the window closed, at the start and at each
    /// close (the portal answers at once what was answered before, and the person may have changed it in Settings,
    /// Apps since); `allowed` runs once it is given. Refused, closing the window quits, and a toast in the window,
    /// shown again if it was hidden, says so.
    fn ask_to_run_in_background(self: &Rc<Self>, allowed: impl FnOnce(&Rc<Self>) + 'static) {
        let start_at_login = self.store.settings().start_at_login;
        tasks::run(vox_linux::autostart::request_background(start_at_login), glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if result.is_ok() {
                    allowed(&this);
                }
                if let Err(error) = result {
                    let mut settings = this.store.settings();
                    settings.run_in_background = false;
                    settings.start_at_login = false;
                    let _ = this.store.save_settings(&settings);
                    this.set_background(false);
                    this.window.present();
                    log::warn!("running in the background was refused: {error}");
                    // Translators: a toast when the system did not let the app run with its window closed.
                    this.toast(tr("Closing the window quits Vox Nubis: the system does not let it run in the background."));
                }
            }
        ));
    }

    /// The account at the sidebar's foot, as Verso's: its picture, name and status, with an arrow that says it opens a
    /// menu, upward: who is signed in (their name alone: with one account, the server and the login say nothing more
    /// to the person), the status, Preferences, Keyboard Shortcuts, About, and Sign Out.
    fn account_foot(&self) -> gtk::Widget {
        let menu = gio::Menu::new();
        let who = gio::Menu::new();
        let card = gio::MenuItem::new(None, None);
        card.set_attribute_value("custom", Some(&"account".to_variant()));
        who.append_item(&card);
        menu.append_section(None, &who);
        let status = gio::Menu::new();
        for (_, value, label) in vox_core::statuses::SETTABLE {
            status.append(Some(tr(label)), Some(&format!("app.status::{value}")));
        }
        // Translators: the account menu at the foot of the conversation list.
        status.append(Some(tr("Set Status Message…")), Some("app.status-message"));
        menu.append_section(Some(tr("Status")), &status);
        // Translators: the account menu's section of accounts, with Add Account… (SPEC.md, "More than one account").
        menu.append_section(Some(tr("Accounts")), &self.accounts_section);
        let app_items = gio::Menu::new();
        app_items.append(Some(tr("Preferences")), Some("app.preferences"));
        app_items.append(Some(tr("Keyboard Shortcuts")), Some("app.shortcuts"));
        // Translators: {app} is Vox Nubis.
        app_items.append(Some(&fill(tr("About {app}"), &[("app", &product::NAME)])), Some("app.about"));
        menu.append_section(None, &app_items);
        menu.append_section(None, &self.leaving_section);
        self.show_accounts_menu();

        let labels = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
        labels.append(&self.account_name);
        labels.append(&self.account_status);
        let content = gtk::Box::builder().spacing(8).build();
        // One's status as a dot on the picture, as the rows show others'; its words beneath the name.
        let avatar = gtk::Overlay::builder().child(&self.account_avatar).valign(gtk::Align::Center).build();
        avatar.add_overlay(&self.account_dot);
        content.append(&avatar);
        content.append(&labels);
        content.append(&gtk::Image::builder().icon_name("pan-up-symbolic").css_classes(["dim-label"]).valign(gtk::Align::Center).build());
        let button = gtk::MenuButton::builder().child(&content).menu_model(&menu).direction(gtk::ArrowType::Up).hexpand(true).css_classes(["vox-account"]).tooltip_text(tr("Account")).build();
        if let Some(popover) = button.popover().and_downcast::<gtk::PopoverMenu>() {
            let details = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).margin_start(12).margin_end(12).margin_top(6).margin_bottom(6).build();
            details.append(&self.account_card_name);
            popover.add_child(&details, "account");
        }
        let foot = gtk::Box::builder().margin_top(6).margin_bottom(6).margin_start(6).margin_end(6).build();
        foot.append(&button);
        foot.upcast()
    }

    /// Shows the account's status at the sidebar's foot: a dot on the picture in the status's colour, and beneath the
    /// name its words and message, or that it is not known yet (`vox_core::statuses::Own`).
    fn show_own_status(&self, own: &vox_core::statuses::Own) {
        self.account_status.set_label(&own.line());
        util::show_dot(&self.account_dot, own.dot());
    }

    /// The foot's status with every account (SPEC.md, "More than one account"): the status for all, from the first
    /// account that takes part, as the dot and the menu's mark, and beneath the name the accounts whose status differs
    /// by their label ("Online · Work: Away"), set elsewhere or kept as their own.
    fn show_status_for_all(&self) {
        use vox_core::statuses::{self, Own, Part};
        let labels = self.labels();
        let settings = self.store.settings();
        let parts: Vec<Part> = {
            let told = self.statuses.borrow();
            let needs = self.needs_sign_in.borrow();
            self.entries()
                .iter()
                .filter_map(|entry| {
                    let key = entry.driver.account_key()?;
                    let (status, message, offered) = told.get(key.as_str()).cloned().unwrap_or((entry.driver.own_status(), None, entry.driver.statuses_offered()));
                    let session = entry.driver.session();
                    let label = labels.of(&key).text;
                    let label = if label.is_empty() { session.as_ref().map(|session| session.account.display_name.clone()).unwrap_or_default() } else { label };
                    // An account the server signed out is named as needing signing in again, and takes no part.
                    let own = if needs.contains(&key) { Own::SignInNeeded } else { Own::new(session.is_some(), offered, status, message.as_deref()) };
                    let takes_part = offered && settings.account(key.as_str()).status_override().is_none() && own != Own::SignInNeeded;
                    Some(Part { label, takes_part, own })
                })
                .collect()
        };
        let Some(shown) = parts.get(statuses::shown(&parts)) else { return };
        self.account_status.set_label(&statuses::line_for_all(&parts));
        util::show_dot(&self.account_dot, shown.own.dot());
        if let Some(action) = self.window.application().and_then(|app| app.lookup_action("status")) {
            action.change_state(&shown.own.key().unwrap_or_default().to_variant());
        }
    }

    /// Starts at login, or no longer (`vox_linux::autostart`): the entry outside a sandbox, the Background portal in
    /// a Flatpak. A refusal turns the setting back off and says so.
    pub fn apply_start_at_login(self: &Rc<Self>, enabled: bool) {
        if !vox_linux::autostart::sandboxed() {
            if let Err(error) = vox_linux::autostart::set(enabled) {
                self.start_at_login_failed(&error.to_string());
            }
            return;
        }
        tasks::run(vox_linux::autostart::set_sandboxed(enabled), glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if let Err(error) = result {
                    this.start_at_login_failed(&error);
                }
            }
        ));
    }

    fn start_at_login_failed(&self, error: &str) {
        let mut settings = self.store.settings();
        settings.start_at_login = false;
        let _ = self.store.save_settings(&settings);
        log::warn!("starting at login was refused: {error}");
        // Translators: a toast when the system did not let the app start at login.
        self.toast(tr("Cannot start at login: the system did not allow it."));
    }

    pub fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }

    /// A toast made by the caller (one with a button of its own).
    pub fn add_toast(&self, toast: adw::Toast) {
        self.toasts.add_toast(toast);
    }

    /// Vox Nubis's default for Unarchive on New Messages was just given on the account as it connected (SPEC.md,
    /// "Archived conversations"): said once, with Change… opening Preferences at the setting.
    fn unarchive_default_toast(self: &Rc<Self>) {
        // Translators: a toast once, after signing in, when Vox Nubis turned on the Talk setting that brings an
        // archived conversation back with each new message. "Unarchive on New Messages" and "All Messages" are the
        // setting's name and choice in Preferences.
        let toast = adw::Toast::builder().title(tr("Unarchive on New Messages is set to All Messages")).button_label(tr("Change…")).timeout(10).build();
        let weak = Rc::downgrade(self);
        toast.connect_button_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                crate::preferences::show_row(&this, vox_core::settings_rows::SettingId::UnarchiveOnNewMessages);
            }
        });
        self.toasts.add_toast(toast);
    }

    /// Vox Nubis's default for Unarchive on New Messages is due, but the account has archived conversations, so its
    /// Off is likely chosen (SPEC.md, "Archived conversations"): nothing was changed, and this asks once, All
    /// Messages or Off, either kept as a choice made in Preferences. Closed without an answer, it stays Off and is
    /// not asked again; Preferences has it.
    fn unarchive_default_ask(self: &Rc<Self>) {
        use vox_core::talk_api::settings::Unarchive;
        // Translators: a question once, after signing in, where the account has archived conversations and Talk's
        // Unarchive on New Messages is Off. "Unarchive on New Messages" and "All Messages" are the setting's name and
        // choice in Preferences.
        let dialog = adw::AlertDialog::builder()
            .heading(tr("Bring Back Archived Conversations on New Messages?"))
            .body(tr("Unarchive on New Messages is Off for this account. All Messages brings an archived conversation back to the list when someone writes in it. You can change it later in Preferences."))
            .close_response("off")
            .default_response("all")
            .build();
        // Translators: the answers to the question about Unarchive on New Messages: keep the setting at Off, or set
        // it to All Messages.
        dialog.add_responses(&[("off", tr("Keep Off")), ("all", tr("All Messages"))]);
        dialog.set_response_appearance("all", adw::ResponseAppearance::Suggested);
        dialog.connect_response(None, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, response| this.choose_unarchive(if response == "all" { Unarchive::Always } else { Unarchive::Never })
        ));
        dialog.present(Some(&self.window));
    }

    /// Talk's Unarchive on New Messages chosen (the question above): kept as the person's choice, so the default
    /// leaves it be, and set on the server, which says so where it refuses.
    fn choose_unarchive(self: &Rc<Self>, choice: vox_core::talk_api::settings::Unarchive) {
        let Some(session) = self.session() else { return };
        let mut settings = self.store.settings();
        let account = session.account.key();
        if !settings.unarchive_chosen.contains(&account) {
            settings.unarchive_chosen.push(account);
            let _ = self.store.save_settings(&settings);
        }
        // Asked as this account archived: its own setting, not every account's.
        let (app, key) = (self.driver().app(), vox_core::store::AccountKey::of(&session.account));
        let setting = vox_core::talk_api::settings::TalkSetting::Unarchive(choice);
        tasks::run(async move { app.set_talk_setting(Origin::Person(Gesture::Menu), setting, Some(&key)).await.result() }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                this.refresh_capabilities();
                if let Err(error) = result {
                    this.toast(&failure::say(Action::ChangePreference, &error));
                }
            }
        ));
    }

    /// A toast with Undo, for an action the person may take back at once.
    pub fn toast_with_undo(self: &Rc<Self>, text: &str, undo: impl Fn(&Rc<Self>) + 'static) {
        let toast = adw::Toast::builder().title(text).button_label(tr("Undo")).build();
        let weak = Rc::downgrade(self);
        toast.connect_button_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                undo(&this);
            }
        });
        self.toasts.add_toast(toast);
    }

    /// An action on a conversation as an intent (`AccountDriver::act_and_wait`): the row shows it at once (the driver
    /// tells the list changed), the server's answer ends it, and a refusal puts the row back, fetches the conversation
    /// alone and is said with `words`. `then` hears the answer.
    pub fn act(self: &Rc<Self>, token: &str, gesture: Gesture, make: impl FnOnce(ConversationKey) -> StoreAction, words: Action, then: impl FnOnce(&Rc<Self>, Acted) + 'static) {
        let Some(conversation) = self.key_of(token) else { return };
        let (driver, action) = (self.driver_for(token), make(conversation));
        tasks::run(async move { driver.act_and_wait(Origin::Person(gesture), action).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| match result {
                Ok(acted) => then(&this, acted),
                Err(error) => this.toast(&failure::say(words, &error)),
            }
        ));
    }

    /// An action on a conversation as an intent no one waits for (`AccountDriver::act`): the row shows it at once, the
    /// server's answer ends it, and a refusal puts the row back and is said once from the store's feed
    /// (`Window::intents_ended`).
    pub fn intend(&self, token: &str, gesture: Gesture, make: impl FnOnce(ConversationKey) -> StoreAction) {
        let Some(conversation) = self.key_of(token) else { return };
        self.driver_for(token).act(Origin::Person(gesture), make(conversation));
    }

    /// The conversation may have changed on the server: the store fetches it alone, and the list follows.
    pub fn stale(&self, token: &str) {
        self.driver_for(token).stale(ConversationKey::token_of(token));
    }

    /// Mark as Read from a row's menu: the row shows it read at once, and the conversation's notifications go; the
    /// server's answer then has the last word.
    pub fn mark_read_here(self: &Rc<Self>, token: &str) {
        // Up to the last message, or to the newest on a proxy's copy, which names no id for it.
        let (Some(listed), Some(key)) = (self.driver_for(token).conversation(ConversationKey::token_of(token)), self.key_of(token)) else { return };
        let Some(action) = StoreAction::mark_read_from_list(key, &listed) else { return };
        // Its notifications: the store takes them off the desktop itself (`AccountEvent::Withdraw`).
        self.driver_for(token).act(Origin::Person(Gesture::Menu), action);
    }

    /// Mark as Unread, from a row's menu or the header's: the count is the server's answer.
    pub fn mark_unread_here(self: &Rc<Self>, token: &str) {
        self.intend(token, Gesture::Menu, |conversation| StoreAction::MarkUnread { conversation });
    }

    /// Favourite or not, from a row's menu or the header's: the row moves at once, and back with a toast if the
    /// server refuses.
    pub fn set_favorite(self: &Rc<Self>, token: &str, favorite: bool) {
        self.intend(token, Gesture::Menu, |conversation| StoreAction::SetFavorite { conversation, favorite });
    }

    /// The conversation's notifications, from a row's menu: shown at once, back with a toast if refused.
    pub fn set_notification_level(self: &Rc<Self>, token: &str, level: vox_core::talk_api::conversations::NotificationLevel) {
        self.intend(token, Gesture::Menu, |conversation| StoreAction::SetNotificationLevel { conversation, level });
    }

    /// Archives a conversation, or brings it back, wherever it is asked (a row's menu, the header's, the details,
    /// the Leave dialog): the row moves at once. Archiving only tidies the list: the notifications stay as set. Every
    /// archive says "Archived", with Undo; bringing one back says where it went. `quiet` (an Undo) shows nothing.
    pub fn set_archived(self: &Rc<Self>, token: &str, archived: bool, quiet: bool) {
        let gesture = if quiet { Gesture::Undo } else { Gesture::Click };
        let words = if archived { Action::Archive } else { Action::Unarchive };
        let undo_token = token.to_string();
        self.act(token, gesture, |conversation| StoreAction::SetArchived { conversation, archived }, words, move |this, _| {
            if quiet {
                return;
            }
            if !archived {
                // Translators: a toast after a conversation was unarchived: it is back in the list.
                this.toast(tr("Moved to Conversations"));
                return;
            }
            // Translators: a toast after a conversation was archived.
            this.toast_with_undo(tr("Archived"), move |this: &Rc<Self>| this.set_archived(&undo_token, false, true));
        });
    }

    /// Asks before leaving a conversation, offering to archive it instead, which keeps it and its history.
    pub fn ask_to_leave(self: &Rc<Self>, token: &str) {
        let driver = self.driver_for(token);
        let Some(conversation) = driver.conversation(ConversationKey::token_of(token)) else { return };
        let can_archive = !conversation.is_archived && driver.session().is_some_and(|session| session.talk().has("archived-conversations-v2"));
        let body = if can_archive {
            // Translators: the dialog before leaving a conversation.
            tr("You can only come back if someone adds you, or it is open to join. Archived instead, it stays yours, out of the list.")
        } else {
            tr("You can only come back if someone adds you, or it is open to join.")
        };
        // Translators: the dialog before leaving a conversation, which may be asked far from it (Go To). {name} is the
        // conversation's.
        let heading = fill(tr("Leave “{name}”?"), &[("name", &conversation.display_name)]);
        let dialog = adw::AlertDialog::new(Some(&heading), Some(body));
        dialog.add_response("cancel", tr("Cancel"));
        if can_archive {
            dialog.add_response("archive", tr("Archive Instead"));
        }
        dialog.add_response("leave", tr("Leave"));
        dialog.set_response_appearance("leave", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let token = token.to_string();
        dialog.connect_response(None, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, response| match response {
                "archive" => this.set_archived(&token, true, false),
                // Out of the list, and closed if open, once the server says so.
                "leave" => {
                    let gone = token.clone();
                    this.act(&token, Gesture::Confirm, |conversation| StoreAction::Leave { conversation }, Action::Leave, move |this, _| this.conversation_gone(&gone));
                }
                _ => {}
            }
        ));
        dialog.present(Some(&self.window));
    }

    /// A conversation the account is no longer in (left or deleted here; the store has it out of the list, and lists
    /// asked for before it went leave it out too, `vox_core::store::account_list`): closed if open, and where it was
    /// left forgotten.
    pub fn conversation_gone(self: &Rc<Self>, token: &str) {
        let gone = self.key_of(token);
        let open = self.state.borrow().open.as_ref().is_some_and(|(open, _)| Some(open) == gone.as_ref());
        if open {
            self.close_conversation();
            self.keep_open_conversation(None);
        }
        self.reading_places.borrow_mut().forget(ConversationKey::token_of(token));
        self.render_list();
    }

    /// The filter's menu (DESIGN.md, "The main window"): Show, one at a time (Archived where the server archives,
    /// `offers_archived`), and Sort By, each a section of radio items on a stateful action. A section of accounts
    /// would come between them, with more than one account.
    fn filter_menu(&self, offers_archived: bool, accounts: &[(String, String)]) -> gio::Menu {
        let show = gio::Menu::new();
        for choice in Show::ALL.into_iter().filter(|choice| *choice != Show::Archived || offers_archived) {
            show.append(Some(choice.title()), Some(&format!("app.list-filter::{}", choice.key())));
        }
        let sort = gio::Menu::new();
        // Translators: the orders of the conversation list: by the latest message, the oldest, the name, unread
        // first, or as one drags them.
        for (label, order) in [(tr("Latest Activity"), SortOrder::LatestActivity), (tr("Oldest Activity"), SortOrder::OldestActivity), (tr("Name"), SortOrder::Name), (tr("Unread First"), SortOrder::UnreadFirst), (tr("Manual (Drag to Order)"), SortOrder::Manual)] {
            sort.append(Some(label), Some(&format!("app.sort-order::{}", order.key())));
        }
        let menu = gio::Menu::new();
        // Translators: the headings of the conversation list's filter menu: what the list shows, and its order.
        menu.append_section(Some(tr("Show")), &show);
        // With more than one account, whose conversations: all, or one account's (SPEC.md, "More than one account").
        if accounts.len() > 1 {
            let section = gio::Menu::new();
            // Translators: the filter menu's choice of every account's conversations.
            section.append_item(&crate::menus::item(tr("All Accounts"), "app.list-accounts", Some(&"".to_variant())));
            for (key, name) in accounts {
                section.append_item(&crate::menus::item(name, "app.list-accounts", Some(&key.to_variant())));
            }
            // Translators: the heading of the filter menu's section of accounts.
            menu.append_section(Some(tr("Accounts")), &section);
        }
        menu.append_section(Some(tr("Sort By")), &sort);
        menu
    }

    /// The filter's Accounts section: one account's conversations, or every account's (`None`). Kept for the next
    /// launch; the list, the top bar icon's count and the launcher's follow.
    pub fn set_accounts_shown(self: &Rc<Self>, key: Option<vox_core::store::AccountKey>) {
        let mut settings = self.store.settings();
        let kept = key.map(|key| key.to_string()).unwrap_or_default();
        if settings.account_filter == kept {
            return;
        }
        settings.account_filter = kept.clone();
        let _ = self.store.save_settings(&settings);
        self.state.borrow_mut().filter_shown.clear();
        if let Some(action) = self.window.application().and_then(|app| app.lookup_action("list-accounts")) {
            action.change_state(&kept.to_variant());
        }
        self.render_list();
        self.list_scroller.vadjustment().set_value(0.0);
    }

    /// The filter's face, as the list is drawn (DESIGN.md, "The main window"): while it narrows the list the button is
    /// filled, as a toggle that is on, its icon in the accent colour, the list titled with the filter's name and Show
    /// All, and the filter's empty state where it keeps nothing (`empty`); the Archived badge on the button's corner
    /// (none while Archived shows, the core's rule), counting what there needs the person (a mention, a one-to-one's
    /// message, a call), in the accent, or every unread one, grey, where Preferences say so (`count_all`); Archived in
    /// the menu where the server archives.
    fn show_filter(&self, show: Show, empty: bool, archived_badge: usize, attention: bool, count_all: bool) {
        let can_archive = self.session().is_some_and(|session| session.talk().has("archived-conversations-v2"));
        let offers_archived = Show::Archived.offered(can_archive, show);
        let accounts: Vec<(String, String)> = if self.accounts.borrow().len() > 1 { self.app.accounts().iter().map(|key| (key.to_string(), self.account_name(key))).collect() } else { Vec::new() };
        let menu_key = format!("{offers_archived}{accounts:?}");
        if self.filter_menu_key.replace(menu_key.clone()) != menu_key {
            self.filter_button.set_menu_model(Some(&self.filter_menu(offers_archived, &accounts)));
        }
        let shown_accounts = self.accounts_shown();
        let filter = ListFilter { show, accounts: shown_accounts.clone() };
        let narrows = filter.narrows();
        if narrows {
            self.filter_button.add_css_class("filter-on");
        } else {
            self.filter_button.remove_css_class("filter-on");
        }
        // Translators: the tooltip of the conversation list's filter button, and its name for a screen reader.
        let name = tr("Filter");
        // Translators: the tooltip of the conversation list's filter button while it narrows the list. {filter} is
        // what shows (Unread, Mentions, Favorites, Archived).
        // One account's conversations: its name with what shows ("Work · Unread"), or its name alone.
        let title = match &shown_accounts {
            vox_core::list_filter::Accounts::One(key) if show == Show::All => self.account_name(key),
            vox_core::list_filter::Accounts::One(key) => vox_core::accounts::label_and_time(&self.account_name(key), show.title()),
            // A Focus filter's several accounts are the Mac's: Linux has no Focus.
            vox_core::list_filter::Accounts::All | vox_core::list_filter::Accounts::Several(_) => show.title().to_string(),
        };
        let tooltip = if narrows { fill(tr("Filter: {filter}"), &[("filter", &title)]) } else { name.to_string() };
        self.filter_button.set_tooltip_text(Some(&tooltip));
        let badge = archived_badge > 0;
        self.filter_badge.set_visible(badge);
        self.filter_badge.set_label(&vox_core::sidebar::capsule_text(u32::try_from(archived_badge).unwrap_or(u32::MAX), false));
        if attention {
            self.filter_badge.add_css_class("alerting");
        } else {
            self.filter_badge.remove_css_class("alerting");
        }
        let label = match archived_badge {
            _ if !badge => tooltip,
            // Translators: what a screen reader says for the conversation list's filter button with the Archived
            // badge on it: how many archived conversations have unread messages, or need one (a mention, a direct
            // message, a call).
            count if count_all => fill(tr_n("Filter, Archived: {count} unread", "Filter, Archived: {count} unread", count as u64), &[("count", &count)]),
            count => fill(tr_n("Filter, Archived: {count} needs attention", "Filter, Archived: {count} need attention", count as u64), &[("count", &count)]),
        };
        self.filter_button.update_property(&[gtk::accessible::Property::Label(&label)]);
        self.filter_bar.set_visible(narrows);
        self.filter_title.set_label(&title);
        if let Some((title, line)) = show.empty() {
            self.filter_empty.set_title(title);
            self.filter_empty.set_description(Some(line));
            self.filter_empty.set_icon_name(Some(match show {
                Show::Unread => "mail-unread-symbolic",
                Show::Mentions => "chat-message-new-symbolic",
                Show::Favorites => "starred-symbolic",
                _ => "folder-symbolic",
            }));
        }
        self.list_stack.set_visible_child_name(if narrows && empty { "empty" } else { "list" });
    }

    /// What the list's filter shows. Remembered for the next launch, except Archived (`Show::remembered`).
    pub fn set_show(self: &Rc<Self>, show: Show) {
        {
            let mut state = self.state.borrow_mut();
            if state.show == show {
                return;
            }
            state.show = show;
            state.filter_shown.clear();
        }
        if show.remembered() {
            let mut settings = self.store.settings();
            settings.conversation_filter = show.key().to_string();
            let _ = self.store.save_settings(&settings);
        }
        if let Some(action) = self.window.application().and_then(|app| app.lookup_action("list-filter")) {
            action.change_state(&show.key().to_variant());
        }
        self.render_list();
        self.list_scroller.vadjustment().set_value(0.0);
    }

    /// The first account's session: the account at the sidebar's foot, which the status, the sign-in page and what
    /// is not about one conversation go through.
    pub fn session(&self) -> Option<Session> {
        self.driver().session()
    }

    // The accounts (SPEC.md, "More than one account").

    /// The first account's driver: the one the sign-in page signs in, and what is not about one conversation.
    pub fn driver(&self) -> AccountDriver {
        self.accounts.borrow()[0].driver.clone()
    }

    /// Every account's driver, in the order they were added.
    pub fn drivers(&self) -> Vec<AccountDriver> {
        self.accounts.borrow().iter().map(|entry| entry.driver.clone()).collect()
    }

    /// Every account in the window, in the order they were added.
    pub fn entries(&self) -> Vec<AccountEntry> {
        self.accounts.borrow().clone()
    }

    /// Account `key`, while it is in the window.
    pub fn entry(&self, key: &vox_core::store::AccountKey) -> Option<AccountEntry> {
        self.accounts.borrow().iter().find(|entry| entry.driver.account_key().as_ref() == Some(key)).cloned()
    }

    /// The account of `session`, or the first.
    pub fn entry_of(&self, session: &Session) -> AccountEntry {
        self.entry(&vox_core::store::AccountKey::of(&session.account)).unwrap_or_else(|| self.accounts.borrow()[0].clone())
    }

    /// A conversation named by its id (`ConversationKey::id`), as the rows, actions and notifications name it, or by
    /// its token alone, as an open view names its own: the open conversation's account where its token is that, else
    /// the first account whose list has it.
    pub fn key_of(&self, named: &str) -> Option<ConversationKey> {
        if let Some(key) = ConversationKey::from_id(named) {
            return Some(key);
        }
        if let Some((open, _)) = self.state.borrow().open.as_ref().filter(|(open, _)| open.token == named) {
            return Some(open.clone());
        }
        let drivers = self.drivers();
        drivers.iter().find(|driver| driver.conversation(named).is_some()).or(drivers.first()).and_then(|driver| driver.key(named))
    }

    /// The driver of the conversation `named` ([`Window::key_of`]); the first account's where none has it.
    pub fn driver_for(&self, named: &str) -> AccountDriver {
        self.key_of(named).and_then(|key| self.entry(&key.account)).map_or_else(|| self.driver(), |entry| entry.driver)
    }

    /// The driver of the account this client's call is on, or the first's.
    pub fn call_driver(&self) -> AccountDriver {
        let current = self.app.calls().current_call().map(|key| key.account.clone());
        current.and_then(|account| self.entry(&account)).map_or_else(|| self.driver(), |entry| entry.driver)
    }

    /// Whether the server signed account `key` out, so it needs signing in again.
    pub fn needs_sign_in(&self, key: &vox_core::store::AccountKey) -> bool {
        self.needs_sign_in.borrow().contains(key)
    }

    /// Every account's label (`vox_core::accounts::labels`): none with one account.
    pub fn labels(&self) -> vox_core::accounts::Labels {
        self.labels.borrow().clone()
    }

    /// Account `key`'s label, empty with one account.
    pub fn label_of(&self, key: &vox_core::store::AccountKey) -> vox_core::accounts::AccountLabel {
        self.labels.borrow().of(key)
    }

    /// Works the labels out again: an account added, removed or connected, or its settings changed. The rows, the
    /// open conversation and the accounts' menu follow.
    pub fn relabel(self: &Rc<Self>) {
        let signed_in: Vec<String> = self.drivers().iter().filter_map(AccountDriver::account_key).map(|key| key.to_string()).collect();
        let accounts: Vec<Account> = self.store.files().accounts().into_iter().filter(|account| signed_in.contains(&account.key())).collect();
        let labels = vox_core::accounts::labels(&accounts, &self.store.settings().accounts);
        let same = *self.labels.borrow() == labels;
        *self.labels.borrow_mut() = labels;
        // An account's own lasting status, or one added or removed: the foot's line follows.
        self.show_status_for_all();
        if same {
            return;
        }
        self.render_list();
        if let Some(view) = self.open_view() {
            view.follow_store();
            view.relabel();
        }
        if let Some(chat) = self.call_chat() {
            chat.relabel();
        }
        self.show_accounts_menu();
    }

    /// Takes `driver`'s events on the main loop, while the window lives.
    fn follow_events(self: &Rc<Self>, driver: &AccountDriver, events: async_channel::Receiver<AccountEvent>) {
        let weak = Rc::downgrade(self);
        let driver = driver.clone();
        glib::spawn_future_local(async move {
            while let Ok(event) = events.recv().await {
                let Some(this) = weak.upgrade() else { break };
                this.account_event(&driver, event);
            }
        });
    }

    /// Whether `driver` is the first account's.
    fn is_first(&self, driver: &AccountDriver) -> bool {
        self.accounts.borrow().first().is_some_and(|entry| entry.driver.same(driver))
    }

    /// Does `then` once the account is connected with its list: at once when it is, else when the connecting under
    /// way comes to an outcome (`AccountDriver::ready_session`), so what launched the app (a notification, a search
    /// result) is not lost to the moment before. Not at all when it ends without a session (signed out, or the server
    /// not reached, which the banner says).
    pub fn when_ready(self: &Rc<Self>, then: impl FnOnce(&Rc<Self>) + 'static) {
        if self.driver().is_ready() {
            then(self);
            return;
        }
        let driver = self.driver().clone();
        tasks::run(async move { driver.ready_session().await.is_some() }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |ready| {
                if ready {
                    then(&this);
                }
            }
        ));
    }

    /// The draft a conversation's row shows: none for the open conversation, whose composer shows it.
    fn row_draft(&self, key: &ConversationKey) -> Option<vox_core::drafts::Draft> {
        if self.state.borrow().open.as_ref().is_some_and(|(open, _)| open == key) {
            return None;
        }
        // The kept account's too, so the cached list a start without the server shows has its drafts.
        self.store.draft(key.account.as_str(), &key.token)
    }

    /// The open conversation, by its id (`ConversationKey::id`).
    pub fn open_id(&self) -> Option<String> {
        self.state.borrow().open.as_ref().map(|(key, _)| key.id())
    }

    /// The open conversation's key.
    pub fn open_key(&self) -> Option<ConversationKey> {
        self.state.borrow().open.as_ref().map(|(key, _)| key.clone())
    }

    /// A conversation's row (and its tile, where it has one) shows it again: its draft changed, it was opened or
    /// closed, or its call went on hold or came back.
    pub fn refresh_row(self: &Rc<Self>, named: &str) {
        let Some(key) = self.key_of(named) else { return };
        let Some(driver) = self.entry(&key.account).map(|entry| entry.driver) else { return };
        let Some(conversation) = driver.conversation(&key.token) else { return };
        let own = self.own_of(&driver);
        let waiting = driver.waiting_for_server().contains(&key.token);
        let tile = self.tiles.borrow().get(&key.id()).cloned();
        if let Some(tile) = tile {
            tile.show(self, &key, &driver.list(), &conversation, &own, waiting);
        }
        let Some(row) = self.rows.borrow().get(&key.id()).cloned() else { return };
        let archived_shown = self.state.borrow().show == Show::Archived;
        row.show(self, &key, &driver.list(), &conversation, &own, Marks { archived: conversation.is_archived && !archived_shown, waiting });
    }

    /// Signs in with what is kept, or from the environment (a lab session), or shows the sign-in page.
    fn start(self: &Rc<Self>) {
        if let (Ok(server), Ok(login), Ok(password)) = (std::env::var("VOX_NUBIS_SERVER"), std::env::var("VOX_NUBIS_LOGIN"), std::env::var("VOX_NUBIS_APP_PASSWORD")) {
            self.stack.set_visible_child_name("loading");
            let credentials = Credentials { login_name: login, app_password: password };
            let work = async move {
                let client = Client::new(&server, &user_agent()).map_err(|error| failure::say(Action::SignIn, &error))?.signed_in(credentials.clone());
                account::sign_in_with(&client, credentials).await.map_err(|error| error.words())
            };
            tasks::run(work, glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |result| this.signed_in(result)
            ));
            return;
        }
        let Some(account) = self.store.account() else {
            self.stack.set_visible_child_name("sign-in");
            return;
        };
        self.stack.set_visible_child_name("loading");
        self.show_account(&account);
        self.driver().start(account);
        self.start_others();
    }

    fn signed_in(self: &Rc<Self>, result: Result<(Account, Credentials), String>) {
        match result {
            Ok((account, credentials)) if self.adding.get() && self.kept_account().is_some() => self.add_signed_in(account, credentials),
            Ok((account, credentials)) => {
                self.stop_adding();
                let _ = self.store.save_account(&account);
                self.driver().signed_in(account, credentials);
            }
            Err(error) => {
                self.stack.set_visible_child_name("sign-in");
                self.toast(&error);
            }
        }
    }

    /// What the driver says, on the main loop.
    fn account_event(self: &Rc<Self>, driver: &AccountDriver, event: AccountEvent) {
        // An account added beside the first says what is its own, and leaves the window's sign-in to the first.
        let first = self.is_first(driver);
        match &event {
            AccountEvent::SignInNeeded | AccountEvent::SignedOutByServer => {
                if let Some(key) = driver.account_key().filter(|key| !self.needs_sign_in.borrow().contains(key)) {
                    self.needs_sign_in.borrow_mut().push(key);
                    // The account menu and the foot's line name it until it is signed in again.
                    self.show_accounts_menu();
                    self.show_status_for_all();
                }
            }
            AccountEvent::Connected => {
                if let Some(key) = driver.account_key().filter(|key| self.needs_sign_in.borrow().contains(key)) {
                    self.needs_sign_in.borrow_mut().retain(|kept| *kept != key);
                    self.show_accounts_menu();
                    self.show_status_for_all();
                }
            }
            _ => {}
        }
        // The first account signed out while another is in the window: it gives way, and says so as any other does.
        let first = first && !(matches!(event, AccountEvent::SignInNeeded | AccountEvent::SignedOutByServer) && self.first_signed_out(driver));
        match event {
            AccountEvent::Connected => {
                self.keep_server_name(driver);
                if first {
                    self.connected();
                } else {
                    self.relabel();
                    self.render_list();
                    if let Some(key) = driver.account_key().filter(|key| self.just_added.borrow().contains(key)) {
                        self.just_added.borrow_mut().retain(|added| *added != key);
                        self.give_app_values(key);
                    }
                }
            }
            AccountEvent::SignInNeeded if !first => self.account_signed_out(driver),
            AccountEvent::SignInNeeded => {
                self.stack.set_visible_child_name("sign-in");
                crate::search_provider::signed_out();
            }
            AccountEvent::CredentialNotKept { reason } => {
                log::warn!("the credential could not be kept: {reason}");
                // Translators: a toast when the sign-in could not be stored in the keyring.
                self.toast(tr("The sign-in could not be kept in the keyring. You are asked again at the next start."));
            }
            // Said by the banner until it connects, not by a toast at each try; the driver tries again.
            AccountEvent::ConnectFailed => {
                if first {
                    self.stack.set_visible_child_name("main");
                }
            }
            AccountEvent::UntrustedCertificate(certificate) => {
                // The server's certificate changed since it was trusted, or the system no longer trusts it: asked,
                // never accepted silently, and not tried again until the person answers.
                if first {
                    self.stack.set_visible_child_name("main");
                }
                let (host, trusted, asked) = (certificate.host.clone(), certificate.to_trusted(), driver.clone());
                crate::certificates::ask(self, &certificate, move |this| {
                    if let Some(account) = asked.trust_certificate(trusted) {
                        let _ = this.store.save_account(&account);
                        if this.is_first(&asked) {
                            this.stack.set_visible_child_name("loading");
                        }
                    }
                }, move |this| this.toast(&fill(tr("Not connected: the certificate of {host} is not trusted"), &[("host", &host)])));
            }
            AccountEvent::ListCertificateUntrusted(certificate) => crate::certificates::refused_while_signed_in(self, driver, &certificate),
            // A push server on another host whose certificate the system does not trust: asked about as the server's
            // is, and connected at once once trusted (ARCHITECTURE.md, "Certificates").
            AccountEvent::PushCertificateUntrusted(certificate) => {
                let asked = driver.clone();
                if let Some(session) = driver.session() {
                    // Translators: what a server is used for, in the dialog about its untrusted certificate:
                    // Nextcloud's Client Push, by its name.
                    crate::certificates::refused_elsewhere(self, session, &certificate, tr("Client Push (updates as they happen)"), None, move |_| asked.connect_push_again());
                }
            }
            AccountEvent::Banner(_) => self.show_connection(),
            AccountEvent::ListUpdated { removed, call_over } => self.list_updated(driver, &removed, call_over),
            AccountEvent::SignedOutByServer if !first => self.account_signed_out(driver),
            AccountEvent::SignedOutByServer => self.show_signed_out_by_server(),
            AccountEvent::Post(posting) => self.post_notifications(driver, posting),
            AccountEvent::Withdraw(ids) => self.withdraw_notifications(driver, &ids),
            AccountEvent::Calls => self.draw_calls(driver),
            AccountEvent::OwnStatus { status, message, offered, .. } => {
                if let Some(key) = driver.account_key() {
                    self.statuses.borrow_mut().insert(key.to_string(), (status, message.clone(), offered));
                }
                if first {
                    self.own_status_changed(status, message.as_deref(), offered);
                } else {
                    self.show_status_for_all();
                }
            }
            AccountEvent::LeaveAnswered { notice, .. } => self.leave_told(notice),
            AccountEvent::UnarchiveDefaultGiven => self.unarchive_default_toast(),
            AccountEvent::UnarchiveDefaultAsk => {
                if first {
                    self.unarchive_default_ask();
                }
            }
            AccountEvent::Intents => self.intents_ended(driver),
        }
    }

    /// The server's own name, as `driver` connected and read it, kept with its account's settings for the label
    /// before the next connection.
    fn keep_server_name(self: &Rc<Self>, driver: &AccountDriver) {
        let (Some(key), Some(name)) = (driver.account_key(), driver.server_name()) else { return };
        let mut settings = self.store.settings();
        if settings.account(key.as_str()).server_name.as_deref() == Some(name.as_str()) {
            return;
        }
        settings.change_account(key.as_str(), |own| own.server_name = Some(name));
        let _ = self.store.save_settings(&settings);
        self.relabel();
    }

    /// The first account needs signing in again (its server signed it out, or no credential is kept) while another
    /// in the window does not (SPEC.md, "More than one account"): it goes after the others, so the next is the first
    /// (the account at the sidebar's foot, its status, what is not about one conversation), and the window, the
    /// other accounts' conversations and the desktop's search stay. Its own conversation open closes. The order in
    /// the accounts' file stays as it was: at the next start it is first again. True where it gave way.
    fn first_signed_out(self: &Rc<Self>, driver: &AccountDriver) -> bool {
        let Some(key) = driver.account_key() else { return false };
        {
            let needs = self.needs_sign_in.borrow();
            let mut accounts = self.accounts.borrow_mut();
            let others = accounts.iter().skip(1).any(|entry| entry.driver.account_key().is_some_and(|other| !needs.contains(&other)));
            if !others || !accounts.first().is_some_and(|entry| entry.driver.same(driver)) {
                return false;
            }
            let entry = accounts.remove(0);
            accounts.push(entry);
        }
        if self.open_key().is_some_and(|open| open.account == key) {
            self.close_conversation();
            self.forget_kept_conversation();
        }
        if let Some(account) = self.kept_account() {
            self.show_account(&account);
        }
        if let Some(session) = self.session() {
            self.load_account_avatar(&session);
            self.stack.set_visible_child_name("main");
        }
        self.refresh_own_status();
        self.relabel();
        self.show_accounts_menu();
        self.update_tray();
        true
    }

    /// An account added beside the first needs signing in again (the server no longer takes its app password, or its
    /// credential is gone): said once, with the way to sign in to it again, and its conversations leave the list
    /// until then.
    fn account_signed_out(self: &Rc<Self>, driver: &AccountDriver) {
        let label = driver.account_key().map(|key| self.label_of(&key).text).unwrap_or_default();
        let server = self.store.files().accounts().into_iter().find(|account| driver.account_key().is_some_and(|key| key.as_str() == account.key())).map(|account| account.server);
        // Translators: a toast when an account added beside the first needs signing in again. {label} is the
        // account's label ("Work").
        let toast = adw::Toast::builder().title(fill(tr("Sign in to {label} again"), &[("label", &label)])).timeout(0).build();
        if let Some(server) = server {
            toast.set_button_label(Some(tr("Sign In")));
            let weak = Rc::downgrade(self);
            toast.connect_button_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.add_account(Some(&server));
                }
            });
        }
        self.add_toast(toast);
        self.render_list();
    }

    /// Intents sent without waiting ended (the store's feed, docs/store.md 7.1): a failure is said once, in a toast;
    /// what went shows already.
    fn intents_ended(self: &Rc<Self>, driver: &AccountDriver) {
        for outcome in driver.take_outcomes() {
            if let Some(failed) = outcome.failed {
                self.toast(&failed);
            }
        }
    }

    /// Connected: the account at the sidebar's foot, and the conversations.
    fn connected(self: &Rc<Self>) {
        let Some(session) = self.session() else { return };
        // Places conversations were left at outlive the app, kept with the account's cache (`vox_core::reading_place`).
        self.reading_places.borrow_mut().keep_in(self.store.files().clone(), &session.account.key());
        self.show_account(&session.account);
        // Connected: the status is told once the server answers, never assumed before.
        if self.driver().own_status().is_none() {
            self.show_own_status(&vox_core::statuses::Own::NotKnown);
        }
        self.load_account_avatar(&session);
        self.stack.set_visible_child_name("main");
        // The rows a start without the server drew from the cache fetch their pictures now.
        self.render_list();
    }

    /// The account at the sidebar's foot: its name, and its picture as last fetched (`AccountFiles::own_picture`), so a
    /// start shows them before it connects, and one without the server too.
    fn show_account(&self, account: &Account) {
        self.account_avatar.set_text(Some(&account.display_name));
        self.account_name.set_label(&account.display_name);
        self.account_card_name.set_label(&account.display_name);
        if let Some(texture) = self.store.files().own_picture(&account.key()).and_then(|bytes| util::texture(&bytes)) {
            self.account_avatar.set_custom_image(Some(&texture));
        }
    }

    /// The account's picture from the server, kept for the next start.
    fn load_account_avatar(self: &Rc<Self>, session: &Session) {
        let client = session.client.clone();
        let user = session.account.user_id.clone();
        let key = session.account.key();
        let dark = adw::StyleManager::default().is_dark();
        tasks::run(async move { client.user_avatar(&user, 64, dark).await.ok() }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |bytes: Option<Vec<u8>>| {
                let Some(bytes) = bytes else { return };
                if let Some(texture) = util::texture(&bytes) {
                    this.account_avatar.set_custom_image(Some(&texture));
                    if let Err(error) = this.store.files().keep_own_picture(&key, &bytes) {
                        log::warn!("the account's picture was not kept: {error}");
                    }
                }
            }
        ));
    }

    /// Fetches the whole conversation list, so a conversation left or deleted goes from it.
    pub fn refresh_fully(self: &Rc<Self>) {
        self.driver().refresh_fully();
    }

    /// Fetches the conversation list (incrementally, with a full list now and then); it is redrawn once in.
    pub fn refresh(self: &Rc<Self>) {
        self.driver().refresh();
    }

    /// The driver has a new list: the open conversation closes if it is gone (deleted, left, or the account
    /// removed), this client's call ends if the list says it is over, and the list, the top bar icon, breakout rooms
    /// and the open view follow.
    fn list_updated(self: &Rc<Self>, driver: &AccountDriver, removed: &[String], call_over: Option<Generation>) {
        let open = self.open_key();
        if open.is_some_and(|key| driver.account_key().as_ref() == Some(&key.account) && removed.contains(&key.token)) {
            self.close_conversation();
            self.keep_open_conversation(None);
        }
        if let Some(generation) = call_over {
            self.call_over(generation);
        }
        self.render_list();
        self.update_tray();
        crate::breakout_rooms::follow(self);
        self.reopen_kept();
        crate::search_provider::listed();
        // The open views draw the store again: what follows the window's own state with each list (the call
        // buttons, the participants' count), beside what the store tells them changed (`ConversationEvent::Changed`).
        let open = self.state.borrow().open.clone();
        if let Some((_, view)) = open {
            view.follow_store();
        }
        if let Some(chat) = self.call_chat() {
            chat.follow_store();
        }
    }

    /// The call window's chat panel's view, while it is made.
    pub fn call_chat(&self) -> Option<Rc<ConversationView>> {
        self.call.borrow().as_ref().and_then(|window| window.chat())
    }

    /// Retry on the banner: the list and the notifications fetched at once, or connecting again.
    fn retry_connection(self: &Rc<Self>) {
        self.driver().retry();
    }

    /// An open conversation heard from the server again: the connection's banner does not wait for the list's next
    /// refresh to go.
    pub fn server_answered(self: &Rc<Self>) {
        if self.driver().banner().is_some() {
            self.driver().retry();
        }
    }

    /// The connection's banner (PRINCIPLES.md, 2): "Offline" while the network is down, else why the server is not
    /// answering, or hidden (`vox_core::connection`). At the top of the sidebar, and under the conversation's header
    /// while the split view is collapsed.
    fn show_connection(&self) {
        let trouble = self.driver().banner().map(vox_core::connection::Banner::title);
        if let Some(title) = trouble {
            self.connection_banner.set_title(title);
        }
        self.connection_banner.set_revealed(trouble.is_some());
        if let Some(banner) = self.view_banner.borrow().as_ref() {
            if let Some(title) = trouble {
                banner.set_title(title);
            }
            banner.set_revealed(trouble.is_some() && self.split.is_collapsed());
        }
    }

    /// The account's status from the server, set elsewhere too (Talk's web client, a phone): the status menu shows
    /// it, and do not disturb silences the sounds that respect it.
    pub fn refresh_own_status(self: &Rc<Self>) {
        self.driver().refresh_own_status();
    }

    /// The account's status as the server has it now: the foot, the status menu and the top bar icon.
    /// Where the server has no statuses (`offered` false), the status items are dimmed and the foot says why.
    fn own_status_changed(&self, status: Option<vox_core::talk_api::user_status::StatusType>, message: Option<&str>, offered: bool) {
        let own = vox_core::statuses::Own::new(true, offered, status, message);
        self.show_own_status(&own);
        self.show_status_for_all();
        let app = self.window.application();
        for name in ["status", "status-message"] {
            if let Some(action) = app.as_ref().and_then(|app| app.lookup_action(name)).and_then(|action| action.downcast::<gio::SimpleAction>().ok()) {
                action.set_enabled(offered);
            }
        }
        self.update_tray();
    }

    /// Every account's capabilities fetched again: Talk's settings for all are in them.
    pub fn refresh_capabilities(self: &Rc<Self>) {
        for driver in self.drivers() {
            driver.refresh_capabilities();
        }
    }

    /// Takes notifications off the desktop, by the server's ids.
    pub fn withdraw_notifications(&self, driver: &AccountDriver, ids: &[i64]) {
        let Some(app) = self.window.application() else { return };
        let account = driver.account_key().map(|key| key.to_string()).unwrap_or_default();
        for id in ids {
            app.withdraw_notification(&notification_id(&account, *id));
        }
    }

    /// Shows new notifications on the desktop, as the driver words them (`vox_core::notifications::posting`), with the
    /// conversation's picture where it is loaded; clicking one opens its conversation, at the message it is about where
    /// it is about one, and its Mark as Read reads the conversation. An important conversation's
    /// are urgent, which GNOME shows on Do not disturb too. One sound for however many alert at once.
    fn post_notifications(&self, driver: &AccountDriver, posting: vox_core::notifications::Posting) {
        let Some(app) = self.window.application() else { return };
        let Some(account) = driver.account_key() else { return };
        // With more than one account, each notification says whose it is: GNOME's notifications have no subtitle,
        // so the label goes after the title. A federated pair's quiet copy's says the copy shown, which it opens
        // (`AppStore::opens`), as the row does, whichever copy's server told first.
        for posted in &posting.posted {
            let shown_account = posted.token.as_ref().map_or_else(|| account.clone(), |token| self.app.opens(&account.conversation(token.clone())).account);
            let label = self.label_of(&shown_account).text;
            let shown = gio::Notification::new(&vox_core::accounts::titled(&posted.alert.title, &label));
            // No body is left unset: GLib 2.90 logs a failed assertion for None (seen on Fedora Kinoite 45).
            if let Some(body) = posted.alert.body.as_deref() {
                shown.set_body(Some(body));
            }
            if posted.urgent {
                shown.set_priority(gio::NotificationPriority::Urgent);
            }
            if let (Some(token), Some(version)) = (&posted.token, &posted.avatar_version) {
                let key = format!("{token}:{version}");
                if let Some(texture) = self.state.borrow().avatars.get(&key) {
                    shown.set_icon(&util::notification_icon(texture, &key));
                }
            }
            // Named by the conversation's id, so a click opens it on its own account.
            let named = posted.token.as_ref().map(|token| account.conversation(token.clone()).id());
            match (&named, posted.message_id) {
                (Some(named), Some(id)) => shown.set_default_action_and_target_value("app.open-message", Some(&(named.as_str(), id).to_variant())),
                (Some(named), None) => shown.set_default_action_and_target_value("app.open-conversation", Some(&named.to_variant())),
                (None, _) => {}
            }
            // Mark as Read reads the conversation without showing the window, as the Mac's notification does.
            if let Some(named) = &named {
                shown.add_button_with_target_value(tr("Mark as Read"), "app.mark-read", Some(&named.to_variant()));
            }
            app.send_notification(Some(&notification_id(account.as_str(), posted.id)), &shown);
        }
        if posting.sound {
            crate::sounds::play_message();
        }
    }

    /// What changed of the calls ringing here since the last take (`vox_core::store::calls`), drawn in its order:
    /// rings that stopped lose their sound, dialog (`sounds::when_stopped`) and notification; missed calls are told
    /// (one that rang out with Join while it goes on), told again without Join once that call ends, or taken away when
    /// it is joined here; rings that started ring.
    fn draw_calls(self: &Rc<Self>, driver: &AccountDriver) {
        let changes = driver.take_calls();
        let app = self.window.application();
        for token in &changes.stopped {
            crate::sounds::stop_ringing(token);
            if let Some(app) = &app {
                crate::ring_notification::withdraw(app, token);
            }
        }
        if let Some(app) = &app {
            for effect in &changes.effects {
                match effect {
                    CallEffect::Missed { token, missed, goes_on: false } => missed_call(app, token, missed, MissedCall::Over),
                    CallEffect::Missed { token, missed, goes_on: true } => missed_call(app, token, missed, MissedCall::GoesOn),
                    // Told again without Join, in its place. Not on KDE Plasma, which has no quiet way to: a
                    // notification replaced at normal urgency pops up again, and a low one is kept neither as a popup
                    // nor in the history. There it stays as it was, and its Join says the call has ended
                    // (`join-missed-call`).
                    CallEffect::MissedOver { token, missed } => {
                        if !util::on_plasma() {
                            missed_call(app, token, missed, MissedCall::OverSince);
                        }
                    }
                    CallEffect::MissedJoined { token } => app.withdraw_notification(&missed_call_id(token)),
                }
            }
        }
        let label = driver.account_key().map(|key| self.label_of(&key).text).unwrap_or_default();
        for ring in &changes.started {
            self.ring(&ring.conversation, ring.audible, ring.waiting.then_some(ring.holdable), &label);
        }
        self.update_tray();
    }

    /// A call rings (`vox_core::store::calls`): a notification with Join naming who started it, and the ring while it
    /// lasts. While Vox Nubis has the focus, the window's own dialog in the notification's place
    /// (`incoming_call`).
    /// `waiting`: this client is in another call, so it rings as call waiting (a soft tone once, and End & Answer,
    /// Hold & Answer where it holds, and Decline), whether Hold & Answer is offered.
    fn ring(self: &Rc<Self>, conversation: &Conversation, audible: bool, waiting: Option<bool>, label: &str) {
        let Some(app) = self.window.application() else { return };
        let announcement = vox_core::calls::announce(conversation);
        let title = vox_core::accounts::titled(&announcement.notification_title(), label);
        let body = announcement.notification_body();
        let notification = gio::Notification::new(&title);
        if let Some(body) = &body {
            notification.set_body(Some(body));
        }
        notification.set_priority(gio::NotificationPriority::Urgent);
        // The conversation's picture, where the list has fetched it.
        let key = format!("{}:{}", conversation.token, conversation.avatar_version);
        let picture = self.state.borrow().avatars.get(&key).cloned();
        if let Some(texture) = &picture {
            notification.set_icon(&util::notification_icon(texture, &key));
        }
        // Not now first and the answer last, as the dialog and a phone have them; with video between, as GNOME
        // shows three buttons.
        let (answer, with_video, decline) = announcement.buttons();
        use crate::ring_notification::Action as RingAction;
        use vox_core::store::calls::WaitingOffer;
        // Waiting: End & Answer joins as Answer does (which hangs up the call this client is in), Hold & Answer holds.
        let buttons = match waiting {
            None => vec![(decline, RingAction::Decline), (with_video, RingAction::AnswerWithVideo), (answer, RingAction::Answer)],
            Some(true) => vec![(decline, RingAction::Decline), (announcement.waiting_button(WaitingOffer::AnswerEnding), RingAction::Answer), (announcement.waiting_button(WaitingOffer::AnswerHolding), RingAction::HoldAndAnswer)],
            Some(false) => vec![(decline, RingAction::Decline), (announcement.waiting_button(WaitingOffer::AnswerEnding), RingAction::Answer)],
        };
        for (words, action) in &buttons {
            notification.add_button_with_target_value(words, &format!("app.{}", action.action()), Some(&conversation.token.to_variant()));
        }
        notification.set_default_action_and_target_value("app.open-conversation", Some(&conversation.token.to_variant()));
        // In a sandbox on KDE Plasma, straight to Plasma's server, where it stays as long as it rings.
        let ringing = crate::ring_notification::Ringing {
            token: &conversation.token,
            title: &title,
            body: body.as_deref(),
            picture: picture.as_ref(),
            buttons,
        };
        crate::sounds::ring(&conversation.token, audible, waiting.is_some(), &self.store);
        // The top bar icon shows the ring while it lasts (it shows it from the refresh that started it).
        let weak = Rc::downgrade(self);
        crate::sounds::when_stopped(&conversation.token, move || {
            // Later, as a ring may stop while the window is busy.
            glib::idle_add_local_once(move || {
                if let Some(this) = weak.upgrade() {
                    this.update_tray();
                }
            });
        });
        // The dialog, or the notification: never both, so an urgent popup does not flash before the dialog takes its
        // place.
        let dialog = crate::incoming_call::focused_window(self).is_some_and(|parent| crate::incoming_call::show(self, conversation, &parent));
        if !dialog {
            crate::ring_notification::send(&app, &ringing, &notification);
        }
    }

    /// Brings the conversation list up to date in place: rows of conversations gone are removed, new ones added, the
    /// rest kept with only what changed redrawn, and moved by sorting rather than taken out, so the selection, the
    /// keyboard's focus, the scroll and an open row menu stay.
    pub fn render_list(self: &Rc<Self>) {
        let order = self.sort_order();
        let count_all = self.store.settings().archived_badge_all;
        let grid_chosen = self.store.settings().favorites_grid;
        let drivers = self.drivers();
        let lists: HashMap<vox_core::store::AccountKey, (AccountDriver, Arc<vox_core::conversations::ConversationList>)> =
            drivers.iter().filter_map(|driver| Some((driver.account_key()?, (driver.clone(), driver.list())))).collect();
        for (account, (_, list)) in &lists {
            self.palette.list_changed(account, list);
        }
        let show = self.state.borrow().show;
        let accounts = self.accounts_shown();
        let (shown, archived_badge, archived_attention) = {
            // The list's view, the core's (`vox_core::store::views`): the filter's rows, breakout rooms reached from
            // their main conversation, as in Talk's web client, not listed, and the open conversation's row kept in
            // Unread and Mentions once read.
            let view = vox_core::store::views::ListView {
                order,
                manual: self.manual_order(),
                search: String::new(),
                show,
                tag: None,
                selected: self.state.borrow().open.as_ref().map(|(key, _)| key.token.clone()),
                count_all,
                accounts: accounts.clone(),
            };
            let previous = self.state.borrow().filter_shown.clone();
            let rows = self.app.rows(&view, &previous);
            // All Conversations is the favourites and the rest, of the accounts the filter keeps (the core leaves the
            // others out); the other filters' rows are `shown`.
            let shown: Vec<_> = if show == Show::All { rows.favorites.into_iter().chain(rows.conversations).collect() } else { rows.shown };
            self.state.borrow_mut().filter_shown = shown.iter().map(|row| row.key.clone()).collect();
            (shown.into_iter().map(|row| (row.key, row.conversation)).collect::<Vec<(ConversationKey, Conversation)>>(), rows.archived_badge, rows.archived_attention)
        };
        // Rows of conversations no longer in the list at all go; those the filter leaves out are kept for later.
        let listed = |id: &String| ConversationKey::from_id(id).is_some_and(|key| lists.get(&key.account).is_some_and(|(_, list)| list.get(&key.token).is_some()));
        self.rows.borrow_mut().retain(|id, _| listed(id));
        self.tiles.borrow_mut().retain(|id, _| listed(id));
        // The favourites as a grid, where chosen, over All Conversations; the filters list them as rows.
        let grid = grid_chosen && show == Show::All;
        let mut wanted_tiles: Vec<gtk::FlowBoxChild> = Vec::new();
        // Each account's own, and the rows whose change waits for the server, which have the waiting look.
        let owns: HashMap<vox_core::store::AccountKey, (vox_core::store::identities::Own, std::collections::HashSet<String>)> =
            lists.iter().map(|(key, (driver, _))| (key.clone(), (self.own_of(driver), driver.waiting_for_server()))).collect();
        // Favourites (Talk's pinned conversations, the same on every device) in a section of their own, over All
        // Conversations.
        let sections = show == Show::All
            && shown.iter().any(|(_, conversation)| conversation.is_favorite)
            && shown.iter().any(|(_, conversation)| !conversation.is_favorite);
        let mut wanted: Vec<gtk::ListBoxRow> = Vec::new();
        let mut in_favorites = None;
        for (key, conversation) in &shown {
            let (Some((_, all)), Some((own, waiting))) = (lists.get(&key.account), owns.get(&key.account)) else { continue };
            let id = key.id();
            if sections && in_favorites != Some(conversation.is_favorite) {
                in_favorites = Some(conversation.is_favorite);
                // The grid has its heading above it, outside the list.
                if !(grid && conversation.is_favorite) {
                    wanted.push(if conversation.is_favorite { self.favorites_header.clone() } else { self.conversations_header.clone() });
                }
            }
            if grid && conversation.is_favorite {
                let existing = self.tiles.borrow().get(&id).cloned();
                let tile = match existing {
                    Some(tile) => tile,
                    None => {
                        let tile = self.favorite_tile(&id);
                        self.tiles.borrow_mut().insert(id.clone(), tile.clone());
                        tile
                    }
                };
                tile.show(self, key, all, conversation, own, waiting.contains(&conversation.token));
                wanted_tiles.push(tile.child.clone());
                continue;
            }
            let existing = self.rows.borrow().get(&id).cloned();
            let row = match existing {
                Some(row) => row,
                None => {
                    let row = self.conversation_row(&id);
                    self.rows.borrow_mut().insert(id.clone(), row.clone());
                    row
                }
            };
            row.show(self, key, all, conversation, own, Marks { archived: conversation.is_archived && show != Show::Archived, waiting: waiting.contains(&conversation.token) });
            wanted.push(row.row.clone());
        }
        self.show_filter(show, shown.is_empty(), archived_badge, archived_attention, count_all);

        // The tiles first, then the rows: one order, by which both the grid and the list sort.
        let names: Vec<String> = wanted_tiles.iter().map(|tile| tile.widget_name().to_string()).chain(wanted.iter().map(|row| row.widget_name().to_string())).collect();
        // A favourite is a tile or a row, never both: each keeps its own.
        let row_names: Vec<String> = wanted.iter().map(|row| row.widget_name().to_string()).collect();
        let keep: std::collections::HashSet<&str> = row_names.iter().map(String::as_str).collect();
        let tile_names: Vec<String> = wanted_tiles.iter().map(|tile| tile.widget_name().to_string()).collect();
        let keep_tiles: std::collections::HashSet<&str> = tile_names.iter().map(String::as_str).collect();
        let mut child = self.favorites_grid.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            if let Some(tile) = current.downcast_ref::<gtk::FlowBoxChild>() {
                if !keep_tiles.contains(tile.widget_name().as_str()) {
                    self.favorites_grid.remove(tile);
                }
            }
        }
        let mut child = self.list_box.first_child();
        while let Some(current) = child {
            child = current.next_sibling();
            if let Some(row) = current.downcast_ref::<gtk::ListBoxRow>() {
                if !keep.contains(row.widget_name().as_str()) {
                    self.list_box.remove(row);
                }
            }
        }
        let wanted_positions: HashMap<String, usize> = names.iter().enumerate().map(|(place, name)| (name.clone(), place)).collect();
        {
            let mut positions = self.positions.borrow_mut();
            if self.pointer_busy() {
                // The rows shown keep their places until the sort, and new ones (a conversation someone added the
                // account to) come in below them, so nothing under the pointer moves down.
                let mut next = positions.values().copied().max().map_or(0, |last| last + 1);
                for name in &names {
                    if !positions.contains_key(name) {
                        positions.insert(name.clone(), next);
                        next += 1;
                    }
                }
            } else {
                *positions = wanted_positions.clone();
            }
        }
        *self.wanted_positions.borrow_mut() = wanted_positions;
        for row in &wanted {
            if row.parent().is_none() {
                self.list_box.append(row);
            }
        }
        for tile in &wanted_tiles {
            if tile.parent().is_none() {
                self.favorites_grid.append(tile);
            }
        }
        self.favorites_grid.set_visible(!wanted_tiles.is_empty());
        self.favorites_heading.set_visible(!wanted_tiles.is_empty() && sections);
        if *self.shown_order.borrow() != names {
            *self.shown_order.borrow_mut() = names;
            self.sort_rows();
        }
        self.sync_selection();
        // The top bar icon's unread mark follows the list at once (a conversation read here, marked unread, left),
        // not at the next refresh; views that do not change go nowhere.
        self.update_tray();
    }

    /// Puts the rows in the order of `positions`, unless the pointer is in use over the list: then once it leaves,
    /// or rests there for a few seconds, so a row never moves just as it is clicked.
    fn sort_rows(self: &Rc<Self>) {
        if !self.pointer_busy() {
            self.sort_pending.set(false);
            *self.positions.borrow_mut() = self.wanted_positions.borrow().clone();
            self.list_box.invalidate_sort();
            self.favorites_grid.invalidate_sort();
            return;
        }
        if self.sort_pending.replace(true) {
            return;
        }
        self.sort_when_pointer_rests();
    }

    /// Whether the pointer is over the list and moved there lately.
    fn pointer_busy(&self) -> bool {
        self.pointer_in_list.get() && self.pointer_moved.get().elapsed() < POINTER_REST
    }

    /// One timer, while a sort waits: when it fires with the pointer at rest, the rows move; else it waits again for
    /// the rest of the time.
    fn sort_when_pointer_rests(self: &Rc<Self>) {
        let wait = POINTER_REST.saturating_sub(self.pointer_moved.get().elapsed()) + Duration::from_millis(50);
        glib::timeout_add_local_once(wait, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move || {
                if !this.sort_pending.get() {
                    return;
                }
                if this.pointer_busy() {
                    this.sort_when_pointer_rests();
                } else {
                    this.apply_pending_sort();
                }
            }
        ));
    }

    fn apply_pending_sort(&self) {
        if self.sort_pending.replace(false) {
            *self.positions.borrow_mut() = self.wanted_positions.borrow().clone();
            self.list_box.invalidate_sort();
            self.favorites_grid.invalidate_sort();
        }
    }

    /// The list's selection is the open conversation's row, in a wide window (a breakout room's is its main
    /// conversation's, `vox_core::sidebar::row_token`, as rooms are not listed); collapsed to one page at a time, no
    /// row is (the selection mode is none there). GTK moves the selection with the keyboard's focus, and this puts it
    /// back, so the highlight stays on the conversation that is open and the focus ring shows where the keyboard is.
    fn sync_selection(&self) {
        if self.syncing_selection.get() {
            return;
        }
        let row_token = if self.split.is_collapsed() {
            None
        } else {
            self.open_key().map(|key| {
                let list = self.entry(&key.account).map(|entry| entry.driver.list());
                let row = list.as_ref().and_then(|list| list.get(&key.token).map(|conversation| vox_core::sidebar::row_token(list, conversation).to_string()));
                key.account.conversation(row.unwrap_or(key.token)).id()
            })
        };
        let wanted = row_token.as_ref().and_then(|token| self.rows.borrow().get(token).map(|row| row.row.clone())).filter(|row| row.parent().is_some());
        let wanted_tile = row_token.as_ref().and_then(|token| self.tiles.borrow().get(token).map(|tile| tile.child.clone())).filter(|tile| tile.parent().is_some());
        let tile_selected = self.favorites_grid.selected_children();
        if self.list_box.selected_row() == wanted && tile_selected.first() == wanted_tile.as_ref() && tile_selected.len() <= 1 {
            return;
        }
        self.syncing_selection.set(true);
        match &wanted {
            Some(row) => self.list_box.select_row(Some(row)),
            None => self.list_box.unselect_all(),
        }
        match &wanted_tile {
            Some(tile) => self.favorites_grid.select_child(tile),
            None => self.favorites_grid.unselect_all(),
        }
        self.syncing_selection.set(false);
    }

    /// Whether rows can be dragged to order the list: in Manual order, over the whole list (not a filter's part of it).
    fn reorderable(&self) -> bool {
        self.sort_order() == SortOrder::Manual && self.state.borrow().show == Show::All
    }

    /// Opens the conversation `by` rows on from the open one in the list as shown (the first or last when none is
    /// open), only among those with unread messages when `unread`; wrapping round.
    fn step_conversation(self: &Rc<Self>, by: isize, unread: bool) {
        let unread_tokens: std::collections::HashSet<String> = self
            .drivers()
            .iter()
            .filter_map(|driver| Some((driver.account_key()?, driver.list())))
            .flat_map(|(key, list)| list.all().filter(|conversation| conversation.unread_messages > 0).map(|conversation| key.conversation(conversation.token.clone()).id()).collect::<Vec<_>>())
            .collect();
        let mut tokens = Vec::new();
        let mut index = 0;
        while let Some(tile) = self.favorites_grid.child_at_index(index) {
            let token = tile.widget_name().to_string();
            if !unread || unread_tokens.contains(&token) {
                tokens.push(token);
            }
            index += 1;
        }
        let mut index = 0;
        while let Some(row) = self.list_box.row_at_index(index) {
            let token = row.widget_name().to_string();
            if !token.starts_with("vox:") && (!unread || unread_tokens.contains(&token)) {
                tokens.push(token);
            }
            index += 1;
        }
        let open = self.open_id();
        if let Some(token) = vox_core::sidebar::step(&tokens, open.as_deref(), by) {
            self.open_conversation(&token);
        }
    }

    /// The conversation list's order, as chosen.
    fn sort_order(&self) -> SortOrder {
        SortOrder::parse(&self.store.settings().conversation_order)
    }

    /// Whose messages are one's own on `driver`'s account: its kept user before the first connection.
    pub fn own_of(&self, driver: &AccountDriver) -> vox_core::store::identities::Own {
        let own = driver.own();
        if !own.user_id.is_empty() {
            return own;
        }
        let kept = driver.account_key().and_then(|key| self.store.files().accounts().into_iter().find(|account| account.key() == key.as_str()));
        kept.map(|account| vox_core::store::identities::Own::user(&account.user_id)).unwrap_or_default()
    }

    /// Whose conversations the list shows (the filter's Accounts section): every account's, or one's while it is in
    /// the window.
    pub fn accounts_shown(&self) -> vox_core::list_filter::Accounts {
        if self.accounts.borrow().len() < 2 {
            return vox_core::list_filter::Accounts::All;
        }
        self.store.settings().accounts_shown(&self.app.accounts())
    }

    /// The account signed in, or kept for a start that has not connected yet (the cached list shows meanwhile).
    /// The first account's, which is the accounts' file's first unless that one gave way (`Window::first_signed_out`).
    pub fn kept_account(&self) -> Option<vox_core::account::Account> {
        self.session().map(|session| session.account).or_else(|| {
            let first = self.driver().account_key();
            self.store.accounts().into_iter().find(|account| first.as_ref().is_some_and(|key| key.as_str() == account.key())).or_else(|| self.store.account())
        })
    }

    /// The key of [`Window::kept_account`].
    pub fn account_key(&self) -> Option<String> {
        self.kept_account().map(|account| account.key())
    }

    /// The order for Manual: each account's own, one after the other in the accounts' order (`ListView::manual`).
    fn manual_order(&self) -> Vec<String> {
        let first = self.account_key();
        let mut keys: Vec<String> = self.drivers().iter().filter_map(AccountDriver::account_key).map(|key| key.to_string()).collect();
        if keys.is_empty() {
            keys.extend(first);
        }
        keys.iter().flat_map(|key| self.manual_order_of(key)).collect()
    }

    /// An account's own order, for Manual, kept with the account (`AccountFiles::manual_order`). An order kept in
    /// `settings.json` before is handed over once and left there, for a version before the database to find.
    fn manual_order_of(&self, key: &str) -> Vec<String> {
        if let Some(order) = self.store.files().manual_order(key) {
            return order;
        }
        let handed = self.store.settings().manual_order.get(key).cloned().unwrap_or_default();
        if !handed.is_empty() {
            let _ = self.store.files().set_manual_order(key, &handed);
        }
        handed
    }

    /// Drag a row onto another to put it there, in Manual order: the list as shown becomes the manual order, with the
    /// move. The drag carries the app's own type, so nothing else dropped on a row moves one. In any other order, or
    /// while searching, the row does not drag.
    fn make_draggable(self: &Rc<Self>, row: &gtk::Widget) {
        let token = row.widget_name().to_string();
        let source = gtk::DragSource::builder().actions(gtk::gdk::DragAction::MOVE).build();
        let weak = Rc::downgrade(self);
        source.connect_prepare(move |_, _, _| {
            weak.upgrade().filter(|this| this.reorderable())?;
            Some(gtk::gdk::ContentProvider::for_bytes(CONVERSATION_MIME, &glib::Bytes::from(token.as_bytes())))
        });
        source.connect_drag_begin(glib::clone!(
            #[weak]
            row,
            move |source, _| source.set_icon(Some(&gtk::WidgetPaintable::new(Some(&row))), 0, 0)
        ));
        row.add_controller(source);
    }

    /// What a conversation's row takes when dropped on it (DESIGN.md, "Drag and drop"): another row, in Manual
    /// order; a file or message from a timeline, passed on to this conversation; and from outside, files, pictures,
    /// links and text, which open the conversation and go in as a drop on it would.
    fn accept_drops(self: &Rc<Self>, row: &gtk::Widget) {
        let token = row.widget_name().to_string();
        let formats = gtk::gdk::ContentFormatsBuilder::new()
            .add_mime_type(CONVERSATION_MIME)
            .add_mime_type(crate::message::PASSED_MIME)
            .add_type(gtk::gdk::FileList::static_type())
            .add_type(gtk::gdk::Texture::static_type())
            .add_type(glib::Type::STRING)
            .build();
        let target = gtk::DropTargetAsync::new(Some(formats), gtk::gdk::DragAction::COPY | gtk::gdk::DragAction::MOVE);
        let weak = Rc::downgrade(self);
        target.connect_accept(move |_, drop| {
            let formats = drop.formats();
            // A row is only moved in Manual order.
            !(formats.contain_mime_type(CONVERSATION_MIME) && !weak.upgrade().is_some_and(|this| this.reorderable()))
        });
        target.connect_drop(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            false,
            move |_, drop, _, _| {
                let (this, drop, token) = (this.clone(), drop.clone(), token.clone());
                glib::spawn_future_local(async move {
                    let action = this.take_row_drop(&drop, &token).await;
                    drop.finish(action);
                });
                true
            }
        ));
        row.add_controller(target);
    }

    async fn take_row_drop(self: &Rc<Self>, drop: &gtk::gdk::Drop, token: &str) -> gtk::gdk::DragAction {
        use gtk::gdk::DragAction;
        let formats = drop.formats();
        for mime in [CONVERSATION_MIME, crate::message::PASSED_MIME] {
            if !formats.contain_mime_type(mime) {
                continue;
            }
            let Ok((stream, _)) = drop.read_future(&[mime], glib::Priority::DEFAULT).await else { return DragAction::empty() };
            let Ok(bytes) = stream.read_bytes_future(1 << 20, glib::Priority::DEFAULT).await else { return DragAction::empty() };
            let text = String::from_utf8_lossy(&bytes).to_string();
            if mime == CONVERSATION_MIME {
                return if self.move_conversation(&text, Some(token)) { DragAction::MOVE } else { DragAction::empty() };
            }
            return if self.pass_on(&text, token) { DragAction::COPY } else { DragAction::empty() };
        }
        let Some(value) = crate::conversation::read_drop(drop).await else { return DragAction::empty() };
        self.open_conversation(token);
        let taken = self.open_view().is_some_and(|view| view.take_drop(&value));
        if taken {
            DragAction::COPY
        } else {
            DragAction::empty()
        }
    }

    /// A file or a message from a timeline passed on to another conversation (`message::passed`): the file shared
    /// there from the account's files, the message's text posted as forwarded. Whether it went.
    fn pass_on(self: &Rc<Self>, passed: &str, token: &str) -> bool {
        let Some(passed) = crate::message::Passed::parse(passed) else { return false };
        // From the open conversation's timeline, so to a conversation of its account: Talk forwards within one server.
        let (Some(target), Some(source)) = (self.key_of(token), self.open_key()) else { return false };
        if target.account != source.account {
            self.toast(vox_core::accounts::forwarding_stays_in_account());
            return false;
        }
        if passed.source_conversation() == target.token {
            return false;
        }
        let (author, forwarded) = match passed {
            crate::message::Passed::File { path, name, shareable, .. } => {
                // A file its owner did not let be shared on is withheld and said so, not refused by the server.
                let permissions = (!shareable).then_some(1);
                let file = vox_core::talk_api::rich::FileRef { path, name, permissions, ..Default::default() };
                (String::new(), vox_core::forward::Forwarded::files([file]))
            }
            crate::message::Passed::Message { author, text, .. } => (author, vox_core::forward::Forwarded::text(text)),
        };
        self.forward(token, &author, forwarded)
    }

    /// Forwards a message to a conversation (SPEC.md, "Forwarding"): its files shared there from the account's files,
    /// its text posted as forwarded from `author`; a toast says where it went, or why not. Whether it was sent off.
    pub fn forward(self: &Rc<Self>, named: &str, author: &str, forwarded: vox_core::forward::Forwarded) -> bool {
        let driver = self.driver_for(named);
        let token = ConversationKey::token_of(named);
        let name = driver.conversation(token).map(|conversation| conversation.display_name.clone()).unwrap_or_default();
        self.forward_to(&driver, &[(token.to_string(), name)], author, forwarded, "")
    }

    /// Forwards a message to each of `targets` (token and name) in turn, with `note` first where it is not empty
    /// (SPEC.md, "Forwarding"; the core's `forward::send_each`); one that fails does not stop the rest. One toast says
    /// where it went and, in words, each failure. Whether it was sent off.
    pub fn forward_to(self: &Rc<Self>, driver: &AccountDriver, targets: &[(String, String)], author: &str, forwarded: vox_core::forward::Forwarded, note: &str) -> bool {
        let Some(session) = driver.session() else { return false };
        if targets.is_empty() {
            return false;
        }
        if forwarded.is_empty() {
            // Only files their owners did not let be shared on: said so, nothing sent.
            let Some(words) = forwarded.withheld_words() else { return false };
            self.toast(&words);
            return true;
        }
        let (client, targets, author, note) = (session.client.clone(), targets.to_vec(), author.to_string(), note.to_string());
        let tokens: Vec<String> = targets.iter().map(|(token, _)| token.clone()).collect();
        let sent = forwarded.clone();
        let driver = driver.clone();
        tasks::run(async move { vox_core::forward::send_each(&client, &targets, &author, &sent, Some(note.as_str())).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |(reached, failures)| {
                this.toast(&vox_core::forward::said_together(&forwarded, &reached, &failures));
                // Each conversation forwarded to is stale: the store fetches a few alone, or one list for more.
                for token in &tokens {
                    driver.stale(token);
                }
            }
        ));
        true
    }

    /// A row dragged onto another (Manual): within its own account's order; onto another account's row it stays,
    /// as each account keeps its own order (docs/store.md, D18), and a toast says why. Whether it moved.
    fn move_conversation(self: &Rc<Self>, moved: &str, before: Option<&str>) -> bool {
        let Some(moved) = self.key_of(moved) else { return false };
        let before = before.and_then(|before| self.key_of(before));
        if before.as_ref().is_some_and(|before| before.account != moved.account) {
            self.toast(vox_core::accounts::order_stays_in_account());
            return false;
        }
        let Some(entry) = self.entry(&moved.account) else { return false };
        let key = moved.account.to_string();
        let shown: Vec<String> = entry.driver.list().ordered_by(SortOrder::Manual, &self.manual_order_of(&key)).iter().map(|conversation| conversation.token.clone()).collect();
        let order = vox_core::conversations::move_in_order(&shown, &moved.token, before.as_ref().map(|before| before.token.as_str()));
        if let Err(error) = self.store.files().set_manual_order(&key, &order) {
            log::warn!("the manual order was not kept: {error}");
        }
        self.render_list();
        true
    }

    /// Chooses the conversation list's order. Choosing Manual starts from the order shown, so nothing jumps.
    fn set_sort_order(self: &Rc<Self>, order: SortOrder) {
        if order == SortOrder::Manual {
            for driver in self.drivers() {
                let Some(key) = driver.account_key().map(|key| key.to_string()).filter(|key| self.manual_order_of(key).is_empty()) else { continue };
                let shown: Vec<String> = driver.list().ordered_by(self.sort_order(), &[]).iter().map(|conversation| conversation.token.clone()).collect();
                let _ = self.store.files().set_manual_order(&key, &shown);
            }
        }
        let mut settings = self.store.settings();
        settings.conversation_order = order.key().to_string();
        let _ = self.store.save_settings(&settings);
        self.render_list();
    }

    /// The row's menu (DESIGN.md, "Menus"): Mark as Read or Unread and Favorite (a check); Notifications, the levels
    /// as radio items with the current one chosen; Archive; Leave Conversation… last, asking first. Its states are
    /// the conversation's as the list has it when the menu opens.
    fn conversation_menu(self: &Rc<Self>, row: &gtk::Widget, named: &str, at: Option<(f64, f64)>) {
        let Some(key) = self.key_of(named) else { return };
        let Some(conversation) = self.driver_for(named).conversation(&key.token) else { return };
        use vox_core::talk_api::conversations::NotificationLevel;
        // Translators: a conversation's notifications: for every message, only when one is mentioned, or none.
        const LEVELS: [(&str, &str, NotificationLevel); 3] = [("always", to_translate("All Messages"), NotificationLevel::Always), ("mention", to_translate("Mentions Only"), NotificationLevel::Mention), ("never", to_translate("Off"), NotificationLevel::Never)];
        let actions = gio::SimpleActionGroup::new();
        let menu = gio::Menu::new();
        let token = key.id();
        // Each is an intent the row shows at once (`mark_read_here`, `mark_unread_here`, `set_favorite`,
        // `set_notification_level`), ended by the server's answer, or put back with a toast if refused.
        let first = gio::Menu::new();
        let read = gio::SimpleAction::new("read", None);
        let unread = conversation.unread_messages > 0;
        // Translators: the menu of a conversation in the list.
        first.append(Some(if unread { tr("Mark as Read") } else { tr("Mark as Unread") }), Some("row.read"));
        let (weak, read_token) = (Rc::downgrade(self), token.clone());
        read.connect_activate(move |_, _| {
            let Some(this) = weak.upgrade() else { return };
            if unread {
                this.mark_read_here(&read_token);
            } else {
                this.mark_unread_here(&read_token);
            }
        });
        actions.add_action(&read);
        // Translators: a check in a conversation's menu: the conversation is a favourite, at the top of the list.
        first.append(Some(tr("Favorite")), Some("row.favorite"));
        let favorite = gio::SimpleAction::new_stateful("favorite", None, &conversation.is_favorite.to_variant());
        let (weak, favorite_token) = (Rc::downgrade(self), token.clone());
        favorite.connect_activate(move |action, _| {
            let favorite = !action.state().and_then(|state| state.get::<bool>()).unwrap_or(false);
            action.set_state(&favorite.to_variant());
            if let Some(this) = weak.upgrade() {
                this.set_favorite(&favorite_token, favorite);
            }
        });
        actions.add_action(&favorite);
        menu.append_section(None, &first);

        let levels = gio::Menu::new();
        let current = conversation.notifications().effective(conversation.kind);
        let current = LEVELS.iter().find(|(_, _, level)| *level == current).map(|(key, _, _)| *key).unwrap_or("mention");
        for (key, label, _) in LEVELS {
            levels.append_item(&crate::menus::item(tr(label), "row.notify", Some(&key.to_variant())));
        }
        let notify = gio::SimpleAction::new_stateful("notify", Some(glib::VariantTy::STRING), &current.to_variant());
        let (weak, notify_token) = (Rc::downgrade(self), token.clone());
        notify.connect_activate(move |action, parameter| {
            let Some(key) = parameter.and_then(|parameter| parameter.get::<String>()) else { return };
            let Some((_, _, level)) = LEVELS.iter().find(|(known, _, _)| *known == key).copied() else { return };
            action.set_state(&key.to_variant());
            if let Some(this) = weak.upgrade() {
                this.set_notification_level(&notify_token, level);
            }
        });
        actions.add_action(&notify);
        let notifications = gio::Menu::new();
        notifications.append_submenu(Some(tr("Notifications")), &levels);
        menu.append_section(None, &notifications);
        let archiving_section = gio::Menu::new();
        let archive = !conversation.is_archived;
        // Translators: the action that archives a conversation, or brings it back.
        archiving_section.append(Some(if archive { tr_in("verb", "Archive") } else { tr("Unarchive") }), Some("row.archive"));
        let archiving = gio::SimpleAction::new("archive", None);
        let (weak, archive_token) = (Rc::downgrade(self), token.clone());
        archiving.connect_activate(move |_, _| {
            if let Some(this) = weak.upgrade() {
                this.set_archived(&archive_token, archive, false);
            }
        });
        actions.add_action(&archiving);
        menu.append_section(None, &archiving_section);

        if conversation.can_leave_conversation {
            let danger = gio::Menu::new();
            danger.append(Some(tr("Leave Conversation…")), Some("row.leave"));
            menu.append_section(None, &danger);
            let leave = gio::SimpleAction::new("leave", None);
            let (weak, leave_token) = (Rc::downgrade(self), token.clone());
            leave.connect_activate(move |_, _| {
                if let Some(this) = weak.upgrade() {
                    this.ask_to_leave(&leave_token);
                }
            });
            actions.add_action(&leave);
        }
        let popover = crate::menus::popover(row, &menu, "row", &actions);
        crate::menus::show(&popover, at);
    }

    /// A conversation's row, empty until [`ConversationRow::show`] fills it: its menu, drag and drops are attached
    /// once, for as long as the row lives.
    fn conversation_row(self: &Rc<Self>, token: &str) -> Rc<ConversationRow> {
        let row = Rc::new(ConversationRow::new(token));
        self.attach_conversation(row.row.upcast_ref(), token);
        row
    }

    /// A favourite's tile, empty until [`FavoriteTile::show`] fills it: the row's menu, drag and drops, as a row has.
    fn favorite_tile(self: &Rc<Self>, token: &str) -> Rc<FavoriteTile> {
        let tile = Rc::new(FavoriteTile::new(token));
        self.attach_conversation(tile.child.upcast_ref(), token);
        tile
    }

    /// A conversation's menu, drag and drops on its row or tile, for as long as it lives.
    fn attach_conversation(self: &Rc<Self>, widget: &gtk::Widget, token: &str) {
        self.make_draggable(widget);
        self.accept_drops(widget);
        let (weak, widget_weak, token) = (Rc::downgrade(self), widget.downgrade(), token.to_string());
        crate::menus::attach(widget, false, move |at| {
            if let (Some(this), Some(widget)) = (weak.upgrade(), widget_weak.upgrade()) {
                this.conversation_menu(&widget, &token, at);
            }
        });
    }

    /// The conversation's picture, where it has been fetched (for the desktop's search: `crate::search_provider`).
    pub fn loaded_avatar(&self, conversation: &Conversation) -> Option<gtk::gdk::Texture> {
        self.state.borrow().avatars.get(&format!("{}:{}", conversation.token, conversation.avatar_version)).cloned()
    }

    /// The conversation's picture on `avatar`, its account found by its token (`Window::key_of`).
    pub fn load_conversation_avatar(self: &Rc<Self>, conversation: &Conversation, avatar: &adw::Avatar) {
        let Some(key) = self.key_of(&conversation.token) else { return };
        self.load_conversation_avatar_in(&key.account, conversation, avatar);
    }

    /// The conversation's picture on `avatar`, fetched through its own account (`account`), kept by its token and
    /// version.
    pub fn load_conversation_avatar_in(self: &Rc<Self>, account: &vox_core::store::AccountKey, conversation: &Conversation, avatar: &adw::Avatar) {
        let key = format!("{}:{}", conversation.token, conversation.avatar_version);
        if let Some(texture) = self.state.borrow().avatars.get(&key) {
            avatar.set_custom_image(Some(texture));
            return;
        }
        if !conversation.is_custom_avatar && conversation.kind != ConversationType::OneToOne {
            return;
        }
        let Some(session) = self.entry(account).and_then(|entry| entry.driver.session()) else { return };
        let client = session.client.clone();
        let token = conversation.token.clone();
        let dark = adw::StyleManager::default().is_dark();
        tasks::run(async move { client.conversation_avatar(&token, dark).await.ok() }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            avatar,
            move |bytes: Option<Vec<u8>>| {
                if let Some(texture) = bytes.and_then(|bytes| util::texture(&bytes)) {
                    avatar.set_custom_image(Some(&texture));
                    this.state.borrow_mut().avatars.insert(key, texture);
                }
            }
        ));
    }

    /// Opens the conversation `named` (by its id, `ConversationKey::id`, or by its token, `Window::key_of`) in the
    /// main window, with its own account's session.
    pub fn open_conversation(self: &Rc<Self>, named: &str) {
        let Some(key) = self.key_of(named) else { return };
        // A federated pair's quiet copy (its notification, say) opens the copy shown (`AppStore::opens`).
        let key = self.app.opens(&key);
        let Some(driver) = self.entry(&key.account).map(|entry| entry.driver) else { return };
        let Some(session) = driver.session() else { return };
        let session_key = session.account.key();
        let token = key.token.as_str();
        let Some(conversation) = driver.conversation(token) else { return };
        if let Some((open, view)) = self.state.borrow().open.as_ref() {
            if *open == key {
                // Back to the list in a narrow window and in again: the person left and came back.
                if self.split.is_collapsed() && !self.split.shows_content() {
                    view.came_back();
                }
                self.split.set_show_content(true);
                view.focus_composer();
                return;
            }
        }
        let previous = self.state.borrow_mut().open.take();
        if let Some((previous_key, previous)) = previous {
            if let Some(entry) = self.entry(&previous_key.account) {
                entry.driver.set_open(None);
            }
            previous.close();
        }
        let view = ConversationView::new(self, session, conversation.clone());
        // The connection's banner under its header, for when the sidebar's is out of sight (collapsed).
        let banner = adw::Banner::builder().button_label(tr("Retry")).build();
        banner.connect_button_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.retry_connection()
        ));
        view.add_top_bar(&banner);
        *self.view_banner.borrow_mut() = Some(banner);
        self.show_connection();
        self.content.set_title(&conversation.display_name);
        self.content.set_child(Some(view.widget()));
        self.state.borrow_mut().open = Some((key.clone(), view.clone()));
        // Opened from anywhere (the list, a notification, Go To): Go To's list before typing starts with it.
        self.palette.used(&vox_core::palette::conversation_id(&session_key, token));
        self.remember_account(&key.account);
        self.split.set_show_content(true);
        view.focus_composer();
        // Opened from elsewhere too (a notification, a search): its row is the selected one.
        self.sync_selection();
        // Opening it reads it: its notifications leave the desktop at once; the server's go when the view marks
        // what they are about read (`AccountDriver::read_seen`).
        let shown = driver.set_open(Some(token));
        self.withdraw_notifications(&driver, &shown);
        // Its row shows the last message while it is open, not its draft.
        self.refresh_row(&key.id());
        // The row left, read, goes from Unread and Mentions now, not at the next list (one opened from Go To or a
        // notification changes nothing else in the list).
        if self.state.borrow().show.holds_open_row() {
            self.render_list();
        }
        // Opened before the first list could open the one kept: this one wins, and is kept for the next launch.
        self.reopen.borrow_mut().take();
        self.keep_open_conversation(Some(&key.id()));
    }

    /// Keeps the open conversation for the next launch (the settings' `open_conversation`), or none.
    fn keep_open_conversation(&self, token: Option<&str>) {
        let mut settings = self.store.settings();
        let token = token.unwrap_or_default();
        if settings.open_conversation != token {
            settings.open_conversation = token.to_string();
            let _ = self.store.save_settings(&settings);
        }
    }

    /// Signed out: no conversation is kept to open, now or at the next launch.
    fn forget_kept_conversation(&self) {
        self.reopen.borrow_mut().take();
        self.suspended.borrow_mut().take();
        self.keep_open_conversation(None);
    }

    /// The first list from the server is in: the conversation open when the app last quit opens again, as the Mac's
    /// main window does. While the window is hidden (started at login), it waits to open with the window, as one
    /// closed into the background does; one the list no longer has is forgotten.
    fn reopen_kept(self: &Rc<Self>) {
        let Some(token) = self.reopen.borrow_mut().take() else { return };
        let kept = self.key_of(&token).and_then(|key| self.entry(&key.account)?.driver.conversation(&key.token));
        if kept.is_none() {
            self.keep_open_conversation(None);
            return;
        }
        if self.state.borrow().open.is_some() {
            return;
        }
        if self.window.is_visible() {
            self.open_conversation(&token);
        } else if self.suspended.borrow().is_none() {
            *self.suspended.borrow_mut() = Some(token);
        }
    }

    fn sign_in_page(self: &Rc<Self>) -> gtk::Widget {
        // Translators: the sign-in page: the Nextcloud server's address, typed before signing in through the browser.
        let entry = adw::EntryRow::builder().title(tr("Server address")).build();
        let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
        list.append(&entry);
        // Why the last attempt did not start, under the field it is about, until the address changes (GNOME's
        // entries with an error).
        let problem = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["caption", "error"]).margin_start(12).margin_end(12).visible(false).build();
        entry.upcast_ref::<gtk::Widget>().update_relation(&[gtk::accessible::Relation::DescribedBy(&[problem.upcast_ref()])]);
        // Insensitive until there is an address to sign in to.
        let button = gtk::Button::builder().label(tr("Sign In")).css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).valign(gtk::Align::Start).sensitive(false).build();
        let waiting = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).valign(gtk::Align::Start).build();
        waiting.append(&adw::Spinner::builder().height_request(32).build());
        waiting.append(&gtk::Label::builder().label(tr("Finish signing in in your browser.")).wrap(true).justify(gtk::Justification::Center).build());
        // Translators: under the spinner while signing in: what to do when no browser showed the sign-in page.
        waiting.append(&gtk::Label::builder().label(tr("If no browser opened, open the page again or copy its link into one.")).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label", "caption"]).build());
        // Translators: buttons under the spinner while signing in in the browser.
        let open_again = gtk::Button::builder().label(tr("Open Again")).css_classes(["pill"]).build();
        let copy_link = gtk::Button::builder().label(tr("Copy Link")).css_classes(["pill"]).build();
        let cancel = gtk::Button::builder().label(tr("Cancel")).css_classes(["pill"]).build();
        let actions = gtk::Box::builder().spacing(12).halign(gtk::Align::Center).build();
        actions.append(&cancel);
        actions.append(&open_again);
        actions.append(&copy_link);
        waiting.append(&actions);
        // Sign In and the waiting block take turns in one place of one height, so the page does not jump as
        // waiting starts.
        let turns = gtk::Stack::builder().transition_type(gtk::StackTransitionType::Crossfade).vhomogeneous(true).hhomogeneous(false).build();
        turns.add_named(&button, Some("button"));
        turns.add_named(&waiting, Some("waiting"));
        let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).build();
        let field = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).build();
        field.append(&list);
        field.append(&problem);
        column.append(&field);
        column.append(&turns);
        let clamp = adw::Clamp::builder().maximum_size(420).child(&column).build();
        let notice = gtk::Label::builder().label(tr(product::NOTICE)).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label", "caption"]).build();
        let notice_clamp = adw::Clamp::builder().maximum_size(560).margin_top(24).child(&notice).build();
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        outer.append(&clamp);
        outer.append(&notice_clamp);
        let page = adw::StatusPage::builder()
            // Translators: the sign-in page's heading. {app} is Vox Nubis.
            .title(fill(tr("Welcome to {app}"), &[("app", &product::NAME)]))
            .description(tr("Sign in to your Nextcloud to talk."))
            .child(&outer)
            .build();
        crate::app_icon::show_in(&page);
        self.sign_in_status.replace(Some(page.clone()));
        // Each sign-in attempt has a number; a flow whose attempt was cancelled or replaced is ignored when it ends.
        let attempt = Rc::new(std::cell::Cell::new(0u64));
        // Certificates the person trusted while signing in; the account keeps them.
        let trusted = Rc::new(RefCell::new(Vec::<vox_core::talk_api::TrustedCertificate>::new()));
        // The page the browser was sent to, for Open Again and Copy Link.
        let login_url = Rc::new(RefCell::new(String::new()));
        let show_problem = glib::clone!(
            #[weak]
            entry,
            #[weak]
            problem,
            move |text: Option<&str>| {
                problem.set_label(text.unwrap_or_default());
                problem.set_visible(text.is_some());
                if text.is_some() {
                    entry.add_css_class("error");
                } else {
                    entry.remove_css_class("error");
                }
            }
        );
        let show_problem = Rc::new(show_problem);
        entry.connect_changed(glib::clone!(
            #[weak]
            button,
            #[strong]
            show_problem,
            move |entry| {
                button.set_sensitive(!entry.text().trim().is_empty());
                show_problem(None);
            }
        ));
        let start = glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            entry,
            #[weak]
            button,
            #[weak]
            turns,
            #[strong]
            attempt,
            #[strong]
            trusted,
            #[strong]
            login_url,
            #[strong]
            show_problem,
            move || {
                let server = entry.text().to_string();
                if server.trim().is_empty() {
                    return;
                }
                button.set_sensitive(false);
                show_problem(None);
                attempt.set(attempt.get() + 1);
                let mine = attempt.get();
                let certificates = trusted.borrow().clone();
                let typed_scheme = server.contains("://");
                tasks::run(async move { account::begin_sign_in(&server, &user_agent(), &certificates).await }, glib::clone!(
                    #[weak]
                    this,
                    #[weak]
                    button,
                    #[weak]
                    turns,
                    #[strong]
                    attempt,
                    #[strong]
                    trusted,
                    #[strong]
                    login_url,
                    #[strong]
                    show_problem,
                    move |result| match result {
                        Ok(pending) => {
                            *login_url.borrow_mut() = pending.login_url().to_string();
                            util::open_uri(pending.login_url());
                            turns.set_visible_child_name("waiting");
                            tasks::run(async move { pending.wait(Duration::from_secs(2), Duration::from_secs(20 * 60)).await.map_err(|error| error.words()) }, glib::clone!(
                                #[weak]
                                this,
                                #[weak]
                                button,
                                #[weak]
                                turns,
                                move |result| {
                                    if attempt.get() != mine {
                                        return;
                                    }
                                    turns.set_visible_child_name("button");
                                    button.set_sensitive(true);
                                    this.signed_in(result);
                                }
                            ));
                        }
                        Err(error) => {
                            button.set_sensitive(true);
                            match error.untrusted_certificate() {
                                // Trusted, sign-in starts again with it.
                                Some(certificate) => {
                                    let trusting = certificate.to_trusted();
                                    crate::certificates::ask(&this, certificate, move |_| {
                                        trusted.borrow_mut().retain(|known| known.host != trusting.host);
                                        trusted.borrow_mut().push(trusting);
                                        button.emit_clicked();
                                    }, |_| {});
                                }
                                None => {
                                    let mut words = error.words();
                                    if !typed_scheme {
                                        // Translators: a second line under the sign-in page's field when an address
                                        // typed without http:// or https:// could not be signed in to. {app} is Vox Nubis.
                                        let hint = fill(tr("{app} tried https://. For a server without a certificate, type http:// before the address."), &[("app", &product::NAME)]);
                                        words = format!("{words}\n{hint}");
                                    }
                                    show_problem(Some(&words));
                                }
                            }
                        }
                    }
                ));
            }
        );
        let start = Rc::new(start);
        button.connect_clicked(glib::clone!(
            #[strong]
            start,
            move |_| start()
        ));
        entry.connect_entry_activated(move |_| start());
        open_again.connect_clicked(glib::clone!(
            #[strong]
            login_url,
            move |_| util::open_uri(&login_url.borrow())
        ));
        copy_link.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |button| {
                button.clipboard().set_text(&login_url.borrow());
                this.toast(tr("Link copied"));
            }
        ));
        cancel.connect_clicked(glib::clone!(
            #[weak]
            turns,
            #[weak]
            button,
            move |_| {
                attempt.set(attempt.get() + 1);
                turns.set_visible_child_name("button");
                button.set_sensitive(true);
            }
        ));
        *self.sign_in_entry.borrow_mut() = Some(entry.clone());
        // Adding an account, Cancel at the header's start goes back to the list.
        self.sign_in_cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.stop_adding()
        ));
        let view = adw::ToolbarView::new();
        let header = adw::HeaderBar::builder().show_title(false).build();
        header.pack_start(&self.sign_in_cancel);
        view.add_top_bar(&header);
        view.set_content(Some(&page));
        view.upcast()
    }

    // Adding and removing accounts (SPEC.md, "More than one account").

    /// Add Account… (the account menu, Preferences): the sign-in page over the list, its Login Flow as for the first
    /// account, with Cancel. `server` fills the address, signing in to an account again.
    pub fn add_account(self: &Rc<Self>, server: Option<&str>) {
        crate::preferences::close();
        self.adding.set(true);
        if let Some(entry) = self.sign_in_entry.borrow().as_ref() {
            entry.set_text(server.unwrap_or_default());
        }
        self.sign_in_cancel.set_visible(true);
        self.heading_sign_in(true);
        self.stack.set_visible_child_name("sign-in");
        if let Some(entry) = self.sign_in_entry.borrow().as_ref() {
            entry.grab_focus();
        }
    }

    /// The sign-in page's heading: the welcome for the first account, Add an Account for one more.
    fn heading_sign_in(&self, adding: bool) {
        let Some(page) = self.sign_in_status.borrow().clone() else { return };
        if adding {
            // Translators: the sign-in page's heading while one more account is added beside those signed in.
            page.set_title(tr("Add an Account"));
            // Translators: under the heading of the sign-in page while one more account is added.
            page.set_description(Some(tr("Sign in to one more Nextcloud account, on another server or the same one.")));
        } else {
            page.set_title(&fill(tr("Welcome to {app}"), &[("app", &product::NAME)]));
            page.set_description(Some(tr("Sign in to your Nextcloud to talk.")));
        }
    }

    /// Back from adding an account, to the list.
    fn stop_adding(&self) {
        self.adding.set(false);
        self.sign_in_cancel.set_visible(false);
        self.heading_sign_in(false);
        self.stack.set_visible_child_name("main");
    }

    /// An account signed in from Add Account…: beside the others, in the app's store, connected; one already in the
    /// window takes the new credential (signed in again).
    fn add_signed_in(self: &Rc<Self>, account: Account, credentials: Credentials) {
        self.stop_adding();
        let _ = self.store.save_account(&account);
        let key = vox_core::store::AccountKey::of(&account);
        if let Some(entry) = self.entry(&key) {
            entry.driver.signed_in(account, credentials);
            return;
        }
        let (entry, events) = account_entry(&self.app, &self.store);
        self.follow_events(&entry.driver, events);
        entry.driver.network_changed(gio::NetworkMonitor::default().is_network_available());
        entry.driver.set_in_use(self.window.is_active());
        self.accounts.borrow_mut().push(entry.clone());
        self.just_added.borrow_mut().push(key.clone());
        // Its lasting status, kept from before should it have been here.
        self.app.set_status_override(&key, self.store.settings().account(key.as_str()).status_override());
        entry.driver.signed_in(account, credentials);
        self.relabel();
        self.show_accounts_menu();
    }

    /// An account just added has connected: it takes the app's values of Talk's settings where its own differ, and a
    /// toast lists what changed, with Undo (SPEC.md, "More than one account").
    fn give_app_values(self: &Rc<Self>, key: vox_core::store::AccountKey) {
        let (app, kept, asked) = (self.app.clone(), self.store.settings().talk, key.clone());
        tasks::run(async move { app.give_app_values(&asked, &kept).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |given| {
                let label = this.label_of(&key);
                let name = if label.text.is_empty() { this.entry(&key).and_then(|entry| entry.driver.session()).map(|session| session.account.display_name).unwrap_or_default() } else { label.text };
                let Some(text) = vox_core::unified::notice(&name, &given) else { return };
                this.refresh_capabilities();
                // Translators: the button of the notice that an added account took the other accounts' settings: it
                // gives the account its own settings back.
                let toast = adw::Toast::builder().title(text).button_label(tr("Undo")).timeout(10).build();
                toast.connect_button_clicked(glib::clone!(
                    #[weak]
                    this,
                    move |_| {
                        let (app, key, given) = (this.app.clone(), key.clone(), given.clone());
                        tasks::run(async move { app.undo_given(&key, &given).await.result() }, glib::clone!(
                            #[weak]
                            this,
                            move |result| {
                                this.refresh_capabilities();
                                if let Err(error) = result {
                                    this.toast(&vox_core::failure::say(vox_core::failure::Action::ChangePreference, &error));
                                }
                            }
                        ));
                    }
                ));
                this.add_toast(toast);
            }
        ));
    }

    /// The accounts kept beside the first, at a start: each connects with its credential from the keyring.
    fn start_others(self: &Rc<Self>) {
        let settings = self.store.settings();
        for account in self.store.accounts().into_iter().skip(1) {
            let (entry, events) = account_entry(&self.app, &self.store);
            self.follow_events(&entry.driver, events);
            entry.driver.network_changed(gio::NetworkMonitor::default().is_network_available());
            self.accounts.borrow_mut().push(entry.clone());
            entry.driver.start(account);
        }
        for account in self.store.accounts() {
            let key = vox_core::store::AccountKey::of(&account);
            self.app.set_status_override(&key, settings.account(key.as_str()).status_override());
        }
        self.app.set_pair_choices(settings.pair_choices());
        self.relabel();
        self.show_accounts_menu();
    }

    /// Remove Account… (its page in Preferences): asks first, as it cannot be undone. The last account is signed out
    /// as Sign Out… does.
    pub fn ask_to_remove_account(self: &Rc<Self>, key: &vox_core::store::AccountKey) {
        if self.accounts.borrow().len() < 2 {
            self.sign_out();
            return;
        }
        let name = self.account_name(key);
        // Translators: the dialog before removing one of several accounts. {name} is the account's label or name.
        let dialog = adw::AlertDialog::new(
            Some(&fill(tr("Remove {name}?"), &[("name", &name)])),
            // Translators: the dialog before removing one of several accounts. An app password is the password
            // Nextcloud made for this app alone.
            Some(tr("Its app password is revoked on the server, and its messages, drafts and unsent messages kept on this computer are removed. The other accounts stay. You can add it again at any time.")),
        );
        dialog.add_responses(&[("cancel", tr("Cancel")), ("remove", tr("Remove"))]);
        dialog.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let key = key.clone();
        dialog.connect_response(Some("remove"), glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.remove_account(&key)
        ));
        let parent = crate::preferences::open_window().map(|preferences| preferences.upcast::<gtk::Widget>()).unwrap_or_else(|| self.window.clone().upcast());
        dialog.present(Some(&parent));
    }

    /// Removes account `key` beside others: signed out (its app password revoked), its credential and everything
    /// kept for it gone (`AccountDriver::remove`), its conversations out of the list, its settings forgotten.
    fn remove_account(self: &Rc<Self>, key: &vox_core::store::AccountKey) {
        let Some(entry) = self.entry(key) else { return };
        if self.accounts.borrow().len() < 2 {
            self.sign_out_now();
            return;
        }
        let name = self.account_name(key);
        let was_first = self.is_first(&entry.driver);
        if self.open_key().is_some_and(|open| open.account == *key) {
            self.close_conversation();
            self.forget_kept_conversation();
        }
        entry.driver.remove(self.store.files(), &vox_linux::store::APP_FILES);
        self.store.forget_drafts(key.as_str());
        self.palette.forget_account(key.as_str());
        let mut settings = self.store.settings();
        settings.forget_account(key.as_str());
        let _ = self.store.save_settings(&settings);
        self.accounts.borrow_mut().retain(|kept| !kept.driver.same(&entry.driver));
        if was_first {
            // The next account is the first now: at the sidebar's foot, with its status.
            if let Some(account) = self.kept_account() {
                self.show_account(&account);
            }
            if let Some(session) = self.session() {
                self.load_account_avatar(&session);
            }
            self.refresh_own_status();
        }
        crate::preferences::close();
        self.relabel();
        self.show_accounts_menu();
        self.render_list();
        self.update_tray();
        // Translators: a toast after one of several accounts was removed. {name} is its label or name.
        self.toast(&fill(tr("Removed {name}"), &[("name", &name)]));
    }

    /// An account as the menus and dialogs name it: its label, or its name and server where it has none.
    pub fn account_name(&self, key: &vox_core::store::AccountKey) -> String {
        let label = self.label_of(key).text;
        if !label.is_empty() {
            return label;
        }
        self.store.accounts().into_iter().find(|account| account.key() == key.as_str()).map(|account| account.display_name).unwrap_or_else(|| key.to_string())
    }

    /// The account menu's accounts: each by its name and label, opening its settings, with Sign In to Work Again… under
    /// one the server signed out, then Add Account…; Sign Out… while there is one account (with more, each is removed
    /// from its settings).
    fn show_accounts_menu(&self) {
        self.accounts_section.remove_all();
        let accounts = self.store.accounts();
        let several = self.accounts.borrow().len() > 1;
        if several {
            for entry in self.entries() {
                let Some(key) = entry.driver.account_key() else { continue };
                let Some(account) = accounts.iter().find(|account| account.key() == key.as_str()) else { continue };
                let label = self.label_of(&key).text;
                let host = vox_core::talk_api::base_url(&account.server).ok().and_then(|url| url.host_str().map(str::to_string)).unwrap_or_default();
                // Translators: an account in the account menu: {name} is the person's name on it, {server} the
                // server's address, {label} the account's label.
                let words = if label.is_empty() { fill(tr("{name} on {server}"), &[("name", &account.display_name), ("server", &host)]) } else { fill(tr("{label}: {name} on {server}"), &[("label", &label), ("name", &account.display_name), ("server", &host)]) };
                self.accounts_section.append_item(&crate::menus::item(&words, "app.account-settings", Some(&key.as_str().to_variant())));
                // An account the server signed out: marked by the way back, under it, as its toast offers.
                if self.needs_sign_in.borrow().contains(&key) {
                    let label = if label.is_empty() { account.display_name.clone() } else { label };
                    // Translators: an item in the account menu, under an account the server signed out: signs in to
                    // it again. {label} is the account's label ("Work").
                    self.accounts_section.append_item(&crate::menus::item(&fill(tr("Sign In to {label} Again…"), &[("label", &label)]), "app.sign-in-again", Some(&key.as_str().to_variant())));
                }
            }
        }
        // Translators: the item that signs in to one more account beside those signed in.
        self.accounts_section.append(Some(tr("Add Account…")), Some("app.add-account"));
        self.leaving_section.remove_all();
        if !several {
            self.leaving_section.append(Some(tr("Sign Out…")), Some("app.sign-out"));
        }
        // Closing the window leaves the app running in the background, so quitting has a place of its own.
        self.leaving_section.append(Some(tr("Quit")), Some("app.quit"));
    }

    /// Read and Write As, in a federated pair's conversation menu: copy `key` shows the conversation from now on, in
    /// the list's row and here, and what is written there goes as its account (`AppStore::choose_copy`); kept for the
    /// next launch (`Settings::pairs`).
    pub fn read_as(self: &Rc<Self>, key: &ConversationKey) {
        if self.open_key().as_ref() == Some(key) {
            return;
        }
        let Some((origin, account)) = self.app.choose_copy(key) else { return };
        let mut settings = self.store.settings();
        settings.pairs.insert(origin, account.to_string());
        let _ = self.store.save_settings(&settings);
        self.render_list();
        self.open_conversation(&key.id());
    }

    /// The account a conversation was started as, kept for the next New Conversation (`accounts::starting_account`).
    pub fn remember_account(&self, key: &vox_core::store::AccountKey) {
        let mut settings = self.store.settings();
        if settings.last_account != key.as_str() {
            settings.last_account = key.to_string();
            let _ = self.store.save_settings(&settings);
        }
    }

    /// Sign Out, from the account's menu or Preferences: asks first, as it cannot be undone (DESIGN.md, "Sign-in and
    /// preferences"). Cancel is the default.
    fn sign_out(self: &Rc<Self>) {
        if self.session().is_none() {
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some(tr("Sign Out?")),
            // Translators: the dialog before signing out. An app password is the password Nextcloud made for this app
            // alone.
            Some(tr("The app password Vox Nubis signed in with is revoked on the server, and the messages, drafts and unsent messages kept on this computer are removed. You can sign in again at any time.")),
        );
        dialog.add_responses(&[("cancel", tr("Cancel")), ("sign-out", tr("Sign Out"))]);
        dialog.set_response_appearance("sign-out", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        dialog.connect_response(Some("sign-out"), glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.sign_out_now()
        ));
        // Over Preferences when it is open, else over the window.
        let parent = crate::preferences::open_window().map(|preferences| preferences.upcast::<gtk::Widget>()).unwrap_or_else(|| self.window.clone().upcast());
        dialog.present(Some(&parent));
    }

    fn sign_out_now(self: &Rc<Self>) {
        let account = self.session().map(|session| session.account.key());
        if self.driver().sign_out().is_none() {
            return;
        }
        // Preferences showed the account that is gone.
        crate::preferences::close();
        while let Some(dialog) = self.window.visible_dialog() {
            if !dialog.close() {
                break;
            }
        }
        let open = self.state.borrow_mut().open.take();
        if let Some((_, view)) = open {
            view.close();
        }
        // The driver revokes the app password and forgets the credential; the files kept for the account go here.
        // What Go To learned is the device's: only the account's places go from it.
        if let Some(account) = &account {
            self.palette.forget_account(account);
        }
        self.reading_places.borrow_mut().clear();
        self.forget_kept_conversation();
        let _ = self.store.forget_account();
        self.render_list();
        self.content.set_child(Some(&empty_content()));
        self.stack.set_visible_child_name("sign-in");
        self.update_tray();
        crate::search_provider::signed_out();
    }

    fn new_conversation(self: &Rc<Self>) {
        crate::new_conversation::show(self);
    }

    fn show_about(&self) {
        fn debug_info() -> String {
            let video = match vox_linux::probe::probed() {
                Some(probe) => probe.summary(),
                None => "still being found out".to_string(),
            };
            let call = match crate::call_window::call_video() {
                lines if lines.is_empty() => "no call yet".to_string(),
                lines => lines,
            };
            let playable: Vec<String> = vox_linux::player::decoders().into_iter().map(|(name, found)| format!("{name}: {}", if found { "yes" } else { "missing" })).collect();
            let playable = playable.join(", ");
            format!(
                "{} {}\nGTK {}.{}.{}\n\nVideo (best path per codec and direction):\n{video}\n\nThe latest call's video (codecs negotiated):\n{call}\n\nPlaying videos and sound files (a decoder found):\n{playable}\n",
                product::NAME,
                product::version_line(),
                gtk::major_version(),
                gtk::minor_version(),
                gtk::micro_version()
            )
        }
        let about = adw::AboutDialog::builder()
            .application_name(product::NAME)
            .developer_name("Jakob Hviid")
            .version(product::version_shown())
            .website(env!("CARGO_PKG_REPOSITORY"))
            .issue_url(concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"))
            .license_type(gtk::License::MitX11)
            .comments(tr(product::NOTICE))
            .debug_info(debug_info())
            .debug_info_filename("vox-nubis-debug-info.txt")
            .build();
        // Its icon follows the style while it is open.
        crate::app_icon::show_in_about(&about);
        about.present(Some(&self.window));
    }

    /// A conversation as a change answered it (a setting): into the store, which tells the open views, because a
    /// change that posts no system message (the lobby's time, a password) leaves its last activity, and so the
    /// incremental list, as they were.
    pub fn apply_conversation(self: &Rc<Self>, conversation: Conversation) {
        // The list and the open views follow as the store tells them (`AccountEvent::ListUpdated`,
        // `ConversationEvent::Changed`).
        self.driver().answer(conversation);
    }

    /// The desktop's clock format changed: every time shown is drawn again in it.
    fn clock_format_changed(self: &Rc<Self>) {
        self.render_list();
        if let Some(view) = self.open_view() {
            view.redraw_times();
        }
        if let Some(chat) = self.call_chat() {
            chat.redraw_times();
        }
    }

    /// Puts a conversation's read marker at `marker` (Undo after Mark Unread from Here, once its view has closed), as
    /// an intent.
    pub fn move_read_marker(self: &Rc<Self>, token: &str, marker: i64) {
        self.intend(token, Gesture::Undo, |conversation| StoreAction::MoveReadMarker { conversation, to: marker });
    }

}

fn empty_content() -> gtk::Widget {
    // The app's own mark, and the way to begin, rather than a generic picture.
    let new = gtk::Button::builder().label(tr("New Conversation")).action_name("app.new-conversation").halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
    let page = adw::StatusPage::builder()
        .icon_name("dev.hviid.VoxNubis-symbolic")
        .title(tr("No Conversation Open"))
        .description(tr("Choose one from the list, or start a new one."))
        .child(&new)
        .build();
    // Its own header bar, as a conversation has: the window's minimize, maximize and close buttons are in it.
    with_bare_header(&page)
}

/// An account's status as its server told it: the status, its message, and whether the server has statuses.
type Told = (Option<vox_core::talk_api::user_status::StatusType>, Option<String>, bool);

/// The app's own styles: unread badges, mentions, message bubbles, and the presence dots' colours from the core's
/// palette (`vox_core::statuses::css`), the Mac's too.
pub fn load_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&format!("{}\n{}\n{}", include_str!("style.css"), vox_core::statuses::css(), vox_core::accounts::adwaita_css()));
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

/// How a missed call's notification is told (`missed_call`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum MissedCall {
    /// The call ended while it rang, or the server calls it missed.
    Over,
    /// It rang out, and the call goes on: Join joins it.
    GoesOn,
    /// It rang out, and the call has ended since: the same notification without Join, in its place, and quietly (low
    /// priority: no banner again). Not on KDE Plasma (`Window::draw_calls`).
    OverSince,
}

/// A call that rang here and was answered by no one: its notification becomes a missed call, saying who called and
/// when it rang ("Missed call from Bob", "At 14:05"). Not urgent: it does not stay on screen. One that rang out has
/// Join while its call goes on.
fn missed_call(app: &gtk::Application, token: &str, missed: &vox_core::store::calls::Missed, how: MissedCall) {
    crate::ring_notification::withdraw(app, token);
    let notification = gio::Notification::new(&missed.announcement.missed_title());
    notification.set_body(Some(&missed.announcement.missed_body(&util::clock(missed.rang_at))));
    let target = token.to_variant();
    match how {
        MissedCall::Over => notification.set_default_action_and_target_value("app.open-conversation", Some(&target)),
        MissedCall::GoesOn => {
            notification.set_default_action_and_target_value("app.open-missed-call", Some(&target));
            // Translators: the button of a missed call's notification that joins the call, as it goes on.
            notification.add_button_with_target_value(tr("Join"), "app.join-missed-call", Some(&target));
        }
        MissedCall::OverSince => {
            notification.set_default_action_and_target_value("app.open-conversation", Some(&target));
            notification.set_priority(gio::NotificationPriority::Low);
        }
    }
    app.send_notification(Some(&missed_call_id(token)), &notification);
}

/// A missed call's notification id on the desktop: one per conversation.
fn missed_call_id(token: &str) -> String {
    format!("missed-{token}")
}

/// How long the pointer rests over the list before rows waiting to move do (`Window::sort_rows`).
const POINTER_REST: Duration = Duration::from_secs(4);

/// A notification's id on the desktop, from its account and the server's id: two servers may give one id.
/// The desktop's words for a key ("Press <Control>F9" from GNOME) as a person reads one ("Ctrl+F9"): its last word
/// shown as GTK labels an accelerator, where it is one; the words as they are otherwise.
fn key_words(trigger: &str) -> String {
    let last = trigger.rsplit(' ').next().unwrap_or(trigger);
    match gtk::accelerator_parse(last) {
        Some((key, modifiers)) => gtk::accelerator_get_label(key, modifiers).to_string(),
        None => trigger.to_string(),
    }
}

fn notification_id(account: &str, id: i64) -> String {
    format!("notification-{account}-{id}")
}

/// The app's own type for a conversation's row being dragged to reorder the list.
const CONVERSATION_MIME: &str = "application/x-vox-nubis-conversation";

/// A section's title in the conversation list: neither selectable nor activated.
fn section_header(title: &str, name: &str) -> gtk::ListBoxRow {
    let label = section_label(title);
    let row = gtk::ListBoxRow::builder().child(&label).selectable(false).activatable(false).build();
    row.set_widget_name(name);
    row
}

/// A section's title, as the list's headings show it.
fn section_label(title: &str) -> gtk::Label {
    gtk::Label::builder().label(title).xalign(0.0).margin_start(10).margin_top(10).margin_bottom(4).css_classes(["caption-heading", "dim-label"]).build()
}

/// What a conversation's row shows, to redraw it only when that changed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowFace {
    name: String,
    /// The account's label, with more than one account (`vox_core::accounts::labels`).
    account: vox_core::accounts::AccountLabel,
    /// The last message, or the draft typed there (`vox_core::conversations::RowPreview`).
    preview: vox_core::conversations::RowPreview,
    time: String,
    /// The last message is a call's start, end or miss, marked with an icon before the preview.
    call_event: bool,
    /// The call mark: a call is on, or this client's call there is on hold (the call manager's).
    call: vox_core::calls::CallMark,
    favorite: bool,
    /// Archived, marked with an icon where a search shows it among the rest.
    archived: bool,
    unread: u32,
    mentioned: bool,
    /// The badge in the accent colour: a mention, or in the archive a one-to-one's message too, as those count
    /// there (`vox_core::conversations::needs_attention`).
    capsule: Option<vox_core::sidebar::Capsule>,
    /// The other person's status, in a one-to-one.
    status: Option<String>,
    notifications_off: bool,
    /// A change made here waits for the server to be reached again: a clock before the time (the waiting look).
    waiting: bool,
}

/// A row's or tile's call mark: a handset while a call is on, a pause while this client's call there is on hold.
fn show_call_mark(mark: &gtk::Image, call: vox_core::calls::CallMark) {
    use vox_core::calls::CallMark;
    mark.set_visible(call != CallMark::None);
    mark.set_icon_name(Some(if call == CallMark::OnHold { "media-playback-pause-symbolic" } else { "call-start-symbolic" }));
    mark.set_tooltip_text(call.words());
}

/// The marks a row shows beside its conversation: archived (where the list is not the archive) and waiting (a lobby).
#[derive(Clone, Copy)]
struct Marks {
    archived: bool,
    waiting: bool,
}

/// A conversation's row in the list (DESIGN.md, "The main window"): the avatar with the other person's status dot in
/// a one-to-one, the name (bold while unread) with a crossed-out bell after it while its notifications are off, a
/// call's icon, a favourite's star, the time, the last message and the unread badge. Kept across refreshes; [`ConversationRow::show`] changes what differs.
struct ConversationRow {
    row: gtk::ListBoxRow,
    avatar: adw::Avatar,
    status_dot: gtk::Box,
    name: gtk::Label,
    muted: gtk::Image,
    call: gtk::Image,
    star: gtk::Image,
    archived: gtk::Image,
    /// The waiting look: the clock a pending message has, before the time.
    waiting: gtk::Image,
    /// The account's label as a tinted pill, where it has a colour; else the label goes with the time.
    account: gtk::Label,
    time: gtk::Label,
    preview_icon: gtk::Image,
    /// "Draft:" in the accent colour, before a draft's text.
    draft_mark: gtk::Label,
    preview: gtk::Label,
    badge: gtk::Label,
    face: RefCell<Option<RowFace>>,
    /// The picture shown, by token and avatar version (and style): fetched again only when it changes.
    avatar_key: RefCell<String>,
}

impl ConversationRow {
    fn new(token: &str) -> Self {
        let avatar = adw::Avatar::new(40, None, true);
        let (avatar_overlay, status_dot) = util::avatar_with_status(&avatar);
        // The name takes the room it needs and no more, so the bell stays beside it; the spacer after them takes the rest.
        let name = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
        let muted = gtk::Image::builder().icon_name("notifications-disabled-symbolic").pixel_size(12).tooltip_text(vox_core::conversations::notifications_off_words()).css_classes(["dim-label"]).visible(false).build();
        // The call's tooltip is its mark's words (`show_call_mark`).
        let call = gtk::Image::builder().icon_name("call-start-symbolic").css_classes(["accent"]).visible(false).build();
        // Translators: tooltips of the marks on a conversation's row: a favourite, archived.
        let star = gtk::Image::builder().icon_name("starred-symbolic").pixel_size(12).tooltip_text(tr("Favorite")).css_classes(["dim-label"]).visible(false).build();
        let archived = gtk::Image::builder().icon_name("folder-symbolic").pixel_size(12).tooltip_text(tr("Archived")).css_classes(["dim-label"]).visible(false).build();
        let waiting = waiting_mark();
        let time = gtk::Label::builder().css_classes(["dim-label", "caption", "numeric"]).build();
        let account = util::account_pill();
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&name);
        top.append(&muted);
        top.append(&gtk::Box::builder().hexpand(true).build());
        top.append(&call);
        top.append(&star);
        top.append(&archived);
        top.append(&waiting);
        top.append(&account);
        top.append(&time);
        // A symbolic icon rather than an emoji before a call's events: the app's own marks draw without an emoji font.
        let preview_icon = gtk::Image::builder().icon_name("call-start-symbolic").pixel_size(12).css_classes(["dim-label"]).visible(false).build();
        // Translators: the mark before a conversation's typed and unsent message, in the list.
        let draft_mark = gtk::Label::builder().label(tr("Draft:")).css_classes(["accent"]).visible(false).build();
        let preview = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).hexpand(true).css_classes(["dim-label"]).build();
        let badge = gtk::Label::builder().css_classes(["unread-badge"]).valign(gtk::Align::Center).visible(false).build();
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let preview_line = gtk::Box::builder().spacing(4).css_classes(["row-preview"]).build();
        preview_line.append(&preview_icon);
        preview_line.append(&draft_mark);
        preview_line.append(&preview);
        bottom.append(&preview_line);
        bottom.append(&badge);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.append(&top);
        text.append(&bottom);
        let content = gtk::Box::builder().spacing(10).margin_top(6).margin_bottom(6).margin_start(4).margin_end(4).build();
        content.append(&avatar_overlay);
        content.append(&text);
        let row = gtk::ListBoxRow::builder().child(&content).build();
        row.set_widget_name(token);
        Self { row, avatar, status_dot, name, muted, call, star, archived, waiting, account, time, preview_icon, draft_mark, preview, badge, face: RefCell::new(None), avatar_key: RefCell::new(String::new()) }
    }

    /// Shows the conversation as it is now, changing only what differs from what the row shows. `list` holds its
    /// breakout rooms, whose unread messages that alert its badge counts (`vox_core::sidebar::row_unread`).
    fn show(&self, window: &Rc<Window>, key: &ConversationKey, list: &vox_core::conversations::ConversationList, conversation: &Conversation, own: &vox_core::store::identities::Own, marks: Marks) {
        let Marks { archived: archived_mark, waiting } = marks;
        let avatar_key = format!("{}:{}:{}", conversation.token, conversation.avatar_version, adw::StyleManager::default().is_dark());
        if *self.avatar_key.borrow() != avatar_key {
            self.avatar.set_text(Some(&conversation.display_name));
            window.load_conversation_avatar_in(&key.account, conversation, &self.avatar);
            // Nothing is fetched before the first connection (the cached list): asked again at the next show.
            if window.entry(&key.account).is_some_and(|entry| entry.driver.session().is_some()) {
                *self.avatar_key.borrow_mut() = avatar_key;
            }
        }
        let face = RowFace::of(window, key, list, conversation, own, archived_mark, waiting);
        if self.face.borrow().as_ref() == Some(&face) {
            return;
        }
        self.avatar.set_text(Some(&face.name));
        self.name.set_label(&face.name);
        // The name and the last message bold while unread, as other messengers mark what is new; normal weight once
        // read.
        if face.unread > 0 {
            self.name.add_css_class("heading");
            self.preview.add_css_class("unread-preview");
        } else {
            self.name.remove_css_class("heading");
            self.preview.remove_css_class("unread-preview");
        }
        self.muted.set_visible(face.notifications_off);
        show_call_mark(&self.call, face.call);
        self.star.set_visible(face.favorite);
        self.archived.set_visible(face.archived);
        self.waiting.set_visible(face.waiting);
        // The account's label beside the time: in the secondary colour with it ("Work · 12:57"), or a tinted pill
        // before it where the account has a colour.
        let pill = face.account.colour.filter(|_| !face.account.is_empty());
        util::show_account_pill(&self.account, pill.map(|colour| (face.account.text.as_str(), colour)));
        let plain = if pill.is_some() { "" } else { face.account.text.as_str() };
        self.time.set_label(&vox_core::accounts::label_and_time(plain, &face.time));
        self.preview.set_label(&face.preview.text);
        self.draft_mark.set_visible(face.preview.draft);
        self.preview_icon.set_visible(face.call_event && !face.preview.draft);
        util::show_capsule(&self.badge, face.capsule.as_ref(), face.unread, face.mentioned);
        util::show_status(&self.status_dot, face.status.as_deref());
        self.row.update_property(&[gtk::accessible::Property::Label(&face.label())]);
        *self.face.borrow_mut() = Some(face);
    }
}

impl RowFace {
    /// What a conversation's row (or tile) shows now. `list` holds its breakout rooms, whose unread messages that
    /// alert its badge counts (`vox_core::sidebar::row_unread`).
    fn of(window: &Rc<Window>, key: &ConversationKey, list: &vox_core::conversations::ConversationList, conversation: &Conversation, own: &vox_core::store::identities::Own, archived_mark: bool, waiting: bool) -> Self {
        let unread = vox_core::sidebar::row_unread(list, conversation);
        RowFace {
            name: conversation.display_name.clone(),
            account: window.label_of(&key.account),
            preview: vox_core::conversations::RowPreview::new(conversation, own, window.row_draft(key).as_ref()),
            time: util::short_time(conversation.last_activity),
            call_event: vox_core::conversations::last_message_is_call(conversation),
            call: window.app.calls().call_mark(key, conversation.has_call),
            favorite: conversation.is_favorite,
            archived: archived_mark,
            unread: unread.messages,
            mentioned: unread.mentioned,
            capsule: vox_core::sidebar::Capsule::of(conversation, unread),
            status: conversation.status.clone().filter(|_| conversation.kind == ConversationType::OneToOne),
            notifications_off: vox_core::conversations::notifications_off(conversation),
            waiting,
        }
    }

    /// The row as a screen reader reads it, in one line (DESIGN.md, "The main window").
    fn label(&self) -> String {
        let face = self;
        let presence = vox_core::statuses::dot(face.status.as_deref());
        let time = vox_core::accounts::spoken_time(&face.account.text, &face.time);
        let mut label = vox_core::conversations::row_label(&face.name, presence, &time, &face.preview.spoken(), face.unread, face.mentioned, face.call);
        if face.notifications_off {
            vox_core::labels::add_sentence(&mut label, vox_core::conversations::notifications_off_words());
        }
        if face.archived {
            // Translators: what a screen reader says at the end of an archived conversation's row.
            label.push_str(&format!(", {}", tr("archived")));
        }
        if face.waiting {
            vox_core::labels::add_sentence(&mut label, vox_core::conversations::waiting_words());
        }
        label
    }
}

/// The size of a favourite's picture in the grid.
const TILE_PICTURE: i32 = 56;

/// A row's or a tile's waiting look (`vox_core::conversations::waiting_words`): the clock a pending message has, dim,
/// hidden until a change made here waits for the server.
fn waiting_mark() -> gtk::Image {
    gtk::Image::builder()
        .icon_name("document-open-recent-symbolic")
        .pixel_size(12)
        .tooltip_text(vox_core::conversations::waiting_words())
        .css_classes(["dim-label"])
        .visible(false)
        .build()
}

/// A favourite in the grid (Show Favorites as a Grid; DESIGN.md, "The main window"): its round picture with the other
/// person's presence dot in a one-to-one and the unread capsule at its upper right, as the Mac's grid has them, and the
/// name under it, bold while unread, after a call's mark while a call is on. Read by a screen reader as its row is.
/// Kept across refreshes; [`FavoriteTile::show`] changes what differs.
struct FavoriteTile {
    child: gtk::FlowBoxChild,
    avatar: adw::Avatar,
    status_dot: gtk::Box,
    badge: gtk::Label,
    call: gtk::Image,
    /// The waiting look, before the name.
    waiting: gtk::Image,
    name: gtk::Label,
    /// The account's label under the name, with more than one account: a pill with a colour, else dim text.
    account: gtk::Label,
    face: RefCell<Option<RowFace>>,
    avatar_key: RefCell<String>,
}

impl FavoriteTile {
    fn new(token: &str) -> Self {
        let avatar = adw::Avatar::new(TILE_PICTURE, None, true);
        let (picture, status_dot) = util::avatar_with_status(&avatar);
        picture.set_halign(gtk::Align::Center);
        let badge = gtk::Label::builder().css_classes(["unread-badge"]).halign(gtk::Align::End).valign(gtk::Align::Start).can_target(false).visible(false).build();
        picture.add_overlay(&badge);
        let call = gtk::Image::builder().icon_name("call-start-symbolic").pixel_size(12).css_classes(["accent"]).visible(false).build();
        // As narrow as the tile is: the name ellipsizes rather than widen it.
        let name = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(1).hexpand(true).css_classes(["caption"]).build();
        let waiting = waiting_mark();
        let name_line = gtk::Box::builder().spacing(3).build();
        name_line.append(&call);
        name_line.append(&waiting);
        name_line.append(&name);
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
        content.append(&picture);
        content.append(&name_line);
        let account = util::account_pill();
        account.set_halign(gtk::Align::Center);
        // A label is 12 characters at most unless one chose a longer one (`vox_core::accounts::shorten`).
        account.set_ellipsize(gtk::pango::EllipsizeMode::End);
        account.set_max_width_chars(12);
        content.append(&account);
        let child = gtk::FlowBoxChild::builder().child(&content).build();
        child.set_widget_name(token);
        Self { child, avatar, status_dot, badge, call, waiting, name, account, face: RefCell::new(None), avatar_key: RefCell::new(String::new()) }
    }

    /// Shows the conversation as it is now, changing only what differs, as a row does.
    fn show(&self, window: &Rc<Window>, key: &ConversationKey, list: &vox_core::conversations::ConversationList, conversation: &Conversation, own: &vox_core::store::identities::Own, waiting: bool) {
        let avatar_key = format!("{}:{}:{}", conversation.token, conversation.avatar_version, adw::StyleManager::default().is_dark());
        if *self.avatar_key.borrow() != avatar_key {
            self.avatar.set_text(Some(&conversation.display_name));
            window.load_conversation_avatar_in(&key.account, conversation, &self.avatar);
            // Nothing is fetched before the first connection (the cached list): asked again at the next show.
            if window.entry(&key.account).is_some_and(|entry| entry.driver.session().is_some()) {
                *self.avatar_key.borrow_mut() = avatar_key;
            }
        }
        let face = RowFace::of(window, key, list, conversation, own, false, waiting);
        if self.face.borrow().as_ref() == Some(&face) {
            return;
        }
        self.avatar.set_text(Some(&face.name));
        self.name.set_label(&face.name);
        self.name.set_tooltip_text(Some(&face.name));
        // `.caption` sets the weight back to regular, so unread swaps it for `.caption-heading`.
        let unread = face.unread > 0;
        self.name.set_css_classes(if unread { &["caption-heading"] } else { &["caption"] });
        show_call_mark(&self.call, face.call);
        self.waiting.set_visible(face.waiting);
        util::show_capsule(&self.badge, face.capsule.as_ref(), face.unread, face.mentioned);
        util::show_status(&self.status_dot, face.status.as_deref());
        match face.account.colour.filter(|_| !face.account.is_empty()) {
            Some(colour) => util::show_account_pill(&self.account, Some((face.account.text.as_str(), colour))),
            None => {
                self.account.set_label(&face.account.text);
                self.account.set_css_classes(&["caption", "dim-label"]);
                self.account.set_visible(!face.account.is_empty());
            }
        }
        self.child.update_property(&[gtk::accessible::Property::Label(&face.label())]);
        *self.face.borrow_mut() = Some(face);
    }
}

/// A page with a header bar of its own and no title (GNOME's welcome pages): something to move the window by, and its
/// close button, where the page has no other bar.
fn with_bare_header(page: &impl IsA<gtk::Widget>) -> gtk::Widget {
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    view.set_content(Some(page));
    view.upcast()
}
