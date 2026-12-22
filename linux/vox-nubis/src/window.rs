//! The main window (DESIGN.md, "The main window"): sign-in, or the conversations beside the open one.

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
use vox_core::calls::{Buttons, CallControls, Generation, LeaveFailure, Start};
use vox_core::conversations::{ConversationList, SortOrder};
use vox_core::product;
use vox_core::talk_api::capabilities::{Capabilities, TalkCapabilities};
use vox_core::talk_api::conversations::{Conversation, ConversationType};
use vox_core::talk_api::{Client, Credentials};
use vox_linux::store::Store;

/// A signed-in account, ready to use.
#[derive(Clone)]
pub struct Session {
    pub account: Account,
    pub client: Client,
    pub capabilities: Capabilities,
}

impl Session {
    pub fn talk(&self) -> TalkCapabilities {
        self.capabilities.talk.clone().expect("checked at sign-in")
    }
}

pub fn user_agent() -> String {
    product::user_agent("Linux")
}

struct State {
    session: Option<Session>,
    list: ConversationList,
    open: Option<(String, Rc<ConversationView>)>,
    avatars: HashMap<String, gtk::gdk::Texture>,
    /// The account's notifications, which alert on the desktop and are withdrawn from it when they go from the
    /// server (`vox_core::notifications`).
    inbox: vox_core::notifications::Inbox,
    /// A fetch of the notifications is on its way; `notifications_again` asks for another once it is back.
    fetching_notifications: bool,
    notifications_again: bool,
    /// Conversations known to have a call, so a call is announced once.
    calls: HashMap<String, bool>,
    filter: String,
    refreshing: bool,
    /// A refresh was asked for while one was on its way (which may have left before a change): it runs once that
    /// one is back.
    refresh_again: bool,
    /// Lists asked for so far: a change made here notes the count, and a list asked for no later does not undo it.
    lists_requested: u64,
    /// Conversations as changes made here left them (the server's answer), by token, with `lists_requested` then.
    changed_here: HashMap<String, (u64, Conversation)>,
    /// Conversations left or deleted here, by token, with `lists_requested` then: a list asked for no later does not
    /// bring them back.
    gone_here: HashMap<String, u64>,
    show_archived: bool,
    /// The account's status as last fetched: do not disturb silences the sounds that respect it.
    own_status: Option<vox_core::talk_api::user_status::StatusType>,
    /// The account's status asked for so far, a change of it counting as one: only the latest answer is shown, so a
    /// status fetched before the person changed it does not put the old one back.
    status_asked: u64,
    /// The capabilities asked for so far: only the latest answer is kept, so capabilities fetched before a setting
    /// changed (Preferences) do not put the old setting back.
    capabilities_asked: u64,
    /// The newest message the open view marked read, by token: a list fetched before the mark landed shows it read
    /// all the same, so its badge does not come back for messages already read (or one's own).
    read_marks: HashMap<String, ReadMark>,
    /// The newest message a conversation's view had that the list did not (`timeline_newest`): Talk keeps some out of
    /// the list's last message (an unpin's notice), so a fetched list would put the row back; kept until the list has
    /// something newer.
    followed: HashMap<String, vox_core::talk_api::chat::Message>,
}

pub struct Window {
    pub window: adw::ApplicationWindow,
    stack: gtk::Stack,
    split: adw::NavigationSplitView,
    list_box: gtk::ListBox,
    /// Each listed conversation's row, kept while the conversation is in the list: a refresh changes what differs in
    /// place, so the keyboard's focus, a screen reader's place and an open menu stay (`render_list`).
    rows: RefCell<HashMap<String, Rc<ConversationRow>>>,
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
    /// "No Conversations Found", while a search matches no name.
    no_match_row: gtk::ListBoxRow,
    /// "Search messages for ...", under the list while its search filters names.
    search_row: FooterRow,
    /// The sidebar header's title: the app's name.
    sidebar_title: adw::WindowTitle,
    /// The sidebar's pages: the conversations, and the archived ones pushed over them (`show_archive`). The list
    /// itself, in `list_scroller`, moves into the page shown.
    sidebar_pages: adw::NavigationView,
    list_scroller: gtk::ScrolledWindow,
    /// The main page's column (the search bar, then the list) and the archive page's place for the list, with its
    /// empty state.
    main_column: gtk::Box,
    archive_stack: gtk::Stack,
    archive_holder: gtk::Box,
    /// Says that the network is down or the server cannot be reached, at the top of the sidebar, until it answers
    /// again (`show_connection`).
    connection_banner: adw::Banner,
    /// The same under the open conversation's header, shown while the split view is collapsed and the sidebar out of
    /// sight.
    view_banner: RefCell<Option<adw::Banner>>,
    /// The network is down, as the network monitor says.
    network_down: Cell<bool>,
    /// Why the server's last answer failed, while it does: `None` once it answers again.
    server_trouble: RefCell<Option<&'static str>>,
    /// Connecting at start failed this many times in a row: the next try waits longer. Each try has its number,
    /// so a try made sooner (the network came back, Retry) ends the one waiting.
    connect_failures: Cell<u32>,
    connect_try: Cell<u64>,
    /// The way to the archived conversations, at the list's foot, with a badge for what in them needs the person.
    archived_row: FooterRow,
    content: adw::NavigationPage,
    account_avatar: adw::Avatar,
    /// The account at the sidebar's foot: its name, and its status with the status message.
    account_name: gtk::Label,
    account_status: gtk::Label,
    /// Who is signed in, at the top of the account's menu: their name alone, with one account.
    account_card_name: gtk::Label,
    /// The conversation list's search, hidden until asked for.
    search_bar: gtk::SearchBar,
    search_entry: gtk::SearchEntry,
    toasts: adw::ToastOverlay,
    pub store: Store,
    state: RefCell<State>,
    /// This client's call, as the controls show it (`vox_core::calls`): one at a time, whichever view started it.
    controls: RefCell<CallControls>,
    /// The call's window: the current call's, or the last one's while it says how it ended or why it failed.
    call: RefCell<Option<Rc<crate::call_window::CallWindow>>>,
    /// The call sessions of leaves the server has not confirmed, by generation, to tell it again.
    leaves: RefCell<HashMap<Generation, Client>>,
    /// Moves calls when breakout rooms open and close, read off the list (`crate::breakout_rooms::follow`).
    pub breakout: RefCell<vox_core::breakout::Follower>,
    /// The conversation that was open when the window was closed into the background: its view closes with the
    /// window, so nothing waits on its messages or its typing for a window nobody sees, and opens again with it.
    suspended: RefCell<Option<String>>,
}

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
        let this = Rc::new(Window {
            window: window.clone(),
            stack,
            split,
            list_box,
            content,
            account_avatar: adw::Avatar::new(32, None, true),
            account_name: gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build(),
            account_status: gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).use_markup(true).css_classes(["caption", "dim-label"]).build(),
            account_card_name: gtk::Label::builder().xalign(0.0).css_classes(["heading"]).build(),
            search_bar: gtk::SearchBar::new(),
            search_entry: gtk::SearchEntry::builder().placeholder_text("Search conversations").hexpand(true).build(),
            toasts,
            store,
            controls: RefCell::new(CallControls::default()),
            call: RefCell::new(None),
            leaves: RefCell::new(HashMap::new()),
            breakout: RefCell::new(Default::default()),
            suspended: RefCell::new(None),
            state: RefCell::new(State { session: None, list: ConversationList::default(), open: None, avatars: HashMap::new(), inbox: Default::default(), fetching_notifications: false, notifications_again: false, calls: HashMap::new(), filter: String::new(), refreshing: false, refresh_again: false, lists_requested: 0, changed_here: HashMap::new(), gone_here: HashMap::new(), show_archived: false, own_status: None, status_asked: 0, capabilities_asked: 0, read_marks: HashMap::new(), followed: HashMap::new() }),
            rows: RefCell::new(HashMap::new()),
            positions: Rc::new(RefCell::new(HashMap::new())),
            wanted_positions: RefCell::new(HashMap::new()),
            shown_order: RefCell::new(Vec::new()),
            syncing_selection: Cell::new(false),
            pointer_in_list: Cell::new(false),
            pointer_moved: Cell::new(std::time::Instant::now()),
            sort_pending: Cell::new(false),
            no_match_row: no_match_row(),
            sidebar_title: adw::WindowTitle::new(product::NAME, ""),
            sidebar_pages: adw::NavigationView::new(),
            list_scroller: gtk::ScrolledWindow::builder().vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build(),
            main_column: gtk::Box::new(gtk::Orientation::Vertical, 0),
            archive_stack: gtk::Stack::new(),
            archive_holder: gtk::Box::new(gtk::Orientation::Vertical, 0),
            connection_banner: adw::Banner::builder().button_label("Retry").build(),
            view_banner: RefCell::new(None),
            network_down: Cell::new(false),
            server_trouble: RefCell::new(None),
            connect_failures: Cell::new(0),
            connect_try: Cell::new(0),
            favorites_header: section_header("Favorites", "vox:header:favorites"),
            conversations_header: section_header("Conversations", "vox:header:conversations"),
            search_row: footer_row("vox:search-messages", "system-search-symbolic", false),
            archived_row: {
                let row = footer_row("vox:archived", "folder-symbolic", false);
                row.label.set_label("Archived");
                row
            },
        });
        this.build();
        this.add_actions(app);
        // Times follow the desktop's clock format, redrawn where they show when it changes.
        let weak = Rc::downgrade(&this);
        util::follow_clock_format(move || {
            if let Some(this) = weak.upgrade() {
                this.clock_format_changed();
            }
        });
        // Pictures are fetched for the style (Talk draws generated avatars light or dark): again when it changes.
        adw::StyleManager::default().connect_dark_notify(glib::clone!(
            #[weak]
            this,
            move |_| {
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
        // The banner says at once when the network goes, and connecting is tried again when it comes back.
        let monitor = gio::NetworkMonitor::default();
        this.network_down.set(!monitor.is_network_available());
        this.show_connection();
        let weak = Rc::downgrade(&this);
        monitor.connect_network_changed(move |_, available| {
            if let Some(this) = weak.upgrade() {
                this.network_changed(available);
            }
        });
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
        // Quitting leaves the call, so nobody is left waiting on a participant who is gone: a moment for the server to
        // hear it, and no longer.
        app.connect_shutdown(glib::clone!(
            #[weak(rename_to = this)]
            this,
            move |_| {
                let Some(leave) = this.hang_up_for_quit() else { return };
                tasks::runtime().block_on(async move {
                    let _ = tokio::time::timeout(Duration::from_millis(1500), leave).await;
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
        // The sidebar: its header with Search at its start, Sort and New Conversation at its end, the list, and the
        // account at its foot.
        let header = adw::HeaderBar::new();
        let new_button = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text("New Conversation").action_name("app.new-conversation").build();
        header.pack_end(&new_button);
        let search_button = gtk::ToggleButton::builder().icon_name("system-search-symbolic").tooltip_text("Search Conversations").build();
        search_button.bind_property("active", &self.search_bar, "search-mode-enabled").bidirectional().sync_create().build();
        header.pack_start(&search_button);
        header.set_title_widget(Some(&self.sidebar_title));
        let sort = gio::Menu::new();
        for (label, order) in [("Latest Activity", SortOrder::LatestActivity), ("Oldest Activity", SortOrder::OldestActivity), ("Name", SortOrder::Name), ("Unread First", SortOrder::UnreadFirst), ("Manual (Drag to Order)", SortOrder::Manual)] {
            sort.append(Some(label), Some(&format!("app.sort-order::{}", order.key())));
        }
        let sort_menu = gio::Menu::new();
        sort_menu.append_section(Some("Sort Conversations"), &sort);
        header.pack_end(&gtk::MenuButton::builder().icon_name("view-sort-descending-symbolic").menu_model(&sort_menu).tooltip_text("Sort Conversations").build());

        self.search_bar.set_child(Some(&self.search_entry));
        self.search_bar.connect_entry(&self.search_entry);
        self.search_entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |entry| {
                this.state.borrow_mut().filter = entry.text().to_lowercase();
                this.render_list();
            }
        ));
        // Closed, the search filters no more.
        self.search_bar.connect_search_mode_enabled_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |bar| {
                if !bar.is_search_mode() {
                    this.search_entry.set_text("");
                }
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
        scrolled.set_child(Some(&self.list_box));
        let sidebar_box = self.main_column.clone();
        sidebar_box.append(&self.search_bar);
        sidebar_box.append(&scrolled);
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
        sidebar_view.add_bottom_bar(&self.account_foot());
        // The archive is a page of its own over the conversations (the HIG's sub-list): "Archived" with the back
        // button (Escape and Alt+Left go back too), no sort, and an empty state.
        self.sidebar_pages.add(&adw::NavigationPage::with_tag(&sidebar_view, "Conversations", "conversations"));
        let archive_header = adw::HeaderBar::new();
        archive_header.set_title_widget(Some(&adw::WindowTitle::new("Archived", "")));
        let empty_archive = adw::StatusPage::builder()
            .icon_name("folder-symbolic")
            .title("No Archived Conversations")
            .description("Archive a conversation from its menu to tidy the list. Whether one comes back when someone writes is set in Preferences, General.")
            .css_classes(["compact"])
            .build();
        self.archive_holder.set_vexpand(true);
        self.archive_stack.add_named(&self.archive_holder, Some("list"));
        self.archive_stack.add_named(&empty_archive, Some("empty"));
        let archive_view = adw::ToolbarView::new();
        archive_view.add_top_bar(&archive_header);
        archive_view.set_content(Some(&self.archive_stack));
        let archive_page = adw::NavigationPage::with_tag(&archive_view, "Archived", "archived");
        self.sidebar_pages.connect_popped(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, page| {
                if page.tag().as_deref() == Some("archived") {
                    this.archive_left();
                }
            }
        ));
        self.sidebar_pages.add(&archive_page);
        self.split.set_sidebar(Some(&adw::NavigationPage::new(&self.sidebar_pages, "Conversations")));
        self.split.set_content(Some(&self.content));
        // The selection is the open conversation's row: GTK moves it with the keyboard's focus, and it is put back,
        // so browsing the list leaves the highlight where the conversation is (`sync_selection`).
        self.list_box.connect_row_selected(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.sync_selection()
        ));
        // Collapsed to one page at a time, the list shows no selected row (the HIG's sidebars); widened, the open
        // conversation's row is selected again. The banner under the conversation's header shows only then.
        self.split.connect_collapsed_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |split| {
                this.list_box.set_selection_mode(if split.is_collapsed() { gtk::SelectionMode::None } else { gtk::SelectionMode::Single });
                this.sync_selection();
                this.show_connection();
            }
        ));

        self.list_box.connect_row_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, row| {
                let token = row.widget_name().to_string();
                if token == "vox:search-messages" {
                    let term = this.search_entry.text().to_string();
                    crate::search::show(&this, &term);
                    return;
                }
                if token == "vox:archived" {
                    this.show_archive();
                    return;
                }
                this.open_conversation(&token);
            }
        ));

        self.stack.add_named(&self.sign_in_page(), Some("sign-in"));
        self.stack.add_named(&self.split, Some("main"));
        let loading = adw::StatusPage::builder().title("Connecting").child(&adw::Spinner::new()).build();
        self.stack.add_named(&with_bare_header(&loading), Some("loading"));
        self.toasts.set_child(Some(&self.stack));
        self.window.set_content(Some(&self.toasts));

        let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 640sp").expect("a valid condition"));
        breakpoint.add_setter(&self.split, "collapsed", Some(&true.to_value()));
        self.window.add_breakpoint(breakpoint);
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
        let status = gio::SimpleAction::new_stateful("status", Some(glib::VariantTy::STRING), &"online".to_variant());
        status.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |action, parameter| {
                let Some(value) = parameter.and_then(|value| value.get::<String>()) else { return };
                let Some(session) = this.session() else { return };
                action.set_state(&value.to_variant());
                use vox_core::talk_api::user_status::StatusType;
                let status = match value.as_str() {
                    "away" => StatusType::Away,
                    "busy" => StatusType::Busy,
                    "dnd" => StatusType::Dnd,
                    "invisible" => StatusType::Invisible,
                    _ => StatusType::Online,
                };
                // A status already on its way was asked for before this change.
                this.state.borrow_mut().status_asked += 1;
                let client = session.client.clone();
                tasks::run(async move { client.set_status(status).await.map(|_| ()) }, glib::clone!(
                    #[weak]
                    this,
                    move |result| {
                        if let Err(error) = result {
                            this.toast(&error.to_string());
                        }
                        // The foot, the menu and the top bar icon show the server's status at once (put back
                        // where it refused).
                        this.refresh_own_status();
                    }
                ));
            }
        ));
        app.add_action(&status);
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
        // Notifications open their conversation.
        let open = gio::SimpleAction::new("open-conversation", Some(glib::VariantTy::STRING));
        open.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, parameter| {
                if let Some(token) = parameter.and_then(|value| value.get::<String>()) {
                    this.window.present();
                    this.open_conversation(&token);
                }
            }
        ));
        app.add_action(&open);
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
        let search_all = gio::SimpleAction::new("search-all", None);
        search_all.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| crate::search::show(&this, "")
        ));
        app.add_action(&search_all);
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
        let search = gio::SimpleAction::new("search-conversations", None);
        search.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.toggle_search()
        ));
        app.add_action(&search);
    }

    /// Starts or joins the conversation's call, or brings its window forward when this client is in it already.
    /// A call this client is in elsewhere is hung up first: one call at a time. How it is entered (`entry`) says
    /// whether the sheet before joining comes first (`vox_core::call_basics::shows_sheet`).
    pub fn start_call(self: &Rc<Self>, session: Session, conversation: Conversation, video: bool, entry: vox_core::call_basics::Entry) {
        let token = conversation.token.clone();
        let _ = crate::sounds::stop_ringing(&token);
        if let Some(app) = self.window.application() {
            app.withdraw_notification(&format!("call-{token}"));
        }
        let sheet = vox_core::call_basics::shows_sheet(entry, crate::call_window::needs_consent(&session, &conversation));
        let start = self.controls.borrow_mut().start(&token, sheet);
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
        self.refresh_call_buttons();
    }

    /// Joins a conversation's call by its token (an incoming call's Join, or Join with Video; the call bar's Join):
    /// opens the conversation and joins.
    /// With the window closed into the background, the call's window opens alone, as answering a phone shows the
    /// call rather than the app.
    pub fn join_call(self: &Rc<Self>, token: &str, video: bool, entry: vox_core::call_basics::Entry) {
        let shown = self.window.is_visible();
        let (Some(session), Some(conversation)) = (self.session(), self.state.borrow().list.get(token).cloned()) else {
            self.window.present();
            self.toast("The call's conversation is not in the list");
            return;
        };
        if shown {
            self.window.present();
            self.open_conversation(token);
        }
        self.start_call(session, conversation, video, entry);
    }

    /// Brings the call's window forward (the top bar icon's Show Call).
    pub fn show_call(&self) {
        let window = self.call.borrow().clone();
        match window {
            Some(window) => window.present(),
            None => self.window.present(),
        }
    }

    /// Leaves this client's call (the top bar icon's Leave Call).
    pub fn leave_call(self: &Rc<Self>) {
        let generation = self.controls.borrow().current().map(|(_, generation, _)| generation);
        if let Some(generation) = generation {
            self.hang_up(generation);
        }
    }

    /// Dismisses an incoming call (its notification's or its dialog's Dismiss): that call stops ringing and its
    /// notification goes; other calls ring on.
    pub fn dismiss_call(&self, token: &str) {
        let _ = crate::sounds::stop_ringing(token);
        if let Some(app) = self.window.application() {
            app.withdraw_notification(&format!("call-{token}"));
        }
    }

    /// Hangs up the call of `generation` (its window's Hang Up or close button, Ctrl+W): over here at once, the
    /// media stopped and the window closed, then the server is told. Hanging up a call that is no longer the
    /// current one (it ended, or another replaced it) only closes its window.
    pub fn hang_up(self: &Rc<Self>, generation: Generation) {
        let phase = self.controls.borrow_mut().hang_up(generation);
        let window = self.call.borrow().clone().filter(|window| window.generation() == generation);
        if let Some(window) = window {
            self.call.borrow_mut().take();
            self.tear_down(&window, phase.is_some_and(|phase| phase.tells_server()));
        }
        self.refresh_call_buttons();
    }

    /// Hangs up whatever call this client has in `token` (the conversation header's Leave).
    pub fn hang_up_in(self: &Rc<Self>, token: &str) {
        let generation = self.controls.borrow().current().filter(|(current, _, _)| *current == token).map(|(_, generation, _)| generation);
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
        let phase = self.controls.borrow_mut().hang_up(generation);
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
        self.controls.borrow_mut().leaving(generation, &token, call.over_hpb());
        self.leaves.borrow_mut().insert(generation, client.clone());
        tasks::run(async move {
            let ended = match tokio::time::timeout(LEAVE_DEADLINE, client.leave_call(&token, true)).await {
                Ok(Ok(())) => Ok(()),
                Ok(Err(error)) => Err(error.to_string()),
                Err(_) => Err(format!("no answer within {} seconds", LEAVE_DEADLINE.as_secs())),
            };
            // Ended or not, this client leaves: the call's own leave closes its connections and its session.
            let left = if ended.is_ok() { Ok(()) } else { leave_outcome(tokio::time::timeout(LEAVE_DEADLINE, client.leave_call(&token, false)).await) };
            call.leave(false);
            drop(call);
            (ended, left)
        }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |(ended, left): (Result<(), String>, Result<(), LeaveFailure>)| {
                if let Err(error) = ended {
                    // The words are plain; the request's error, with its address, goes to the log.
                    glib::g_warning!("vox-nubis", "ending the call for everyone: {error}");
                    this.toast("The call could not be ended for everyone. You left it; it goes on for the others.");
                }
                this.leave_answered(generation, left);
            }
        ));
    }

    /// Stops a call window's media and closes it; with `tells_server`, the server hears that this client left.
    fn tear_down(self: &Rc<Self>, window: &Rc<crate::call_window::CallWindow>, tells_server: bool) {
        let leaving = window.tear_down();
        window.close_window();
        if let (true, Some((call, client))) = (tells_server, leaving) {
            self.leave_on_server(window.generation(), window.token().to_string(), call, client);
        }
    }

    /// On Quit: the call hung up, and its leave, for the shutdown to wait on briefly.
    fn hang_up_for_quit(self: &Rc<Self>) -> Option<impl std::future::Future<Output = ()>> {
        let (_, generation, phase) = self.controls.borrow().current().map(|(token, generation, phase)| (token.to_string(), generation, phase))?;
        self.controls.borrow_mut().hang_up(generation);
        let window = self.call.borrow_mut().take()?;
        let (call, client) = window.tear_down()?;
        let token = window.token().to_string();
        if !phase.tells_server() {
            return None;
        }
        call.leave(false);
        Some(async move {
            let _ = client.leave_call(&token, false).await;
            drop(call);
        })
    }

    /// The person chose to join in the sheet before joining: joining the call of `generation` goes on, unless it was
    /// hung up.
    pub fn call_ready(self: &Rc<Self>, generation: Generation) -> bool {
        let current = self.controls.borrow_mut().ready(generation);
        self.refresh_call_buttons();
        current
    }

    /// The join of `generation` came through with `call`. False when the person hung up or moved on meanwhile:
    /// the call that arrived is left at once, rather than stay in it unseen.
    pub fn call_joined(self: &Rc<Self>, generation: Generation, token: &str, call: Arc<vox_call::call::Call>, client: Client) -> bool {
        let current = self.controls.borrow_mut().joined(generation);
        if current {
            self.refresh_call_buttons();
        } else {
            self.leave_on_server(generation, token.to_string(), call, client);
        }
        current
    }

    /// Joining the call of `generation` failed (the window says why).
    pub fn call_failed(self: &Rc<Self>, generation: Generation) {
        if self.controls.borrow_mut().failed(generation) {
            self.refresh_call_buttons();
        }
    }

    /// The call of `generation` ended without this client leaving: everyone else left, a moderator ended it for
    /// everyone, or the signaling was lost.
    pub fn call_ended(self: &Rc<Self>, generation: Generation) {
        if self.controls.borrow_mut().ended(generation) {
            self.refresh_call_buttons();
        }
    }

    /// Tells the server this client left the call, within a deadline. The call's own session (`client`) is kept
    /// until the server confirms, so an unconfirmed leave can be told again at the next refresh.
    fn leave_on_server(self: &Rc<Self>, generation: Generation, token: String, call: Arc<vox_call::call::Call>, client: Client) {
        self.controls.borrow_mut().leaving(generation, &token, call.over_hpb());
        self.leaves.borrow_mut().insert(generation, client.clone());
        // The call leaves on its own as well (closing its connections and its session); this confirms it with a
        // deadline even when the call's task is busy.
        call.leave(false);
        tasks::run(async move {
            let answer = tokio::time::timeout(LEAVE_DEADLINE, client.leave_call(&token, false)).await;
            drop(call);
            leave_outcome(answer)
        }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |outcome| this.leave_answered(generation, outcome)
        ));
    }

    fn leave_answered(self: &Rc<Self>, generation: Generation, outcome: Result<(), LeaveFailure>) {
        match outcome {
            Ok(()) => {
                self.controls.borrow_mut().left(generation);
                self.leaves.borrow_mut().remove(&generation);
            }
            Err(failure) => {
                // Told at most once, and not at all where the HPB takes the session out itself
                // (`CallControls::leave_failed`); tried again at each refresh while the call is on.
                let notice = self.controls.borrow_mut().leave_failed(generation, failure);
                if let Some(notice) = notice {
                    self.toast(notice);
                }
            }
        }
        // The conversation's call as the server has it now (over when this client was the last in it, or ended for
        // everyone), at once rather than at the list's next refresh: the header, the call bar and the row follow it,
        // and the call bar's count of those still in it no longer includes this client.
        if let Some(view) = self.open_view() {
            view.recount_call();
        }
        self.refresh();
    }

    /// A list asked for after the call came up that says its conversation has no call: the call is over here too,
    /// whether or not the signaling said so (the internal signaling does not tell a call ended for everyone).
    fn check_call_against(self: &Rc<Self>, list: u64) {
        let over = {
            let state = self.state.borrow();
            self.controls.borrow_mut().list_answered(list, |token| state.list.get(token).map(|conversation| conversation.has_call))
        };
        let Some(generation) = over else { return };
        let window = self.call.borrow().clone().filter(|window| window.generation() == generation);
        if let Some(window) = window {
            window.ended("The call has ended");
        }
        self.refresh_call_buttons();
    }

    /// At each refresh of the list: unconfirmed leaves are told again where the call is still on, and forgotten
    /// where it is over.
    fn reconcile_leaves(self: &Rc<Self>) {
        let outcome = {
            let state = self.state.borrow();
            self.controls.borrow_mut().reconcile(|token| state.list.get(token).map(|conversation| conversation.has_call))
        };
        for generation in outcome.settled {
            self.leaves.borrow_mut().remove(&generation);
        }
        for generation in outcome.retry {
            let token = self.controls.borrow().pending_leaves().into_iter().find(|(pending, _)| *pending == generation).map(|(_, token)| token.to_string());
            let (Some(token), Some(client)) = (token, self.leaves.borrow().get(&generation).cloned()) else { continue };
            tasks::run(async move {
                let answer = tokio::time::timeout(LEAVE_DEADLINE, client.leave_call(&token, false)).await;
                let outcome = leave_outcome(answer);
                if outcome.is_ok() {
                    let _ = tokio::time::timeout(LEAVE_DEADLINE, client.leave_conversation(&token)).await;
                }
                outcome
            }, glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |outcome| this.leave_answered(generation, outcome)
            ));
        }
    }

    /// Redraws the open conversation's call buttons from the call's state.
    fn refresh_call_buttons(&self) {
        if let Some(view) = self.open_view() {
            view.update_call_buttons();
        }
        self.update_tray();
    }

    /// What a conversation's call buttons show.
    pub fn call_buttons(&self, token: &str, has_call: bool, can_start: bool) -> Buttons {
        self.controls.borrow().buttons(token, has_call, can_start)
    }

    /// Whether this client is in the conversation's call, or joining it.
    pub fn in_call(&self, token: &str) -> bool {
        self.controls.borrow().in_call(token)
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
        self.controls.borrow().current().filter(|(_, _, phase)| phase.is_active()).map(|(token, _, _)| token.to_string()).into_iter().collect()
    }

    /// Closes the open conversation's view, back to the empty one and the list.
    pub fn close_conversation(&self) {
        let open = self.state.borrow_mut().open.take();
        if let Some((_, view)) = open {
            view.close();
        }
        self.content.set_title(product::NAME);
        self.content.set_child(Some(&empty_content()));
        *self.view_banner.borrow_mut() = None;
        self.split.set_show_content(false);
        self.sync_selection();
    }

    /// The open conversation's view, if one is open.
    pub fn open_view(&self) -> Option<Rc<ConversationView>> {
        self.state.borrow().open.as_ref().map(|(_, view)| view.clone())
    }

    pub fn conversations(&self) -> Vec<Conversation> {
        self.state.borrow().list.all().cloned().collect()
    }

    /// Opens a conversation fetched on its own (a breakout room the list has not brought yet): into the list, then
    /// open.
    pub fn show_conversation(self: &Rc<Self>, conversation: Conversation) {
        let token = conversation.token.clone();
        self.hold_change(conversation);
        self.render_list();
        self.open_conversation(&token);
    }

    /// The server no longer accepts the app password (revoked, or the user removed): everything stops, and sign-in
    /// shows, rather than retrying into Nextcloud's brute-force throttle.
    pub fn signed_out_by_server(self: &Rc<Self>) {
        if self.state.borrow().session.is_none() {
            return;
        }
        self.state.borrow_mut().session = None;
        self.state.borrow_mut().inbox = Default::default();
        self.sidebar_pages.pop_to_tag("conversations");
        self.server_answered();
        let open = self.state.borrow_mut().open.take();
        if let Some((_, view)) = open {
            view.close();
        }
        self.content.set_child(Some(&empty_content()));
        self.stack.set_visible_child_name("sign-in");
        self.toast("The server no longer accepts this sign-in: sign in again");
        self.update_tray();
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

    /// What the top bar icon shows (`crate::tray`): who is signed in and their status, whether a conversation has
    /// unread messages that alert, the call ringing and the call this client is in, and the icon's settings.
    pub fn tray_view(&self) -> vox_linux::tray::View {
        let settings = self.store.settings();
        let state = self.state.borrow();
        let ringing_tokens = crate::sounds::ringing();
        let ringing = state.list.all().find(|conversation| ringing_tokens.contains(&conversation.token)).map(|conversation| {
            let announcement = vox_core::calls::announce(conversation);
            let (answer, _, decline) = announcement.buttons();
            vox_linux::tray::Ringing { token: conversation.token.clone(), title: announcement.notification_title(), answer: answer.into(), decline: decline.into() }
        });
        let call = self
            .controls
            .borrow()
            .current()
            .filter(|(_, _, phase)| phase.is_active())
            .and_then(|(token, _, _)| state.list.get(token).map(|conversation| conversation.display_name.clone()));
        use vox_core::talk_api::user_status::StatusType;
        let status = match state.own_status {
            Some(StatusType::Away) => "away",
            Some(StatusType::Busy) => "busy",
            Some(StatusType::Dnd) => "dnd",
            Some(StatusType::Invisible) | Some(StatusType::Offline) => "invisible",
            _ => "online",
        };
        // Archived ones too: they alert as their notification level says.
        let unread = state.list.all().any(|conversation| conversation.unread_messages > 0 && alerts(conversation));
        vox_linux::tray::View {
            signed_in: state.session.as_ref().map(|session| session.account.display_name.clone()),
            status: status.into(),
            unread,
            ringing,
            call,
            colour: settings.tray_colour,
            shown: settings.tray_show,
            icon_folder: crate::tray_icon_folder().unwrap_or_default(),
        }
    }

    /// Brings the top bar icon up to date; it says nothing on the bus while nothing changed.
    pub fn update_tray(&self) {
        crate::tray::show(self.tray_view());
    }

    /// The window was closed while the app runs on: the open conversation's view closes until the window shows
    /// again, and the first time, a notification says the app is still running and how to quit it, as the window
    /// that would say it in a toast is gone.
    fn closed_into_background(self: &Rc<Self>) {
        let open = self.state.borrow().open.as_ref().map(|(token, _)| token.clone());
        if let Some(token) = open {
            self.close_conversation();
            *self.suspended.borrow_mut() = Some(token);
        }
        if vox_linux::autostart::sandboxed() {
            tasks::runtime().spawn(vox_linux::autostart::background_status("Waiting for messages and calls"));
        }
        let mut settings = self.store.settings();
        if settings.told_running_in_background {
            return;
        }
        settings.told_running_in_background = true;
        let _ = self.store.save_settings(&settings);
        let Some(app) = self.window.application() else { return };
        let notification = gio::Notification::new(&format!("{} is still running", product::NAME));
        let body = if crate::tray::is_shown() && util::on_plasma() {
            "Messages and calls still reach you. Quit from its system tray icon or with Ctrl+Q."
        } else if crate::tray::is_shown() {
            "Messages and calls still reach you. Quit from its top bar icon or with Ctrl+Q."
        } else {
            "Messages and calls still reach you. Quit from the account menu or with Ctrl+Q."
        };
        notification.set_body(Some(body));
        notification.set_priority(gio::NotificationPriority::Low);
        notification.add_button("Quit", "app.quit");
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
                    this.toast(&format!("Closing the window quits Vox Nubis: {error}"));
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
        for (label, value) in [("Online", "online"), ("Away", "away"), ("Busy", "busy"), ("Do Not Disturb", "dnd"), ("Invisible", "invisible")] {
            status.append(Some(label), Some(&format!("app.status::{value}")));
        }
        status.append(Some("Set Status Message…"), Some("app.status-message"));
        menu.append_section(Some("Status"), &status);
        let app_items = gio::Menu::new();
        app_items.append(Some("Preferences"), Some("app.preferences"));
        app_items.append(Some("Keyboard Shortcuts"), Some("app.shortcuts"));
        app_items.append(Some(&format!("About {}", product::NAME)), Some("app.about"));
        menu.append_section(None, &app_items);
        let leaving = gio::Menu::new();
        leaving.append(Some("Sign Out…"), Some("app.sign-out"));
        // Closing the window leaves the app running in the background, so quitting has a place of its own.
        leaving.append(Some("Quit"), Some("app.quit"));
        menu.append_section(None, &leaving);

        let labels = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).build();
        labels.append(&self.account_name);
        labels.append(&self.account_status);
        let content = gtk::Box::builder().spacing(8).build();
        content.append(&self.account_avatar);
        content.append(&labels);
        content.append(&gtk::Image::builder().icon_name("pan-up-symbolic").css_classes(["dim-label"]).valign(gtk::Align::Center).build());
        let button = gtk::MenuButton::builder().child(&content).menu_model(&menu).direction(gtk::ArrowType::Up).hexpand(true).css_classes(["vox-account"]).tooltip_text("Account").build();
        if let Some(popover) = button.popover().and_downcast::<gtk::PopoverMenu>() {
            let details = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).margin_start(12).margin_end(12).margin_top(6).margin_bottom(6).build();
            details.append(&self.account_card_name);
            popover.add_child(&details, "account");
        }
        let foot = gtk::Box::builder().margin_top(6).margin_bottom(6).margin_start(6).margin_end(6).build();
        foot.append(&button);
        foot.upcast()
    }

    /// Shows the account's status at the sidebar's foot: a dot in the status's colour, its name, and its message.
    fn show_own_status(&self, status: Option<vox_core::talk_api::user_status::StatusType>, message: Option<&str>) {
        use vox_core::talk_api::user_status::StatusType;
        let (colour, name) = match status {
            Some(StatusType::Away) => ("#e5a50a", "Away"),
            Some(StatusType::Busy) => ("#e66100", "Busy"),
            Some(StatusType::Dnd) => ("#e01b24", "Do Not Disturb"),
            Some(StatusType::Invisible) | Some(StatusType::Offline) => ("#9a9996", "Invisible"),
            _ => ("#2ec27e", "Online"),
        };
        let mut text = format!("<span foreground=\"{colour}\">●</span> {name}");
        if let Some(message) = message.map(str::trim).filter(|message| !message.is_empty()) {
            text.push_str(&format!(" · {}", glib::markup_escape_text(message)));
        }
        self.account_status.set_markup(&text);
    }

    /// Shows or hides the conversation list's search (Ctrl+K), its entry focused when shown.
    pub fn toggle_search(&self) {
        let shown = !self.search_bar.is_search_mode();
        self.search_bar.set_search_mode(shown);
        if shown {
            self.search_entry.grab_focus();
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
        self.toast(&format!("Cannot start at login: {error}"));
    }

    pub fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }

    /// A toast with Undo, for an action the person may take back at once.
    pub fn toast_with_undo(self: &Rc<Self>, text: &str, undo: impl Fn(&Rc<Self>) + 'static) {
        let toast = adw::Toast::builder().title(text).button_label("Undo").build();
        let weak = Rc::downgrade(self);
        toast.connect_button_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                undo(&this);
            }
        });
        self.toasts.add_toast(toast);
    }

    /// Mark as Read from a row's menu: the row shows it read at once, and the conversation's notifications go; the
    /// server's answer then has the last word.
    fn mark_read_here(self: &Rc<Self>, token: &str) {
        let Some(session) = self.session() else { return };
        let Some(last) = self.state.borrow().list.get(token).and_then(|conversation| conversation.last_message.as_ref().map(|message| message.id)) else { return };
        self.conversation_read(token, ReadMark { marker: last, left: 0, newest: last });
        // Held like a change answered, as the read marks hold only the open conversation's.
        let read = self.state.borrow().list.get(token).cloned();
        if let Some(read) = read {
            self.hold_change(read);
        }
        let (client, asked) = (session.client.clone(), token.to_string());
        tasks::run(async move { client.mark_read(&asked, last).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| match result {
                Ok(Some(conversation)) => this.apply_conversation(conversation),
                Ok(None) => {}
                Err(error) => {
                    this.toast(&format!("Cannot mark as read: {error}"));
                    this.refresh_fully();
                }
            }
        ));
    }

    /// Mark as Unread, from a row's menu or the header's: the count is the server's answer, shown at once.
    pub fn mark_unread_here(self: &Rc<Self>, token: &str) {
        let Some(session) = self.session() else { return };
        self.forget_read_mark(token);
        let (client, asked, token) = (session.client.clone(), token.to_string(), token.to_string());
        tasks::run(async move { client.mark_unread(&asked).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| match result {
                Ok(conversation) => this.conversation_marked_unread(&token, conversation),
                Err(error) => this.toast(&format!("Cannot mark as unread: {error}")),
            }
        ));
    }

    /// Favourite or not, from a row's menu or the header's: the row moves at once, and back with a toast if the
    /// server refuses (its answer has no conversation to take).
    pub fn set_favorite(self: &Rc<Self>, token: &str, favorite: bool) {
        let Some(session) = self.session() else { return };
        let changed = self.state.borrow().list.get(token).cloned().map(|mut conversation| {
            conversation.is_favorite = favorite;
            conversation
        });
        if let Some(conversation) = changed {
            self.apply_conversation(conversation);
        }
        let (client, asked) = (session.client.clone(), token.to_string());
        tasks::run(async move { client.set_favorite(&asked, favorite).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                // Refused: the whole list again, from the server, puts it back.
                if let Err(error) = result {
                    this.toast(&format!("Cannot change Favorite: {error}"));
                    this.refresh_fully();
                }
            }
        ));
    }

    /// Archives a conversation, or brings it back, wherever it is asked (a row's menu, the header's, the details,
    /// the Leave dialog). Archiving only tidies the list: the notifications stay as set. The first archive here on an
    /// account whose Talk setting "Unarchive on New Messages" is still the server's default (Off), and not chosen in
    /// Preferences, turns it to All Messages, so an archived conversation comes back when someone writes; its toast
    /// says so, with the way to the setting. Later ones say "Archived", with Undo; bringing one back says where it
    /// went. `quiet` (an Undo) shows nothing.
    pub fn set_archived(self: &Rc<Self>, token: &str, archived: bool, quiet: bool) {
        use vox_core::talk_api::settings::{TalkSetting, Unarchive};
        let Some(session) = self.session() else { return };
        let account = session.account.key();
        let first = archived && !quiet && {
            let settings = self.store.settings();
            !settings.archived_before.contains(&account) && !settings.unarchive_chosen.contains(&account) && session.talk().unarchive() == Some(Unarchive::Never)
        };
        let client = session.client.clone();
        let asked = token.to_string();
        let work = async move {
            let conversation = client.set_archived(&asked, archived).await?;
            // The setting is a help, not the archive's part: failing, the archive stands and the toast says less.
            let comes_back = first && client.set_talk_setting(TalkSetting::Unarchive(Unarchive::Always)).await.is_ok();
            Ok::<_, vox_core::talk_api::Error>((conversation, comes_back))
        };
        let token = token.to_string();
        tasks::run(work, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                let (conversation, comes_back) = match result {
                    Ok(done) => done,
                    Err(error) => {
                        this.toast(&format!("{}: {error}", if archived { "Cannot archive" } else { "Cannot unarchive" }));
                        return;
                    }
                };
                if archived {
                    let mut settings = this.store.settings();
                    if !settings.archived_before.contains(&account) {
                        settings.archived_before.push(account.clone());
                        let _ = this.store.save_settings(&settings);
                    }
                }
                if comes_back {
                    this.refresh_capabilities();
                }
                this.apply_conversation(conversation);
                if quiet {
                    return;
                }
                if !archived {
                    this.toast("Moved to Conversations");
                    return;
                }
                let undo_token = token.clone();
                let undo = move |this: &Rc<Self>| this.set_archived(&undo_token, false, true);
                if comes_back {
                    this.first_archive_toast(undo);
                } else {
                    this.toast_with_undo("Archived", undo);
                }
            }
        ));
    }

    /// The first archive's toast: what archiving does from here on, a button to the setting, and Undo.
    fn first_archive_toast(self: &Rc<Self>, undo: impl Fn(&Rc<Self>) + 'static) {
        let title = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        title.append(&gtk::Label::builder().label("Archived. It comes back when someone writes.").wrap(true).build());
        let setting = gtk::Button::builder().label("Change…").valign(gtk::Align::Center).css_classes(["flat"]).build();
        title.append(&setting);
        let toast = adw::Toast::builder().custom_title(&title).button_label("Undo").timeout(10).build();
        setting.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            toast,
            move |_| {
                toast.dismiss();
                crate::preferences::show_page(&this, "general");
            }
        ));
        let weak = Rc::downgrade(self);
        toast.connect_button_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                undo(&this);
            }
        });
        self.toasts.add_toast(toast);
    }

    /// Asks before leaving a conversation, offering to archive it instead, which keeps it and its history.
    pub fn ask_to_leave(self: &Rc<Self>, token: &str) {
        let Some(conversation) = self.state.borrow().list.get(token).cloned() else { return };
        let can_archive = !conversation.is_archived && self.session().is_some_and(|session| session.talk().has("archived-conversations-v2"));
        let body = if can_archive {
            "You can only come back if someone adds you, or it is open to join. Archived instead, it stays yours, out of the list."
        } else {
            "You can only come back if someone adds you, or it is open to join."
        };
        let dialog = adw::AlertDialog::new(Some("Leave Conversation?"), Some(body));
        dialog.add_response("cancel", "Cancel");
        if can_archive {
            dialog.add_response("archive", "Archive Instead");
        }
        dialog.add_response("leave", "Leave");
        dialog.set_response_appearance("leave", adw::ResponseAppearance::Destructive);
        dialog.set_default_response(Some("cancel"));
        dialog.set_close_response("cancel");
        let token = token.to_string();
        dialog.connect_response(None, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, response| match response {
                "archive" => this.set_archived(&token, true, false),
                "leave" => {
                    let Some(session) = this.session() else { return };
                    let (client, asked, token) = (session.client.clone(), token.clone(), token.clone());
                    tasks::run(async move { client.remove_self(&asked).await }, glib::clone!(
                        #[weak]
                        this,
                        move |result| {
                            match result {
                                // Gone from the list at once, and closed if open.
                                Ok(()) => this.conversation_gone(&token),
                                Err(error) => this.toast(&error.to_string()),
                            }
                            this.refresh_fully();
                        }
                    ));
                }
                _ => {}
            }
        ));
        dialog.present(Some(&self.window));
    }

    /// A conversation the account is no longer in (left or deleted here): out of the list, and closed if open. A list
    /// asked for before it went, and answered after, leaves it out too (`keep_changes_made_here`).
    pub fn conversation_gone(self: &Rc<Self>, token: &str) {
        {
            let mut state = self.state.borrow_mut();
            let requested = state.lists_requested;
            state.gone_here.insert(token.to_string(), requested);
            state.changed_here.remove(token);
            state.list.remove(token);
        }
        let open = self.state.borrow().open.as_ref().is_some_and(|(open, _)| open == token);
        if open {
            self.close_conversation();
        }
        self.render_list();
    }

    /// The archived conversations' page, over the conversations: the list moves into it.
    fn show_archive(self: &Rc<Self>) {
        if self.state.borrow().show_archived {
            return;
        }
        self.search_bar.set_search_mode(false);
        self.state.borrow_mut().show_archived = true;
        self.main_column.remove(&self.list_scroller);
        self.archive_holder.append(&self.list_scroller);
        self.render_list();
        self.sidebar_pages.push_by_tag("archived");
    }

    /// Back from the archive (its back button, Escape): the list returns to the conversations' page.
    fn archive_left(self: &Rc<Self>) {
        if !self.state.borrow().show_archived {
            return;
        }
        self.state.borrow_mut().show_archived = false;
        self.archive_holder.remove(&self.list_scroller);
        self.main_column.append(&self.list_scroller);
        self.render_list();
    }

    pub fn session(&self) -> Option<Session> {
        self.state.borrow().session.clone()
    }

    /// Signs in with what is kept, or from the environment (a lab session), or shows the sign-in page.
    fn start(self: &Rc<Self>) {
        if let (Ok(server), Ok(login), Ok(password)) = (std::env::var("VOX_NUBIS_SERVER"), std::env::var("VOX_NUBIS_LOGIN"), std::env::var("VOX_NUBIS_APP_PASSWORD")) {
            self.stack.set_visible_child_name("loading");
            let credentials = Credentials { login_name: login, app_password: password };
            let work = async move {
                let client = Client::new(&server, &user_agent()).map_err(|error| error.to_string())?.signed_in(credentials.clone());
                account::sign_in_with(&client, credentials).await.map_err(|error| error.to_string())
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
        let key = account.key();
        let work = async move {
            let credentials = vox_linux::keyring::load(&key).await.map_err(|error| error.to_string())?.ok_or("signed out")?;
            Ok::<_, String>((account, credentials))
        };
        tasks::run(work, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| match result {
                Ok((account, credentials)) => this.connect(account, credentials),
                Err(_) => this.stack.set_visible_child_name("sign-in"),
            }
        ));
    }

    fn signed_in(self: &Rc<Self>, result: Result<(Account, Credentials), String>) {
        match result {
            Ok((account, credentials)) => {
                let _ = self.store.save_account(&account);
                let key = account.key();
                let kept = credentials.clone();
                tasks::run(async move { vox_linux::keyring::store(&key, &kept).await.map_err(|error| error.to_string()) }, glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |result: Result<(), String>| {
                        if let Err(error) = result {
                            this.toast(&format!("The credential could not be kept: {error}"));
                        }
                    }
                ));
                self.connect(account, credentials);
            }
            Err(error) => {
                self.stack.set_visible_child_name("sign-in");
                self.toast(&error);
            }
        }
    }

    fn connect(self: &Rc<Self>, account: Account, credentials: Credentials) {
        let work = {
            let account = account.clone();
            let credentials = credentials.clone();
            async move {
                let client = account.client(credentials, &user_agent())?;
                let capabilities = client.capabilities().await?;
                Ok::<_, vox_core::talk_api::Error>(Session { account, client, capabilities })
            }
        };
        tasks::run(work, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| match result {
                Ok(session) => {
                    this.account_avatar.set_text(Some(&session.account.display_name));
                    this.account_name.set_label(&session.account.display_name);
                    this.account_card_name.set_label(&session.account.display_name);
                    this.show_own_status(None, None);
                    this.load_account_avatar(&session);
                    this.state.borrow_mut().session = Some(session);
                    this.connect_failures.set(0);
                    this.stack.set_visible_child_name("main");
                    this.refresh();
                    this.fetch_notifications();
                    this.follow_updates();
                    this.keep_status_alive();
                }
                Err(error) if error.untrusted_certificate().is_some() => {
                    // The server's certificate changed since it was trusted, or the system no longer trusts it:
                    // asked, never accepted silently, and not tried again until the person answers.
                    let certificate = error.untrusted_certificate().expect("matched");
                    this.stack.set_visible_child_name("main");
                    let (host, trusted) = (certificate.host.clone(), certificate.to_trusted());
                    crate::certificates::ask(&this, certificate, move |this| {
                        let mut account = account;
                        account.trust_certificate(trusted);
                        let _ = this.store.save_account(&account);
                        this.stack.set_visible_child_name("loading");
                        this.connect(account, credentials);
                    }, move |this| this.toast(&format!("Not connected: the certificate of {host} is not trusted")));
                }
                Err(error) => {
                    // Said by the banner until it connects, not by a toast at each try. Tried again after 10
                    // seconds, doubling to five minutes, at once when the network comes back, or on Retry.
                    this.server_failed(&error);
                    this.stack.set_visible_child_name("main");
                    let failures = this.connect_failures.get();
                    this.connect_failures.set(failures + 1);
                    let wait = (10u64 << failures.min(5)).min(300);
                    let attempt = this.connect_try.get();
                    glib::timeout_add_seconds_local_once(wait as u32, glib::clone!(
                        #[weak]
                        this,
                        move || {
                            if this.connect_try.get() == attempt && this.session().is_none() {
                                this.connect_try.set(attempt + 1);
                                this.start();
                            }
                        }
                    ));
                }
            }
        ));
    }

    fn load_account_avatar(self: &Rc<Self>, session: &Session) {
        let client = session.client.clone();
        let user = session.account.user_id.clone();
        let dark = adw::StyleManager::default().is_dark();
        tasks::run(async move { client.user_avatar(&user, 64, dark).await.ok() }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |bytes: Option<Vec<u8>>| {
                if let Some(texture) = bytes.and_then(|bytes| util::texture(&bytes)) {
                    this.account_avatar.set_custom_image(Some(&texture));
                }
            }
        ));
    }

    /// Refreshes the conversation list when Client Push says something changed, and on a timer (`vox_core::updates`),
    /// while this sign-in lasts: signing out, or signing in again, ends it at its next fetch. The network monitor
    /// slows the timer while the network is down.
    fn follow_updates(self: &Rc<Self>) {
        thread_local! {
            /// Which sign-in's updates are followed: each one's loop ends once a later one starts.
            static FOLLOWING: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        }
        let Some(session) = self.session() else { return };
        let following = FOLLOWING.with(|current| {
            current.set(current.get() + 1);
            current.get()
        });
        let mut updates = vox_core::updates::Updates::new(session.client.clone(), &session.capabilities);
        let network = updates.network();
        let monitor = gio::NetworkMonitor::default();
        network.set_online(monitor.is_network_available());
        // A push server on another host whose certificate the system does not trust: asked about as the server's is,
        // and connected at once once trusted (ARCHITECTURE.md, "Certificates"). Ends with the updates.
        let mut untrusted = updates.untrusted_certificate();
        let window = Rc::downgrade(self);
        let again = network.clone();
        glib::spawn_future_local(async move {
            while untrusted.changed().await.is_ok() {
                let Some(certificate) = untrusted.borrow_and_update().clone() else { continue };
                let Some(this) = window.upgrade() else { break };
                let again = again.clone();
                crate::certificates::refused_elsewhere(&this, &certificate, "Client Push (updates as they happen)", None, move |_| again.connect_again());
            }
        });
        let watching = monitor.connect_network_changed(move |_, available| network.set_online(available));
        let (sender, mut receiver) = tokio::sync::mpsc::channel(1);
        tasks::runtime().spawn(async move {
            loop {
                tokio::select! {
                    fetch = updates.next() => if sender.send(fetch).await.is_err() { break },
                    _ = sender.closed() => break,
                }
            }
        });
        let window = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            while let Some(fetch) = receiver.recv().await {
                let Some(this) = window.upgrade() else { break };
                if this.session().is_none() || FOLLOWING.with(|current| current.get()) != following {
                    break;
                }
                if fetch.notifications {
                    this.fetch_notifications();
                }
                if !fetch.conversations {
                    continue;
                }
                // A refresh already on its way may have left before the change: refresh again once it is back.
                if this.state.borrow().refreshing {
                    glib::timeout_add_local_once(Duration::from_secs(1), move || this.refresh());
                } else {
                    this.refresh();
                }
            }
            monitor.disconnect(watching);
        });
    }

    /// Fetches the whole conversation list, so a conversation left or deleted goes from it.
    pub fn refresh_fully(self: &Rc<Self>) {
        self.state.borrow_mut().list.force_full_refresh();
        self.refresh();
    }

    /// Fetches the conversation list (incrementally, with a full list now and then) and redraws it.
    pub fn refresh(self: &Rc<Self>) {
        let Some(session) = self.session() else { return };
        let request = {
            let mut state = self.state.borrow_mut();
            if state.refreshing {
                state.refresh_again = true;
                return;
            }
            state.refreshing = true;
            state.lists_requested += 1;
            state.lists_requested
        };
        let now = vox_core::now_seconds();
        let since = self.state.borrow().list.next_since(now);
        let list = self.controls.borrow_mut().list_requested();
        let client = session.client.clone();
        tasks::run(async move { client.conversations(since).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                this.state.borrow_mut().refreshing = false;
                if std::mem::take(&mut this.state.borrow_mut().refresh_again) {
                    glib::idle_add_local_once(glib::clone!(
                        #[weak]
                        this,
                        move || this.refresh()
                    ));
                }
                match result {
                    Ok(fetched) => {
                        this.server_answered();
                        let mut changes = this.state.borrow_mut().list.apply(fetched, since, now);
                        this.keep_read_marks();
                        this.keep_changes_made_here(request);
                        // One made here after the list was asked for (a new conversation) is not gone.
                        changes.removed.retain(|token| this.state.borrow().list.get(token).is_none());
                        if changes.capabilities_changed {
                            this.refresh_capabilities();
                        }
                        // The open conversation is gone (deleted, left, or the account removed): its view closes.
                        let open = this.state.borrow().open.as_ref().map(|(token, _)| token.clone());
                        if open.is_some_and(|token| changes.removed.contains(&token)) {
                            this.close_conversation();
                        }
                        this.notify_calls();
                        this.reconcile_leaves();
                        this.check_call_against(list);
                        this.refresh_own_status();
                        this.render_list();
                        this.update_tray();
                        crate::breakout_rooms::follow(&this);
                        let open = this.state.borrow().open.clone();
                        if let Some((token, view)) = open {
                            if let Some(conversation) = this.state.borrow().list.get(&token).cloned() {
                                view.update_conversation(conversation);
                            }
                        }
                    }
                    Err(error) if error.status() == Some(401) => this.signed_out_by_server(),
                    Err(error) => {
                        if let Some(certificate) = error.untrusted_certificate() {
                            crate::certificates::refused_while_signed_in(&this, certificate);
                        } else {
                            this.server_failed(&error);
                        }
                    }
                }
            }
        ));
    }

    /// The server answered: the banner goes, if it showed.
    fn server_answered(&self) {
        if self.server_trouble.borrow_mut().take().is_some() {
            self.show_connection();
        }
    }

    /// The server could not be reached, or is in maintenance: the banner says so until it answers. Other errors
    /// (the server answered, with an error) are not the connection's.
    fn server_failed(&self, error: &vox_core::talk_api::Error) {
        let trouble = match error.status() {
            None => "Cannot reach the server",
            Some(503) => "The server is in maintenance",
            Some(_) => return,
        };
        *self.server_trouble.borrow_mut() = Some(trouble);
        self.show_connection();
    }

    /// The network came or went (the network monitor): the banner says it went at once, and coming back tries
    /// connecting at once where the start had failed. Signed in, `vox_core::updates` fetches again by itself.
    fn network_changed(self: &Rc<Self>, available: bool) {
        if self.network_down.replace(!available) == !available {
            return;
        }
        self.show_connection();
        if available && self.session().is_none() && self.server_trouble.borrow().is_some() && self.store.account().is_some() {
            self.connect_try.set(self.connect_try.get() + 1);
            self.start();
        }
    }

    /// Retry on the banner: the list and the notifications fetched at once, or connecting again.
    fn retry_connection(self: &Rc<Self>) {
        if self.session().is_some() {
            self.refresh();
            self.fetch_notifications();
        } else if self.store.account().is_some() {
            self.connect_try.set(self.connect_try.get() + 1);
            self.start();
        }
    }

    /// The connection's banner (PRINCIPLES.md, 2): "Offline" while the network is down, else why the server is not
    /// answering, or hidden. At the top of the sidebar, and under the conversation's header while the split view is
    /// collapsed.
    fn show_connection(&self) {
        let trouble = if self.network_down.get() { Some("Offline") } else { *self.server_trouble.borrow() };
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

    /// Tells the server, as Nextcloud's own clients do, that the person is here: every 5 minutes, and as soon as the
    /// window is used again; "online" while the window was in use in the last 5 minutes, "away" otherwise. A status
    /// set by hand (busy, do not disturb, invisible) is the server's to keep. Without it the account shows as offline
    /// to everyone while it uses only Vox Nubis. Ends with the session.
    fn keep_status_alive(self: &Rc<Self>) {
        const EVERY: Duration = Duration::from_secs(300);
        let last_used = Rc::new(std::cell::Cell::new(std::time::Instant::now()));
        let beat = Rc::new(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            last_used,
            move || {
                let Some(session) = this.session() else { return };
                if this.window.is_active() {
                    last_used.set(std::time::Instant::now());
                }
                let active = last_used.get().elapsed() < EVERY;
                let client = session.client.clone();
                tasks::run(async move { client.status_heartbeat(active).await }, glib::clone!(
                    #[weak]
                    this,
                    move |_| this.refresh_own_status()
                ));
            }
        ));
        beat();
        let since_beat = Rc::new(std::cell::Cell::new(std::time::Instant::now()));
        self.window.connect_is_active_notify(glib::clone!(
            #[strong]
            beat,
            #[strong]
            since_beat,
            #[weak(rename_to = this)]
            self,
            move |window| {
                // A call ringing when the window comes to the front: its banner has gone, so the dialog shows.
                if window.is_active() {
                    crate::incoming_call::show_ringing(&this);
                }
                // Back after a while: say so at once rather than at the next beat.
                if window.is_active() && since_beat.get().elapsed() > Duration::from_secs(60) {
                    since_beat.set(std::time::Instant::now());
                    beat();
                }
            }
        ));
        let session_key = self.session().map(|session| session.account.key());
        glib::timeout_add_local(EVERY, glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::ControlFlow::Break,
            move || {
                // Signed out, or signed in again (which starts its own): this one ends.
                if this.session().map(|session| session.account.key()) != session_key {
                    return glib::ControlFlow::Break;
                }
                since_beat.set(std::time::Instant::now());
                beat();
                glib::ControlFlow::Continue
            }
        ));
    }

    /// The account's status from the server, set elsewhere too (Talk's web client, a phone): the status menu shows
    /// it, and do not disturb silences the sounds that respect it.
    pub fn refresh_own_status(self: &Rc<Self>) {
        let Some(session) = self.session() else { return };
        let client = session.client.clone();
        let asked = {
            let mut state = self.state.borrow_mut();
            state.status_asked += 1;
            state.status_asked
        };
        tasks::run(async move { client.own_status().await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if this.state.borrow().status_asked != asked {
                    return;
                }
                let Ok(status) = result else { return };
                use vox_core::talk_api::user_status::StatusType;
                let message = status.as_ref().and_then(|status| status.message.clone());
                let status = status.map(|status| status.status);
                this.show_own_status(status, message.as_deref());
                this.state.borrow_mut().own_status = status;
                let key = match status {
                    Some(StatusType::Away) => "away",
                    Some(StatusType::Dnd) => "dnd",
                    Some(StatusType::Invisible) => "invisible",
                    Some(StatusType::Busy) => "busy",
                    _ => "online",
                };
                if let Some(action) = this.window.application().and_then(|app| app.lookup_action("status")) {
                    action.change_state(&key.to_variant());
                }
                this.update_tray();
            }
        ));
    }

    pub fn refresh_capabilities(self: &Rc<Self>) {
        let Some(session) = self.session() else { return };
        let client = session.client.clone();
        let asked = {
            let mut state = self.state.borrow_mut();
            state.capabilities_asked += 1;
            state.capabilities_asked
        };
        tasks::run(async move { client.capabilities().await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if this.state.borrow().capabilities_asked != asked {
                    return;
                }
                if let (Ok(capabilities), Some(session)) = (result, this.state.borrow_mut().session.as_mut()) {
                    session.capabilities = capabilities;
                }
            }
        ));
    }

    /// Fetches the account's notifications (when `vox_core::updates` says to, and at the start): new ones alert, and
    /// those gone from the server (read or dismissed on another device) are withdrawn from the desktop. One fetch at
    /// a time; asked for meanwhile, another follows it.
    pub fn fetch_notifications(self: &Rc<Self>) {
        let Some(session) = self.session() else { return };
        let etag = {
            let mut state = self.state.borrow_mut();
            if state.fetching_notifications {
                state.notifications_again = true;
                return;
            }
            state.fetching_notifications = true;
            state.inbox.etag().map(str::to_string)
        };
        let account = session.account.key();
        let client = session.client.clone();
        tasks::run(async move { client.notifications(etag.as_deref()).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                let again = {
                    let mut state = this.state.borrow_mut();
                    state.fetching_notifications = false;
                    std::mem::take(&mut state.notifications_again)
                };
                // Signed out, or in again, since it left: the answer is another sign-in's.
                if this.session().map(|session| session.account.key()) != Some(account) {
                    return;
                }
                match result {
                    Ok(page) => {
                        // Not about the conversation the person is looking at: the window shows, has the focus, and
                        // the conversation is open in it.
                        let looking_at = this.state.borrow().open.as_ref().map(|(token, _)| token.clone()).filter(|_| this.window.is_active());
                        let changes = this.state.borrow_mut().inbox.apply(page, looking_at.as_deref());
                        this.withdraw_notifications(&changes.withdraw);
                        this.alert(&changes.alert);
                    }
                    Err(error) if error.status() == Some(401) => this.signed_out_by_server(),
                    Err(_) => {}
                }
                if again {
                    this.fetch_notifications();
                }
            }
        ));
    }

    /// Takes notifications off the desktop, by the server's ids.
    fn withdraw_notifications(&self, ids: &[i64]) {
        let Some(app) = self.window.application() else { return };
        for id in ids {
            app.withdraw_notification(&notification_id(*id));
        }
    }

    /// Shows new notifications on the desktop (as Show Notifications allows), worded as the list shows a message
    /// (`vox_core::notifications::alert`), with the conversation's picture where it is loaded; clicking one opens its
    /// conversation. An important conversation's are urgent, which GNOME shows on Do not disturb too. One sound for
    /// however many alert at once.
    fn alert(self: &Rc<Self>, ids: &[i64]) {
        if ids.is_empty() || !self.store.settings().notifications {
            return;
        }
        let Some(app) = self.window.application() else { return };
        let state = self.state.borrow();
        let mut important = false;
        for id in ids {
            let Some(notification) = state.inbox.get(*id) else { continue };
            let target = notification.talk_target();
            let conversation = target.as_ref().and_then(|target| state.list.get(&target.token));
            let about = conversation.map(|conversation| vox_core::notifications::About {
                name: &conversation.display_name,
                one_to_one: conversation.kind == ConversationType::OneToOne,
                sensitive: conversation.is_sensitive,
            });
            let words = vox_core::notifications::alert(notification, about);
            let shown = gio::Notification::new(&words.title);
            // No body is left unset: GLib 2.90 logs a failed assertion for None (seen on Fedora Kinoite 45).
            if let Some(body) = words.body.as_deref() {
                shown.set_body(Some(body));
            }
            if let Some(conversation) = conversation {
                if conversation.is_important {
                    shown.set_priority(gio::NotificationPriority::Urgent);
                    important = true;
                }
                let key = format!("{}:{}", conversation.token, conversation.avatar_version);
                if let Some(texture) = state.avatars.get(&key) {
                    shown.set_icon(&util::notification_icon(texture, &key));
                }
            }
            if let Some(target) = &target {
                shown.set_default_action_and_target_value("app.open-conversation", Some(&target.token.to_variant()));
            }
            app.send_notification(Some(&notification_id(*id)), &shown);
        }
        // An important conversation sounds even through do not disturb, as Talk means "important".
        let choice = vox_core::sounds::SoundChoice::parse(&self.store.settings().message_sound);
        if choice.plays(state.own_status) || (important && choice != vox_core::sounds::SoundChoice::Never) {
            crate::sounds::play_message();
        }
    }

    /// The open view read a conversation up to `marker`: its notifications about what was read are dismissed on the
    /// server, on every device (history and waiting never mark them read), and taken off the desktop.
    fn dismiss_read_notifications(self: &Rc<Self>, token: &str, marker: i64) {
        let Some(session) = self.session() else { return };
        let ids = {
            let mut state = self.state.borrow_mut();
            let ids = state.inbox.read_up_to(token, marker);
            for id in &ids {
                state.inbox.dismissed(*id);
            }
            ids
        };
        if ids.is_empty() {
            return;
        }
        self.withdraw_notifications(&ids);
        let client = session.client.clone();
        tasks::run(async move {
            for id in ids {
                let _ = client.delete_notification(id).await;
            }
        }, |_| {});
    }

    /// A notification with Join when a call starts in a conversation (not one this client started), naming who
    /// started it, and the ring. While Vox Nubis has the focus, when GNOME shows no banner, the window's own dialog
    /// too (`incoming_call`).
    fn notify_calls(self: &Rc<Self>) {
        let Some(app) = self.window.application() else { return };
        let calling = self.open_calls().into_iter().next();
        let mut announced = Vec::new();
        let mut state = self.state.borrow_mut();
        let first_time = state.calls.is_empty();
        // Archived ones too: archiving tidies the list, and leaves the notifications as set.
        let conversations: Vec<Conversation> = state.list.all().cloned().collect();
        for conversation in conversations {
            let was = state.calls.insert(conversation.token.clone(), conversation.has_call).unwrap_or(false);
            let id = format!("call-{}", conversation.token);
            if !conversation.has_call {
                if was {
                    app.withdraw_notification(&id);
                    // It ended while it rang: missed.
                    if crate::sounds::stop_ringing(&conversation.token) {
                        missed_call(&app, &conversation.token);
                    }
                }
                continue;
            }
            // In the call already (this client's flags): no ring. Calls turned off for the conversation (its
            // details' Calls switch, `notificationCalls`) do not ring either, as Talk sends them no notification.
            if first_time || was || conversation.notification_level == 3 || conversation.notification_calls == 0 || conversation.in_call() || calling.as_deref() == Some(&conversation.token) {
                continue;
            }
            let announcement = vox_core::calls::announce(&conversation);
            let notification = gio::Notification::new(&announcement.notification_title());
            if let Some(body) = announcement.notification_body() {
                notification.set_body(Some(&body));
            }
            notification.set_priority(gio::NotificationPriority::Urgent);
            // The conversation's picture, where the list has fetched it.
            let key = format!("{}:{}", conversation.token, conversation.avatar_version);
            if let Some(texture) = state.avatars.get(&key) {
                notification.set_icon(&util::notification_icon(texture, &key));
            }
            // Not now first and the answer last, as the dialog and a phone have them; with video between, as GNOME
            // shows three buttons.
            let (answer, with_video, decline) = announcement.buttons();
            notification.add_button_with_target_value(decline, "app.dismiss-call", Some(&conversation.token.to_variant()));
            notification.add_button_with_target_value(with_video, "app.join-call-video", Some(&conversation.token.to_variant()));
            notification.add_button_with_target_value(answer, "app.join-call", Some(&conversation.token.to_variant()));
            notification.set_default_action_and_target_value("app.open-conversation", Some(&conversation.token.to_variant()));
            app.send_notification(Some(&id), &notification);
            let audible = vox_core::sounds::SoundChoice::parse(&self.store.settings().call_sound).plays(state.own_status);
            let session = state.session.clone();
            let asks = session.as_ref().is_some_and(|session| session.talk().has("call-notification-state-api"));
            let client = session.filter(|_| asks).map(|session| session.client.clone());
            // A missed call says when it rang, and who started it, as it was announced.
            let rang = util::clock(glib::DateTime::now_local().map(|now| now.to_unix()).unwrap_or_default());
            MISSED.with(|missed| missed.borrow_mut().insert(conversation.token.clone(), (announcement.missed_title(), announcement.missed_body(&rang))));
            let (app, token) = (app.clone(), conversation.token.clone());
            crate::sounds::ring(&conversation.token, client, audible, move || missed_call(&app, &token));
            // The top bar icon shows the ring while it lasts (it shows it from the refresh that started it).
            let weak = Rc::downgrade(self);
            crate::sounds::when_stopped(&conversation.token, move || {
                // Later, as a ring may stop while the list's state is borrowed.
                glib::idle_add_local_once(move || {
                    if let Some(this) = weak.upgrade() {
                        this.update_tray();
                    }
                });
            });
            announced.push(conversation);
        }
        drop(state);
        if let (Some(parent), Some(conversation)) = (crate::incoming_call::focused_window(self), announced.first()) {
            crate::incoming_call::show(self, conversation, &parent);
        }
    }

    /// Brings the conversation list up to date in place: rows of conversations gone are removed, new ones added, the
    /// rest kept with only what changed redrawn, and moved by sorting rather than taken out, so the selection, the
    /// keyboard's focus, the scroll and an open row menu stay.
    pub fn render_list(self: &Rc<Self>) {
        let order = self.sort_order();
        let count_all = self.store.settings().archived_badge_all;
        let (conversations, filter, archived_count, archived_badge, archived_attention, show_archived) = {
            let state = self.state.borrow();
            let archived = state.list.archived();
            // The archive's page lists the archived conversations; a search finds them too, after the rest.
            let list = if state.show_archived {
                archived.clone()
            } else if !state.filter.is_empty() {
                state.list.ordered_by(order, &self.manual_order()).into_iter().chain(archived.iter().copied()).collect()
            } else {
                state.list.ordered_by(order, &self.manual_order())
            };
            let badge = vox_core::conversations::archived_badge(archived.iter().copied(), count_all);
            let attention = vox_core::conversations::archived_badge(archived.iter().copied(), false);
            (list.into_iter().cloned().collect::<Vec<_>>(), state.filter.clone(), archived.len(), badge, attention, state.show_archived)
        };
        // Breakout rooms are reached from their main conversation, as in Talk's web client, not listed.
        let shown: Vec<Conversation> = conversations
            .into_iter()
            .filter(|conversation| conversation.breakout_parent().is_none())
            .filter(|conversation| filter.is_empty() || conversation.display_name.to_lowercase().contains(&filter))
            .collect();
        // Rows of conversations no longer in the list at all go; those only filtered out are kept for later.
        self.rows.borrow_mut().retain(|token, _| self.state.borrow().list.get(token).is_some());
        let own_user = self.session().map(|session| session.account.user_id.clone()).unwrap_or_default();
        // Favourites (Talk's pinned conversations, the same on every device) in a section of their own.
        let sections = !show_archived
            && shown.iter().any(|conversation| conversation.is_favorite && !conversation.is_archived)
            && shown.iter().any(|conversation| !conversation.is_favorite && !conversation.is_archived);
        let mut wanted: Vec<gtk::ListBoxRow> = Vec::new();
        let mut in_favorites = None;
        for conversation in &shown {
            if sections && !conversation.is_archived && in_favorites != Some(conversation.is_favorite) {
                in_favorites = Some(conversation.is_favorite);
                wanted.push(if conversation.is_favorite { self.favorites_header.clone() } else { self.conversations_header.clone() });
            }
            let existing = self.rows.borrow().get(&conversation.token).cloned();
            let row = match existing {
                Some(row) => row,
                None => {
                    let row = self.conversation_row(&conversation.token);
                    self.rows.borrow_mut().insert(conversation.token.clone(), row.clone());
                    row
                }
            };
            // Found by a search, an archived conversation is marked so.
            row.show(self, conversation, &own_user, conversation.is_archived && !show_archived);
            wanted.push(row.row.clone());
        }
        // A search that matches no name says so, quietly, over the way to search the messages.
        if !filter.is_empty() && shown.is_empty() {
            wanted.push(self.no_match_row.clone());
        }
        // Searching names, the messages can be searched too (Ctrl+Shift+F), the term carried over.
        if !filter.is_empty() {
            self.search_row.label.set_label(&format!("Search messages for \u{201c}{}\u{201d}", self.search_entry.text()));
            wanted.push(self.search_row.row.clone());
        }
        // The archived conversations sit behind a row at the foot, its badge counting what in them needs the person
        // (a mention, a one-to-one's message, a call), or every unread one where Preferences say so.
        if archived_count > 0 && !show_archived && filter.is_empty() {
            self.archived_row.badge.set_visible(archived_badge > 0);
            self.archived_row.badge.set_label(&archived_badge.to_string());
            if archived_attention > 0 {
                self.archived_row.badge.add_css_class("mentioned");
            } else {
                self.archived_row.badge.remove_css_class("mentioned");
            }
            let label = match archived_badge {
                0 => "Archived".to_string(),
                count if count_all => format!("Archived, {count} unread"),
                count => format!("Archived, {count} need attention"),
            };
            self.archived_row.row.update_property(&[gtk::accessible::Property::Label(&label)]);
            wanted.push(self.archived_row.row.clone());
        }
        // The archive's page says when it is empty, and where to look.
        self.archive_stack.set_visible_child_name(if show_archived && shown.is_empty() { "empty" } else { "list" });

        let names: Vec<String> = wanted.iter().map(|row| row.widget_name().to_string()).collect();
        let keep: std::collections::HashSet<&str> = names.iter().map(String::as_str).collect();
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
        }
    }

    /// The list's selection is the open conversation's row, in a wide window; collapsed to one page at a time, no
    /// row is (the selection mode is none there). GTK moves the selection with the keyboard's focus, and this puts it
    /// back, so the highlight stays on the conversation that is open and the focus ring shows where the keyboard is.
    fn sync_selection(&self) {
        if self.syncing_selection.get() {
            return;
        }
        let wanted = if self.split.is_collapsed() {
            None
        } else {
            let open = self.state.borrow().open.as_ref().map(|(token, _)| token.clone());
            open.and_then(|token| self.rows.borrow().get(&token).map(|row| row.row.clone())).filter(|row| row.parent().is_some())
        };
        if self.list_box.selected_row() == wanted {
            return;
        }
        self.syncing_selection.set(true);
        match &wanted {
            Some(row) => self.list_box.select_row(Some(row)),
            None => self.list_box.unselect_all(),
        }
        self.syncing_selection.set(false);
    }

    /// Whether rows can be dragged to order the list: in Manual order, over the whole list (not a search's part of it).
    fn reorderable(&self) -> bool {
        let state = self.state.borrow();
        self.sort_order() == SortOrder::Manual && state.filter.is_empty() && !state.show_archived
    }

    /// Opens the conversation `by` rows on from the open one in the list as shown (the first or last when none is
    /// open), only among those with unread messages when `unread`; wrapping round.
    fn step_conversation(self: &Rc<Self>, by: isize, unread: bool) {
        let unread_tokens: std::collections::HashSet<String> =
            self.state.borrow().list.all().filter(|conversation| conversation.unread_messages > 0).map(|conversation| conversation.token.clone()).collect();
        let mut tokens = Vec::new();
        let mut index = 0;
        while let Some(row) = self.list_box.row_at_index(index) {
            let token = row.widget_name().to_string();
            if !token.starts_with("vox:") && (!unread || unread_tokens.contains(&token)) {
                tokens.push(token);
            }
            index += 1;
        }
        if tokens.is_empty() {
            return;
        }
        let open = self.state.borrow().open.as_ref().map(|(token, _)| token.clone());
        let next = match open.and_then(|open| tokens.iter().position(|token| *token == open)) {
            Some(at) => (at as isize + by).rem_euclid(tokens.len() as isize) as usize,
            None if by > 0 => 0,
            None => tokens.len() - 1,
        };
        let token = tokens[next].clone();
        self.open_conversation(&token);
    }

    /// The conversation list's order, as chosen.
    fn sort_order(&self) -> SortOrder {
        SortOrder::parse(&self.store.settings().conversation_order)
    }

    /// The account's own order, for Manual.
    fn manual_order(&self) -> Vec<String> {
        let key = self.session().map(|session| session.account.key()).unwrap_or_default();
        self.store.settings().manual_order.get(&key).cloned().unwrap_or_default()
    }

    /// Drag a row onto another to put it there, in Manual order: the list as shown becomes the manual order, with the
    /// move. The drag carries the app's own type, so nothing else dropped on a row moves one. In any other order, or
    /// while searching, the row does not drag.
    fn make_draggable(self: &Rc<Self>, row: &gtk::ListBoxRow) {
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

    /// What a conversation's row takes when dropped on it (ROADMAP.md, "Drag and drop"): another row, in Manual
    /// order; a file or message from a timeline, passed on to this conversation; and from outside, files, pictures,
    /// links and text, which open the conversation and go in as a drop on it would.
    fn accept_drops(self: &Rc<Self>, row: &gtk::ListBoxRow) {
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
                self.move_conversation(&text, Some(token));
                return DragAction::MOVE;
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
        if passed.source_conversation() == token {
            return false;
        }
        let (author, forwarded) = match passed {
            crate::message::Passed::File { path, name, .. } => {
                let file = vox_core::talk_api::rich::FileRef { path, name, ..Default::default() };
                (String::new(), vox_core::forward::Forwarded { files: vec![file], text: None })
            }
            crate::message::Passed::Message { author, text, .. } => (author, vox_core::forward::Forwarded { files: Vec::new(), text: Some(text) }),
        };
        self.forward(token, &author, forwarded)
    }

    /// Forwards a message to a conversation (SPEC.md, "Forwarding"): its files shared there from the account's files,
    /// its text posted as forwarded from `author`; a toast says where it went, or why not. Whether it was sent off.
    pub fn forward(self: &Rc<Self>, token: &str, author: &str, forwarded: vox_core::forward::Forwarded) -> bool {
        let Some(session) = self.session() else { return false };
        if forwarded.is_empty() {
            return false;
        }
        let name = self.state.borrow().list.get(token).map(|conversation| conversation.display_name.clone()).unwrap_or_default();
        let (client, target, author) = (session.client.clone(), token.to_string(), author.to_string());
        let (done, failed) = match (forwarded.files.as_slice(), &forwarded.text) {
            ([file], None) => (format!("Shared {} in {name}", file.name), format!("Cannot share {} in {name}", file.name)),
            _ => (format!("Forwarded to {name}"), format!("Cannot forward to {name}")),
        };
        tasks::run(
            async move {
                use vox_core::talk_api::files::AttachmentMeta;
                for file in &forwarded.files {
                    client.share_existing_file(&target, &file.path, &AttachmentMeta { reference_id: vox_core::new_reference_id(), ..Default::default() }).await?;
                }
                if let Some(text) = &forwarded.text {
                    let message = vox_core::talk_api::chat::SendMessage { message: vox_core::forward::forwarded_text(&author, text), reference_id: Some(vox_core::new_reference_id()), ..Default::default() };
                    client.send_message(&target, &message).await?;
                }
                Ok::<(), vox_core::talk_api::Error>(())
            },
            glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |result| {
                    match result {
                        Ok(()) => this.toast(&done),
                        Err(error) => this.toast(&format!("{failed}: {error}")),
                    }
                    this.refresh();
                }
            ),
        );
        true
    }

    fn move_conversation(self: &Rc<Self>, moved: &str, before: Option<&str>) {
        let Some(session) = self.session() else { return };
        let shown: Vec<String> = self.state.borrow().list.ordered_by(SortOrder::Manual, &self.manual_order()).iter().map(|conversation| conversation.token.clone()).collect();
        let order = vox_core::conversations::move_in_order(&shown, moved, before);
        let mut settings = self.store.settings();
        settings.manual_order.insert(session.account.key(), order);
        let _ = self.store.save_settings(&settings);
        self.render_list();
    }

    /// Chooses the conversation list's order. Choosing Manual starts from the order shown, so nothing jumps.
    fn set_sort_order(self: &Rc<Self>, order: SortOrder) {
        let mut settings = self.store.settings();
        if order == SortOrder::Manual {
            if let Some(session) = self.session() {
                let shown: Vec<String> = self.state.borrow().list.ordered_by(self.sort_order(), &self.manual_order()).iter().map(|conversation| conversation.token.clone()).collect();
                settings.manual_order.entry(session.account.key()).or_insert(shown);
            }
        }
        settings.conversation_order = order.key().to_string();
        let _ = self.store.save_settings(&settings);
        self.render_list();
    }

    /// The row's menu (DESIGN.md, "Menus"): Mark as Read or Unread and Favorite (a check); Notifications, the levels
    /// as radio items with the current one chosen; Archive; Leave Conversation… last, asking first. Its states are
    /// the conversation's as the list has it when the menu opens.
    fn conversation_menu(self: &Rc<Self>, row: &gtk::ListBoxRow, token: &str, at: Option<(f64, f64)>) {
        let Some(conversation) = self.state.borrow().list.get(token).cloned() else { return };
        use vox_core::talk_api::conversations::NotificationLevel;
        const LEVELS: [(&str, &str, NotificationLevel); 3] = [("always", "All Messages", NotificationLevel::Always), ("mention", "Mentions Only", NotificationLevel::Mention), ("never", "Off", NotificationLevel::Never)];
        let actions = gio::SimpleActionGroup::new();
        let menu = gio::Menu::new();
        let token = conversation.token.clone();
        // Each shows its result in the row at once (`mark_read_here`, `mark_unread_here`, `set_favorite`,
        // `set_notification_level`), from the server's answer or put back with a toast if refused.
        let first = gio::Menu::new();
        let read = gio::SimpleAction::new("read", None);
        let unread = conversation.unread_messages > 0;
        first.append(Some(if unread { "Mark as Read" } else { "Mark as Unread" }), Some("row.read"));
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
        first.append(Some("Favorite"), Some("row.favorite"));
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
            levels.append_item(&crate::menus::item(label, "row.notify", Some(&key.to_variant())));
        }
        let notify = gio::SimpleAction::new_stateful("notify", Some(glib::VariantTy::STRING), &current.to_variant());
        let (weak, notify_token) = (Rc::downgrade(self), token.clone());
        notify.connect_activate(move |action, parameter| {
            let Some(key) = parameter.and_then(|parameter| parameter.get::<String>()) else { return };
            let Some((_, _, level)) = LEVELS.iter().find(|(known, _, _)| *known == key).copied() else { return };
            action.set_state(&key.to_variant());
            let Some(this) = weak.upgrade() else { return };
            let Some(session) = this.session() else { return };
            let (client, token) = (session.client.clone(), notify_token.clone());
            tasks::run(async move { client.set_notification_level(&token, level).await }, glib::clone!(
                #[weak]
                this,
                move |result| match result {
                    Ok(conversation) => this.apply_conversation(conversation),
                    Err(error) => this.toast(&format!("Cannot change the notifications: {error}")),
                }
            ));
        });
        actions.add_action(&notify);
        let notifications = gio::Menu::new();
        notifications.append_submenu(Some("Notifications"), &levels);
        menu.append_section(None, &notifications);
        let archiving_section = gio::Menu::new();
        let archive = !conversation.is_archived;
        archiving_section.append(Some(if archive { "Archive" } else { "Unarchive" }), Some("row.archive"));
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
            danger.append(Some("Leave Conversation…"), Some("row.leave"));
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
        self.make_draggable(&row.row);
        self.accept_drops(&row.row);
        let (weak, row_weak, token) = (Rc::downgrade(self), row.row.downgrade(), token.to_string());
        crate::menus::attach(&row.row, false, move |at| {
            if let (Some(this), Some(row)) = (weak.upgrade(), row_weak.upgrade()) {
                this.conversation_menu(&row, &token, at);
            }
        });
        row
    }

    pub fn load_conversation_avatar(self: &Rc<Self>, conversation: &Conversation, avatar: &adw::Avatar) {
        let key = format!("{}:{}", conversation.token, conversation.avatar_version);
        if let Some(texture) = self.state.borrow().avatars.get(&key) {
            avatar.set_custom_image(Some(texture));
            return;
        }
        if !conversation.is_custom_avatar && conversation.kind != ConversationType::OneToOne {
            return;
        }
        let Some(session) = self.session() else { return };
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

    pub fn open_conversation(self: &Rc<Self>, token: &str) {
        let Some(session) = self.session() else { return };
        let Some(conversation) = self.state.borrow().list.get(token).cloned() else { return };
        if let Some((open, view)) = self.state.borrow().open.as_ref() {
            if open == token {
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
        if let Some((_, previous)) = previous {
            previous.close();
        }
        let view = ConversationView::new(self, session, conversation.clone());
        // The connection's banner under its header, for when the sidebar's is out of sight (collapsed).
        let banner = adw::Banner::builder().button_label("Retry").build();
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
        self.state.borrow_mut().open = Some((token.to_string(), view.clone()));
        self.split.set_show_content(true);
        view.focus_composer();
        // Opened from elsewhere too (a notification, a search): its row is the selected one.
        self.sync_selection();
        // Opening it reads it: its notifications leave the desktop at once; the server's go when the view marks
        // what they are about read (`dismiss_read_notifications`).
        let shown = self.state.borrow().inbox.for_conversation(token);
        self.withdraw_notifications(&shown);
    }

    fn sign_in_page(self: &Rc<Self>) -> gtk::Widget {
        let entry = adw::EntryRow::builder().title("Server address").build();
        let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).build();
        list.append(&entry);
        let button = gtk::Button::builder().label("Sign In").css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).build();
        let waiting = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).visible(false).build();
        waiting.append(&adw::Spinner::builder().height_request(32).build());
        waiting.append(&gtk::Label::new(Some("Finish signing in in your browser.")));
        let cancel = gtk::Button::builder().label("Cancel").halign(gtk::Align::Center).css_classes(["pill"]).build();
        waiting.append(&cancel);
        let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).build();
        column.append(&list);
        column.append(&button);
        column.append(&waiting);
        let clamp = adw::Clamp::builder().maximum_size(420).child(&column).build();
        let notice = gtk::Label::builder().label(product::NOTICE).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label", "caption"]).margin_top(24).build();
        let outer = gtk::Box::new(gtk::Orientation::Vertical, 0);
        outer.append(&clamp);
        outer.append(&notice);
        let page = adw::StatusPage::builder()
            .title(format!("Welcome to {}", product::NAME))
            .description("Sign in to your Nextcloud to talk.")
            .child(&outer)
            .build();
        crate::app_icon::show_in(&page);
        // Each sign-in attempt has a number; a flow whose attempt was cancelled or replaced is ignored when it ends.
        let attempt = Rc::new(std::cell::Cell::new(0u64));
        // Certificates the person trusted while signing in; the account keeps them.
        let trusted = Rc::new(RefCell::new(Vec::<vox_core::talk_api::TrustedCertificate>::new()));
        let start = glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            entry,
            #[weak]
            button,
            #[weak]
            waiting,
            #[strong]
            attempt,
            #[strong]
            trusted,
            move || {
                let server = entry.text().to_string();
                if server.trim().is_empty() {
                    return;
                }
                button.set_sensitive(false);
                attempt.set(attempt.get() + 1);
                let mine = attempt.get();
                let certificates = trusted.borrow().clone();
                tasks::run(async move { account::begin_sign_in(&server, &user_agent(), &certificates).await }, glib::clone!(
                    #[weak]
                    this,
                    #[weak]
                    button,
                    #[weak]
                    waiting,
                    #[strong]
                    attempt,
                    #[strong]
                    trusted,
                    move |result| match result {
                        Ok(pending) => {
                            util::open_uri(pending.login_url());
                            waiting.set_visible(true);
                            tasks::run(async move { pending.wait(Duration::from_secs(2), Duration::from_secs(20 * 60)).await.map_err(|error| error.to_string()) }, glib::clone!(
                                #[weak]
                                this,
                                #[weak]
                                button,
                                #[weak]
                                waiting,
                                move |result| {
                                    waiting.set_visible(false);
                                    button.set_sensitive(true);
                                    if attempt.get() == mine {
                                        this.signed_in(result);
                                    }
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
                                None => this.toast(&error.to_string()),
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
        cancel.connect_clicked(glib::clone!(
            #[weak]
            waiting,
            #[weak]
            button,
            move |_| {
                attempt.set(attempt.get() + 1);
                waiting.set_visible(false);
                button.set_sensitive(true);
            }
        ));
        with_bare_header(&page)
    }

    /// Sign Out, from the account's menu or Preferences: asks first, as it cannot be undone (DESIGN.md, "Sign-in and
    /// preferences"). Cancel is the default.
    fn sign_out(self: &Rc<Self>) {
        if self.session().is_none() {
            return;
        }
        let dialog = adw::AlertDialog::new(
            Some("Sign Out?"),
            Some("The app password Vox Nubis signed in with is revoked on the server, and the messages, drafts and unsent messages kept on this computer are removed. You can sign in again at any time."),
        );
        dialog.add_responses(&[("cancel", "Cancel"), ("sign-out", "Sign Out")]);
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
        let Some(session) = self.state.borrow_mut().session.take() else { return };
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
        let key = session.account.key();
        let client = session.client.clone();
        tasks::run(async move {
            let _ = client.revoke_app_password().await;
            let _ = vox_linux::keyring::remove(&key).await;
        }, |_| {});
        let _ = self.store.forget_account();
        self.state.borrow_mut().list = ConversationList::default();
        self.state.borrow_mut().inbox = Default::default();
        self.sidebar_pages.pop_to_tag("conversations");
        self.render_list();
        self.content.set_child(Some(&empty_content()));
        self.stack.set_visible_child_name("sign-in");
        self.update_tray();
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
            format!(
                "{} {}\nGTK {}.{}.{}\n\nVideo (best path per codec and direction):\n{video}\n\nThe latest call's video (codecs negotiated):\n{call}\n",
                product::NAME,
                product::VERSION,
                gtk::major_version(),
                gtk::minor_version(),
                gtk::micro_version()
            )
        }
        let about = adw::AboutDialog::builder()
            .application_name(product::NAME)
            .developer_name("Jakob Hviid")
            .version(product::VERSION)
            .website(env!("CARGO_PKG_REPOSITORY"))
            .issue_url(concat!(env!("CARGO_PKG_REPOSITORY"), "/issues"))
            .license_type(gtk::License::MitX11)
            .comments(product::NOTICE)
            .debug_info(debug_info())
            .debug_info_filename("vox-nubis-debug-info.txt")
            .build();
        // Its icon follows the style while it is open.
        crate::app_icon::show_in_about(&about);
        about.present(Some(&self.window));
    }

    /// A conversation as a change answered it (a setting): into the list and the open view at once, because a change
    /// that posts no system message (the lobby's time, a password) leaves its last activity, and so the incremental
    /// list, as they were.
    pub fn apply_conversation(self: &Rc<Self>, conversation: Conversation) {
        let token = conversation.token.clone();
        self.hold_change(conversation.clone());
        self.render_list();
        let open = self.state.borrow().open.clone();
        if let Some((open_token, view)) = open {
            if open_token == token {
                view.update_conversation(conversation);
            }
        }
    }

    /// The desktop's clock format changed: every time shown is drawn again in it.
    fn clock_format_changed(self: &Rc<Self>) {
        self.render_list();
        if let Some(view) = self.open_view() {
            view.redraw_times();
        }
    }

    /// The open view's newest message: its row's last message and place follow it at once (`follow_timeline`).
    pub fn timeline_newest(self: &Rc<Self>, token: &str, newest: &vox_core::talk_api::chat::Message) {
        let followed = self.state.borrow().list.get(token).and_then(|conversation| vox_core::conversations::follow_timeline(conversation, newest));
        if let Some(conversation) = followed {
            let mut state = self.state.borrow_mut();
            state.followed.insert(token.to_string(), newest.clone());
            state.list.upsert(conversation);
            drop(state);
            self.render_list();
        }
    }

    /// The open view's conversation was marked read: its row's count is what the timeline has left unread, at once
    /// rather than at the next refresh, and in lists fetched before the server took the mark (`keep_read_marks`).
    pub fn conversation_read(self: &Rc<Self>, token: &str, mark: ReadMark) {
        let updated = {
            let mut state = self.state.borrow_mut();
            let mark = match state.read_marks.get(token) {
                Some(known) if known.marker > mark.marker => *known,
                _ => mark,
            };
            state.read_marks.insert(token.to_string(), mark);
            match state.list.get(token).cloned() {
                Some(mut conversation) if mark.lowers(&conversation) => {
                    mark.apply(&mut conversation);
                    state.list.upsert(conversation);
                    true
                }
                _ => false,
            }
        };
        self.dismiss_read_notifications(token, mark.marker);
        if updated {
            self.render_list();
        }
    }

    /// Mark Unread from Here put the open view's read marker back: its row shows the server's count from there
    /// (one's own messages after it included, as Talk counts them), and no notification comes for it. Without the
    /// conversation in the answer (servers without `federation-v1`), the list is fetched again.
    pub fn conversation_marked_unread(self: &Rc<Self>, token: &str, conversation: Option<Conversation>) {
        self.forget_read_mark(token);
        let Some(conversation) = conversation else {
            self.refresh_fully();
            return;
        };
        self.hold_change(conversation);
        self.render_list();
    }

    /// Puts a conversation's read marker at `marker` (Undo after Mark Unread from Here, once its view has closed).
    pub fn move_read_marker(self: &Rc<Self>, token: &str, marker: i64) {
        let Some(session) = self.session() else { return };
        let (client, token) = (session.client.clone(), token.to_string());
        tasks::run(async move { client.mark_read(&token, marker).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| match result {
                Ok(Some(conversation)) => {
                    let token = conversation.token.clone();
                    this.conversation_marked_unread(&token, Some(conversation));
                }
                Ok(None) => this.refresh_fully(),
                Err(error) => this.toast(&error.to_string()),
            }
        ));
    }

    /// The person marked the conversation unread: its count is the server's again.
    pub fn forget_read_mark(&self, token: &str) {
        self.state.borrow_mut().read_marks.remove(token);
    }

    /// A conversation as a change made here left it, into the list, and held there against lists asked for before
    /// it (`keep_changes_made_here`).
    fn hold_change(&self, conversation: Conversation) {
        let mut state = self.state.borrow_mut();
        let requested = state.lists_requested;
        state.gone_here.remove(&conversation.token);
        state.changed_here.insert(conversation.token.clone(), (requested, conversation.clone()));
        state.list.upsert(conversation);
    }

    /// A list asked for before a change made here (`apply_conversation`, `conversation_gone`) was answered after it:
    /// the conversation stays as the change left it, a new one made here stays in the list, and one left here stays
    /// out. A list asked for later is the server's word.
    fn keep_changes_made_here(&self, request: u64) {
        let mut state = self.state.borrow_mut();
        let held: Vec<Conversation> = state.changed_here.values().filter(|(at, _)| *at >= request).map(|(_, conversation)| conversation.clone()).collect();
        state.changed_here.retain(|_, (at, _)| *at >= request);
        for conversation in held {
            state.list.upsert(conversation);
        }
        let gone: Vec<String> = state.gone_here.iter().filter(|(_, at)| **at >= request).map(|(token, _)| token.clone()).collect();
        state.gone_here.retain(|_, at| *at >= request);
        for token in gone {
            state.list.remove(&token);
        }
    }

    /// A list may have been answered before the server took a read mark the open view set: where it has nothing
    /// newer than the timeline had, the timeline's count holds. Marks of conversations no longer open are dropped, as
    /// the server has them by then.
    fn keep_read_marks(&self) {
        let mut state = self.state.borrow_mut();
        // The rows follow their views' newest messages still, until the list has newer ones.
        let followed: Vec<(String, vox_core::talk_api::chat::Message)> = state.followed.iter().map(|(token, message)| (token.clone(), message.clone())).collect();
        for (token, message) in followed {
            let conversation = state.list.get(&token).cloned();
            let newer = conversation.as_ref().is_none_or(|conversation| conversation.last_message.as_ref().is_some_and(|last| last.id > message.id));
            if newer {
                state.followed.remove(&token);
            } else if let Some(conversation) = conversation.and_then(|conversation| vox_core::conversations::follow_timeline(&conversation, &message)) {
                state.list.upsert(conversation);
            }
        }
        let open = state.open.as_ref().map(|(token, _)| token.clone());
        state.read_marks.retain(|token, _| Some(token) == open.as_ref());
        let Some((token, mark)) = state.read_marks.iter().next().map(|(token, mark)| (token.clone(), *mark)) else { return };
        let Some(mut conversation) = state.list.get(&token).cloned() else { return };
        if mark.lowers(&conversation) {
            mark.apply(&mut conversation);
            state.list.upsert(conversation);
        }
    }
}

/// A read marker the open view set (`Window::conversation_read`): the marker, the messages from others the timeline
/// still has unread after it, and the newest message the timeline held then.
#[derive(Clone, Copy, Debug)]
pub struct ReadMark {
    pub marker: i64,
    pub left: u32,
    pub newest: i64,
}

impl ReadMark {
    /// Whether this mark knows better than the list: the server had not taken it, the list has nothing newer than
    /// the timeline had, and it counts more unread than the timeline.
    fn lowers(&self, conversation: &Conversation) -> bool {
        let last = conversation.last_message.as_ref().map(|message| message.id).unwrap_or(0);
        conversation.last_read_message < self.marker
            && last <= self.newest
            && (conversation.unread_messages > self.left || (self.left == 0 && conversation.unread_mention))
    }

    fn apply(&self, conversation: &mut Conversation) {
        conversation.unread_messages = self.left;
        if self.left == 0 {
            conversation.unread_mention = false;
        }
        conversation.last_read_message = self.marker;
    }
}

fn empty_content() -> gtk::Widget {
    // The app's own mark, and the way to begin, rather than a generic picture.
    let new = gtk::Button::builder().label("New Conversation").action_name("app.new-conversation").halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
    let page = adw::StatusPage::builder()
        .icon_name("dev.hviid.VoxNubis-symbolic")
        .title("No Conversation Open")
        .description("Choose one from the list, or start a new one.")
        .child(&new)
        .build();
    // Its own header bar, as a conversation has: the window's minimize, maximize and close buttons are in it.
    with_bare_header(&page)
}

/// The app's own styles: unread badges, mentions, message bubbles.
pub fn load_css() {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(include_str!("style.css"));
    if let Some(display) = gtk::gdk::Display::default() {
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    }
}

/// Whether new messages in a conversation alert, as its notification level allows: always, on mention, or never;
/// one-to-ones always by default.
fn alerts(conversation: &Conversation) -> bool {
    match conversation.notification_level {
        3 => false,
        2 => conversation.unread_mention,
        0 if conversation.kind != ConversationType::OneToOne => conversation.unread_mention,
        _ => true,
    }
}

thread_local! {
    /// A ringing call's missed-call words, by conversation, made when it starts to ring: who it was and when.
    static MISSED: RefCell<HashMap<String, (String, String)>> = RefCell::new(HashMap::new());
}

/// A call that rang here and was answered by no one: its notification becomes a missed call, saying when it rang
/// ("Missed call from Bob", "At 14:05").
fn missed_call(app: &gtk::Application, token: &str) {
    app.withdraw_notification(&format!("call-{token}"));
    let Some((title, body)) = MISSED.with(|missed| missed.borrow_mut().remove(token)) else { return };
    let missed = gio::Notification::new(&title);
    missed.set_body(Some(&body));
    missed.set_default_action_and_target_value("app.open-conversation", Some(&token.to_variant()));
    app.send_notification(Some(&format!("missed-{token}")), &missed);
}

/// How long the pointer rests over the list before rows waiting to move do (`Window::sort_rows`).
const POINTER_REST: Duration = Duration::from_secs(4);

/// A notification's id on the desktop, from the server's.
fn notification_id(id: i64) -> String {
    format!("notification-{id}")
}

/// "No Conversations Found", quiet, over "Search messages for ..." when a search matches no name.
fn no_match_row() -> gtk::ListBoxRow {
    let label = gtk::Label::builder().label("No Conversations Found").margin_top(18).margin_bottom(12).css_classes(["dim-label"]).build();
    let row = gtk::ListBoxRow::builder().child(&label).selectable(false).activatable(false).build();
    row.set_widget_name("vox:no-match");
    row
}

/// The app's own type for a conversation's row being dragged to reorder the list.
const CONVERSATION_MIME: &str = "application/x-vox-nubis-conversation";

/// A section's title in the conversation list: neither selectable nor activated.
fn section_header(title: &str, name: &str) -> gtk::ListBoxRow {
    let label = gtk::Label::builder().label(title).xalign(0.0).margin_start(10).margin_top(10).margin_bottom(4).css_classes(["caption-heading", "dim-label"]).build();
    let row = gtk::ListBoxRow::builder().child(&label).selectable(false).activatable(false).build();
    row.set_widget_name(name);
    row
}

/// A row at the list's foot that does something rather than open a conversation: an icon and a label.
struct FooterRow {
    row: gtk::ListBoxRow,
    label: gtk::Label,
    /// A count at its end, hidden until set.
    badge: gtk::Label,
}

fn footer_row(name: &str, icon: &str, dim: bool) -> FooterRow {
    let content = gtk::Box::builder().spacing(10).margin_top(10).margin_bottom(10).margin_start(8).build();
    let icon = gtk::Image::from_icon_name(icon);
    let label = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).xalign(0.0).hexpand(true).build();
    if dim {
        label.add_css_class("dim-label");
    }
    let badge = gtk::Label::builder().css_classes(["unread-badge"]).valign(gtk::Align::Center).margin_end(4).visible(false).build();
    content.append(&icon);
    content.append(&label);
    content.append(&badge);
    let row = gtk::ListBoxRow::builder().child(&content).build();
    row.set_widget_name(name);
    FooterRow { row, label, badge }
}

/// What a conversation's row shows, to redraw it only when that changed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowFace {
    name: String,
    preview: String,
    time: String,
    /// The last message is a call's start, end or miss, marked with an icon before the preview.
    call_event: bool,
    has_call: bool,
    favorite: bool,
    /// Archived, marked with an icon where a search shows it among the rest.
    archived: bool,
    unread: u32,
    mentioned: bool,
    /// The badge in the accent colour: a mention, or in the archive a one-to-one's message too, as those count
    /// there (`vox_core::conversations::needs_attention`).
    accent: bool,
    /// The other person's status, in a one-to-one.
    status: Option<String>,
}

/// A conversation's row in the list (DESIGN.md, "The main window"): the avatar with the other person's status dot in
/// a one-to-one, the name (bold while unread), a call's icon, a favourite's star, the time, the last message and the
/// unread badge. Kept across refreshes; [`ConversationRow::show`] changes what differs.
struct ConversationRow {
    row: gtk::ListBoxRow,
    avatar: adw::Avatar,
    status_dot: gtk::Box,
    name: gtk::Label,
    call: gtk::Image,
    star: gtk::Image,
    archived: gtk::Image,
    time: gtk::Label,
    preview_icon: gtk::Image,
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
        let name = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).hexpand(true).build();
        let call = gtk::Image::builder().icon_name("call-start-symbolic").tooltip_text("A call is on").css_classes(["accent"]).visible(false).build();
        let star = gtk::Image::builder().icon_name("starred-symbolic").pixel_size(12).tooltip_text("Favorite").css_classes(["dim-label"]).visible(false).build();
        let archived = gtk::Image::builder().icon_name("folder-symbolic").pixel_size(12).tooltip_text("Archived").css_classes(["dim-label"]).visible(false).build();
        let time = gtk::Label::builder().css_classes(["dim-label", "caption", "numeric"]).build();
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&name);
        top.append(&call);
        top.append(&star);
        top.append(&archived);
        top.append(&time);
        // A symbolic icon rather than an emoji before a call's events: the app's own marks draw without an emoji font.
        let preview_icon = gtk::Image::builder().icon_name("call-start-symbolic").pixel_size(12).css_classes(["dim-label"]).visible(false).build();
        let preview = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).hexpand(true).css_classes(["dim-label"]).build();
        let badge = gtk::Label::builder().css_classes(["unread-badge"]).valign(gtk::Align::Center).visible(false).build();
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let preview_line = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        preview_line.append(&preview_icon);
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
        Self { row, avatar, status_dot, name, call, star, archived, time, preview_icon, preview, badge, face: RefCell::new(None), avatar_key: RefCell::new(String::new()) }
    }

    /// Shows the conversation as it is now, changing only what differs from what the row shows.
    fn show(&self, window: &Rc<Window>, conversation: &Conversation, own_user: &str, archived_mark: bool) {
        let avatar_key = format!("{}:{}:{}", conversation.token, conversation.avatar_version, adw::StyleManager::default().is_dark());
        if *self.avatar_key.borrow() != avatar_key {
            self.avatar.set_text(Some(&conversation.display_name));
            window.load_conversation_avatar(conversation, &self.avatar);
            *self.avatar_key.borrow_mut() = avatar_key;
        }
        let face = RowFace {
            name: conversation.display_name.clone(),
            preview: vox_core::conversations::last_message_preview(conversation, own_user),
            time: util::short_time(conversation.last_activity),
            call_event: vox_core::conversations::last_message_is_call(conversation),
            has_call: conversation.has_call,
            favorite: conversation.is_favorite,
            archived: archived_mark,
            unread: conversation.unread_messages,
            mentioned: conversation.unread_mention,
            accent: conversation.unread_mention || (conversation.is_archived && conversation.unread_messages > 0 && vox_core::conversations::needs_attention(conversation)),
            status: conversation.status.clone().filter(|_| conversation.kind == ConversationType::OneToOne),
        };
        if self.face.borrow().as_ref() == Some(&face) {
            return;
        }
        self.avatar.set_text(Some(&face.name));
        self.name.set_label(&face.name);
        // Bold while unread, as other messengers mark what is new; normal weight once read.
        if face.unread > 0 {
            self.name.add_css_class("heading");
        } else {
            self.name.remove_css_class("heading");
        }
        self.call.set_visible(face.has_call);
        self.star.set_visible(face.favorite);
        self.archived.set_visible(face.archived);
        self.time.set_label(&face.time);
        self.preview.set_label(&face.preview);
        self.preview_icon.set_visible(face.call_event);
        self.badge.set_visible(face.unread > 0);
        self.badge.set_label(&face.unread.to_string());
        if face.accent {
            self.badge.add_css_class("mentioned");
        } else {
            self.badge.remove_css_class("mentioned");
        }
        let unread = vox_core::conversations::unread_words(face.unread, face.mentioned);
        self.badge.update_property(&[gtk::accessible::Property::Label(&unread)]);
        self.badge.set_tooltip_text(Some(&unread));
        util::show_status(&self.status_dot, face.status.as_deref());
        let mut label = vox_core::conversations::row_label(&face.name, &face.time, &face.preview, face.unread, face.mentioned, face.has_call);
        if face.archived {
            label.push_str(", archived");
        }
        self.row.update_property(&[gtk::accessible::Property::Label(&label)]);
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

/// How long telling the server that this client left a call may take before it counts as unconfirmed.
const LEAVE_DEADLINE: Duration = Duration::from_secs(8);

/// A leave's answer: confirmed, or why not. The server no longer knowing the session (404) is as good as confirmed:
/// it does not count this client in the call.
fn leave_outcome(answer: Result<vox_core::talk_api::Result<()>, tokio::time::error::Elapsed>) -> Result<(), LeaveFailure> {
    match answer {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) if error.status() == Some(404) => Ok(()),
        Ok(Err(error)) => {
            glib::g_info!("vox-nubis", "leaving the call: {error}");
            Err(LeaveFailure::of(&error))
        }
        Err(_) => Err(LeaveFailure::NoAnswer),
    }
}
