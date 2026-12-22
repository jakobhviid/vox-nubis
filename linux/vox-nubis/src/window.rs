//! The main window (DESIGN.md, "The main window"): sign-in, or the conversations beside the open one.

use crate::conversation::ConversationView;
use crate::tasks;
use crate::util;
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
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
    /// Unread counts already notified, by token.
    notified: HashMap<String, u32>,
    /// Conversations known to have a call, so a call is announced once.
    calls: HashMap<String, bool>,
    filter: String,
    refreshing: bool,
    show_archived: bool,
    /// The account's status as last fetched: do not disturb silences the sounds that respect it.
    own_status: Option<vox_core::talk_api::user_status::StatusType>,
    /// The newest message the open view marked read, by token: a list fetched before the mark landed shows it read
    /// all the same, so its badge does not come back for messages already read (or one's own).
    read_marks: HashMap<String, ReadMark>,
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
    /// The rows' names in the order last shown, to sort again only when it changed.
    shown_order: RefCell<Vec<String>>,
    /// The open conversation whose row was last selected.
    selection_for: RefCell<Option<String>>,
    favorites_header: gtk::ListBoxRow,
    conversations_header: gtk::ListBoxRow,
    /// "Search messages for ...", under the list while its search filters names.
    search_row: FooterRow,
    /// The archived conversations' row at the foot, or the way back from them.
    archived_row: FooterRow,
    content: adw::NavigationPage,
    account_avatar: adw::Avatar,
    /// The account at the sidebar's foot: its name, and its status with the status message.
    account_name: gtk::Label,
    account_status: gtk::Label,
    /// Who is signed in, at the top of the account's menu: the name and `login@server`.
    account_card_name: gtk::Label,
    account_card_address: gtk::Label,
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
            account_card_address: gtk::Label::builder().xalign(0.0).css_classes(["caption", "dim-label"]).build(),
            search_bar: gtk::SearchBar::new(),
            search_entry: gtk::SearchEntry::builder().placeholder_text("Search conversations").hexpand(true).build(),
            toasts,
            store,
            controls: RefCell::new(CallControls::default()),
            call: RefCell::new(None),
            leaves: RefCell::new(HashMap::new()),
            breakout: RefCell::new(Default::default()),
            suspended: RefCell::new(None),
            state: RefCell::new(State { session: None, list: ConversationList::default(), open: None, avatars: HashMap::new(), notified: HashMap::new(), calls: HashMap::new(), filter: String::new(), refreshing: false, show_archived: false, own_status: None, read_marks: HashMap::new() }),
            rows: RefCell::new(HashMap::new()),
            positions: Rc::new(RefCell::new(HashMap::new())),
            shown_order: RefCell::new(Vec::new()),
            selection_for: RefCell::new(None),
            favorites_header: section_header("Favorites", "vox:header:favorites"),
            conversations_header: section_header("Conversations", "vox:header:conversations"),
            search_row: footer_row("vox:search-messages", "system-search-symbolic", false),
            archived_row: footer_row("vox:archived", "folder-symbolic", true),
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
        header.set_title_widget(Some(&adw::WindowTitle::new(product::NAME, "")));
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
        let scrolled = gtk::ScrolledWindow::builder().child(&self.list_box).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build();
        let sidebar_box = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sidebar_box.append(&self.search_bar);
        sidebar_box.append(&scrolled);
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_top_bar(&header);
        sidebar_view.set_content(Some(&sidebar_box));
        sidebar_view.add_bottom_bar(&self.account_foot());
        self.split.set_sidebar(Some(&adw::NavigationPage::new(&sidebar_view, "Conversations")));
        self.split.set_content(Some(&self.content));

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
                    let showing = this.state.borrow().show_archived;
                    this.state.borrow_mut().show_archived = !showing;
                    this.render_list();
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
                let client = session.client.clone();
                tasks::run(async move { client.set_status(status).await.map(|_| ()) }, glib::clone!(
                    #[weak]
                    this,
                    move |result| {
                        if let Err(error) = result {
                            this.toast(&error.to_string());
                        }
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
        // An incoming call's Answer, and Answer with Video.
        for (name, video) in [("join-call", false), ("join-call-video", true)] {
            let join = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            join.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, parameter| {
                    if let Some(token) = parameter.and_then(|value| value.get::<String>()) {
                        this.join_call(&token, video);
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
    /// A call this client is in elsewhere is hung up first: one call at a time.
    pub fn start_call(self: &Rc<Self>, session: Session, conversation: Conversation, video: bool) {
        let token = conversation.token.clone();
        let _ = crate::sounds::stop_ringing(&token);
        if let Some(app) = self.window.application() {
            app.withdraw_notification(&format!("call-{token}"));
        }
        let consent = crate::call_window::needs_consent(&session, &conversation);
        let start = self.controls.borrow_mut().start(&token, consent);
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
                let window = crate::call_window::CallWindow::start(self, generation, session, conversation, video);
                *self.call.borrow_mut() = Some(window);
            }
        }
        self.refresh_call_buttons();
    }

    /// Joins a conversation's call by its token (an incoming call's Join, or Join with Video): opens the
    /// conversation and joins.
    /// With the window closed into the background, the call's window opens alone, as answering a phone shows the
    /// call rather than the app.
    pub fn join_call(self: &Rc<Self>, token: &str, video: bool) {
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
        self.start_call(session, conversation, video);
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

    /// The person agreed to being recorded: joining the call of `generation` goes on, unless it was hung up.
    pub fn call_agreed(self: &Rc<Self>, generation: Generation) -> bool {
        let current = self.controls.borrow_mut().agreed(generation);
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

    /// The conversations whose call this client is in (at most one).
    pub fn open_calls(&self) -> Vec<String> {
        self.controls.borrow().current().filter(|(_, _, phase)| phase.is_active()).map(|(token, _, _)| token.to_string()).into_iter().collect()
    }

    /// Every conversation in the list, archived or not.
    /// Closes the open conversation's view, back to the empty one and the list.
    pub fn close_conversation(&self) {
        let open = self.state.borrow_mut().open.take();
        if let Some((_, view)) = open {
            view.close();
        }
        self.content.set_title(product::NAME);
        self.content.set_child(Some(&empty_content()));
        self.split.set_show_content(false);
        self.list_box.unselect_all();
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
        self.state.borrow_mut().list.upsert(conversation);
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
        let ringing = state.list.ordered().into_iter().find(|conversation| ringing_tokens.contains(&conversation.token)).map(|conversation| {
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
        vox_linux::tray::View {
            signed_in: state.session.as_ref().map(|session| session.account.display_name.clone()),
            status: status.into(),
            unread: state.list.ordered().into_iter().any(|conversation| conversation.unread_messages > 0 && alerts(conversation)),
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
        let body = if crate::tray::is_shown() {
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
    /// menu, upward: who is signed in, the status, Preferences, Keyboard Shortcuts, About, and Sign Out.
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
            details.append(&self.account_card_address);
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
                    this.account_card_address.set_label(&format!("{}@{}", session.account.login_name, host_of(&session.account.server)));
                    this.show_own_status(None, None);
                    this.load_account_avatar(&session);
                    this.state.borrow_mut().session = Some(session);
                    this.stack.set_visible_child_name("main");
                    this.refresh();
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
                    this.toast(&format!("Cannot reach the server: {error}"));
                    this.stack.set_visible_child_name("main");
                    glib::timeout_add_seconds_local_once(10, glib::clone!(
                        #[weak]
                        this,
                        move || this.start()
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
        {
            let mut state = self.state.borrow_mut();
            if state.refreshing {
                return;
            }
            state.refreshing = true;
        }
        let now = vox_core::now_seconds();
        let since = self.state.borrow().list.next_since(now);
        let list = self.controls.borrow_mut().list_requested();
        let client = session.client.clone();
        tasks::run(async move { client.conversations(since).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                this.state.borrow_mut().refreshing = false;
                match result {
                    Ok(fetched) => {
                        let changes = this.state.borrow_mut().list.apply(fetched, since, now);
                        this.keep_read_marks();
                        if changes.capabilities_changed {
                            this.refresh_capabilities();
                        }
                        // The open conversation is gone (deleted, left, or the account removed): its view closes.
                        let open = this.state.borrow().open.as_ref().map(|(token, _)| token.clone());
                        if open.is_some_and(|token| changes.removed.contains(&token)) {
                            this.close_conversation();
                        }
                        this.notify_unread();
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
                        }
                    }
                }
            }
        ));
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
        tasks::run(async move { client.own_status().await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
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
        tasks::run(async move { client.capabilities().await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if let (Ok(capabilities), Some(session)) = (result, this.state.borrow_mut().session.as_mut()) {
                    session.capabilities = capabilities;
                }
            }
        ));
    }

    /// A notification for each conversation whose unread count grew, unless it is the one open in a focused window.
    fn notify_unread(self: &Rc<Self>) {
        if !self.store.settings().notifications {
            return;
        }
        let app = self.window.application();
        let focused_token = if self.window.is_active() { self.state.borrow().open.as_ref().map(|(token, _)| token.clone()) } else { None };
        let mut state = self.state.borrow_mut();
        let first_time = state.notified.is_empty();
        let conversations: Vec<Conversation> = state.list.ordered().into_iter().cloned().collect();
        let mut alerted = false;
        // An important conversation sounds even through do not disturb, as Talk means "important".
        let mut important = false;
        for conversation in conversations {
            let previous = state.notified.insert(conversation.token.clone(), conversation.unread_messages).unwrap_or(0);
            if first_time || conversation.unread_messages <= previous || !alerts(&conversation) || focused_token.as_deref() == Some(&conversation.token) {
                continue;
            }
            let Some(app) = &app else { continue };
            let notification = gio::Notification::new(&conversation.display_name);
            if let Some(message) = &conversation.last_message {
                let text = vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters);
                let body = if conversation.kind == ConversationType::OneToOne { text } else { format!("{}: {text}", message.actor_display_name) };
                notification.set_body(Some(&body));
            }
            // Important conversations notify on Do not disturb too: GNOME shows urgent notifications then.
            if conversation.is_important {
                notification.set_priority(gio::NotificationPriority::Urgent);
            }
            notification.set_default_action_and_target_value("app.open-conversation", Some(&conversation.token.to_variant()));
            app.send_notification(Some(&format!("conversation-{}", conversation.token)), &notification);
            alerted = true;
            important |= conversation.is_important;
        }
        // One sound for however many conversations alerted at once.
        let choice = vox_core::sounds::SoundChoice::parse(&self.store.settings().message_sound);
        let plays = choice.plays(state.own_status) || (important && choice != vox_core::sounds::SoundChoice::Never);
        if alerted && plays {
            crate::sounds::play_message();
        }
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
        let conversations: Vec<Conversation> = state.list.ordered().into_iter().cloned().collect();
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
            notification.set_body(announcement.notification_body().as_deref());
            notification.set_priority(gio::NotificationPriority::Urgent);
            // The conversation's picture, where the list has fetched it.
            if let Some(texture) = state.avatars.get(&format!("{}:{}", conversation.token, conversation.avatar_version)) {
                notification.set_icon(&gio::BytesIcon::new(&texture.save_to_png_bytes()));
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
    fn render_list(self: &Rc<Self>) {
        let selected = self.state.borrow().open.as_ref().map(|(token, _)| token.clone());
        let order = self.sort_order();
        let (conversations, filter, archived_count, show_archived) = {
            let state = self.state.borrow();
            let list = if state.show_archived { state.list.archived() } else { state.list.ordered_by(order, &self.manual_order()) };
            (list.into_iter().cloned().collect::<Vec<_>>(), state.filter.clone(), state.list.archived().len(), state.show_archived)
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
        let sections = !show_archived && shown.iter().any(|conversation| conversation.is_favorite) && shown.iter().any(|conversation| !conversation.is_favorite);
        let mut wanted: Vec<gtk::ListBoxRow> = Vec::new();
        let mut in_favorites = None;
        for conversation in &shown {
            if sections && in_favorites != Some(conversation.is_favorite) {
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
            row.show(self, conversation, &own_user);
            wanted.push(row.row.clone());
        }
        // Searching names, the messages can be searched too (Ctrl+Shift+F), the term carried over.
        if !filter.is_empty() {
            self.search_row.label.set_label(&format!("Search messages for \u{201c}{}\u{201d}", self.search_entry.text()));
            wanted.push(self.search_row.row.clone());
        }
        // The archived conversations sit behind a row at the foot (and a row back from them).
        if archived_count > 0 || show_archived {
            self.archived_row.label.set_label(&if show_archived { "Back to Conversations".to_string() } else { format!("Archived Conversations ({archived_count})") });
            self.archived_row.icon.set_icon_name(Some(if show_archived { "go-previous-symbolic" } else { "folder-symbolic" }));
            wanted.push(self.archived_row.row.clone());
        }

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
        *self.positions.borrow_mut() = names.iter().enumerate().map(|(place, name)| (name.clone(), place)).collect();
        let mut added = Vec::new();
        for row in &wanted {
            if row.parent().is_none() {
                self.list_box.append(row);
                added.push(row.clone());
            }
        }
        if *self.shown_order.borrow() != names {
            self.list_box.invalidate_sort();
            *self.shown_order.borrow_mut() = names;
        }
        // The open conversation's row is selected when it opens or comes back into the list (after a search), and
        // left alone otherwise: moving through the list with the keyboard moves the selection with the focus, and
        // selecting the open row again at each refresh would pull both back.
        let selected_row = selected.as_ref().and_then(|token| self.rows.borrow().get(token).map(|row| row.row.clone())).filter(|row| row.parent().is_some());
        let opened = *self.selection_for.borrow() != selected;
        match &selected_row {
            Some(row) if opened || added.contains(row) => self.list_box.select_row(Some(row)),
            None if opened => self.list_box.unselect_all(),
            _ => {}
        }
        *self.selection_for.borrow_mut() = selected;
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
            self.state.borrow().list.ordered().into_iter().filter(|conversation| conversation.unread_messages > 0).map(|conversation| conversation.token.clone()).collect();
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
        let Some(session) = self.session() else { return false };
        let Some(passed) = crate::message::Passed::parse(passed) else { return false };
        if passed.source_conversation() == token {
            return false;
        }
        let name = self.state.borrow().list.get(token).map(|conversation| conversation.display_name.clone()).unwrap_or_default();
        let (client, target) = (session.client.clone(), token.to_string());
        let (done, failed) = match &passed {
            crate::message::Passed::File { name: file, .. } => (format!("Shared {file} in {name}"), format!("Cannot share {file} in {name}")),
            crate::message::Passed::Message { .. } => (format!("Forwarded to {name}"), format!("Cannot forward to {name}")),
        };
        tasks::run(
            async move {
                use vox_core::talk_api::files::AttachmentMeta;
                match passed {
                    crate::message::Passed::File { path, .. } => {
                        client.share_existing_file(&target, &path, &AttachmentMeta { reference_id: vox_core::new_reference_id(), ..Default::default() }).await
                    }
                    crate::message::Passed::Message { author, text, .. } => {
                        let quoted = text.lines().map(|line| format!("> {line}")).collect::<Vec<_>>().join("\n");
                        let message = vox_core::talk_api::chat::SendMessage { message: format!("Forwarded from {author}:\n{quoted}"), reference_id: Some(vox_core::new_reference_id()), ..Default::default() };
                        client.send_message(&target, &message).await.map(|_| ())
                    }
                }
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
        type Work = Box<dyn FnOnce(Client, String) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send>>>;
        const LEVELS: [(&str, &str, NotificationLevel); 3] = [("always", "All Messages", NotificationLevel::Always), ("mention", "Mentions Only", NotificationLevel::Mention), ("never", "Off", NotificationLevel::Never)];
        let actions = gio::SimpleActionGroup::new();
        let menu = gio::Menu::new();
        let token = conversation.token.clone();
        // An item's request, then the whole list again, so a left conversation goes.
        let request = {
            let (weak, token) = (Rc::downgrade(self), token.clone());
            move |work: Work| {
                let (Some(this), token) = (weak.upgrade(), token.clone()) else { return };
                let Some(session) = this.session() else { return };
                tasks::run(work(session.client.clone(), token), glib::clone!(
                    #[weak]
                    this,
                    move |result| {
                        if let Err(error) = result {
                            this.toast(&error);
                        }
                        this.state.borrow_mut().list.force_full_refresh();
                        this.refresh();
                    }
                ));
            }
        };

        let first = gio::Menu::new();
        let read = gio::SimpleAction::new("read", None);
        if conversation.unread_messages > 0 {
            first.append(Some("Mark as Read"), Some("row.read"));
            let last = conversation.last_message.as_ref().map(|message| message.id).unwrap_or(0);
            let run = request.clone();
            read.connect_activate(move |_, _| run(Box::new(move |client, token| Box::pin(async move { client.mark_read(&token, last).await.map(|_| ()).map_err(|error| error.to_string()) }))));
        } else {
            first.append(Some("Mark as Unread"), Some("row.read"));
            let run = request.clone();
            let (weak, unread_token) = (Rc::downgrade(self), token.clone());
            read.connect_activate(move |_, _| {
                if let Some(this) = weak.upgrade() {
                    this.forget_read_mark(&unread_token);
                }
                run(Box::new(|client, token| Box::pin(async move { client.mark_unread(&token).await.map(|_| ()).map_err(|error| error.to_string()) })))
            });
        }
        actions.add_action(&read);
        first.append(Some("Favorite"), Some("row.favorite"));
        let favorite = gio::SimpleAction::new_stateful("favorite", None, &conversation.is_favorite.to_variant());
        let run = request.clone();
        favorite.connect_activate(move |action, _| {
            let favorite = !action.state().and_then(|state| state.get::<bool>()).unwrap_or(false);
            action.set_state(&favorite.to_variant());
            run(Box::new(move |client, token| Box::pin(async move { client.set_favorite(&token, favorite).await.map_err(|error| error.to_string()) })));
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
        let run = request.clone();
        notify.connect_activate(move |action, parameter| {
            let Some(key) = parameter.and_then(|parameter| parameter.get::<String>()) else { return };
            let Some((_, _, level)) = LEVELS.iter().find(|(known, _, _)| *known == key).copied() else { return };
            action.set_state(&key.to_variant());
            run(Box::new(move |client, token| Box::pin(async move { client.set_notification_level(&token, level).await.map(|_| ()).map_err(|error| error.to_string()) })));
        });
        actions.add_action(&notify);
        let notifications = gio::Menu::new();
        notifications.append_submenu(Some("Notifications"), &levels);
        menu.append_section(None, &notifications);
        let archiving_section = gio::Menu::new();
        let archive = !conversation.is_archived;
        archiving_section.append(Some(if archive { "Archive" } else { "Unarchive" }), Some("row.archive"));
        let archiving = gio::SimpleAction::new("archive", None);
        let run = request.clone();
        archiving.connect_activate(move |_, _| run(Box::new(move |client, token| Box::pin(async move { client.set_archived(&token, archive).await.map(|_| ()).map_err(|error| error.to_string()) }))));
        actions.add_action(&archiving);
        menu.append_section(None, &archiving_section);

        if conversation.can_leave_conversation {
            let danger = gio::Menu::new();
            danger.append(Some("Leave Conversation…"), Some("row.leave"));
            menu.append_section(None, &danger);
            let leave = gio::SimpleAction::new("leave", None);
            let (weak, run) = (Rc::downgrade(self), request.clone());
            leave.connect_activate(move |_, _| {
                let Some(this) = weak.upgrade() else { return };
                let dialog = adw::AlertDialog::new(Some("Leave Conversation?"), Some("You can only come back if someone adds you, or it is open to join."));
                dialog.add_responses(&[("cancel", "Cancel"), ("leave", "Leave")]);
                dialog.set_response_appearance("leave", adw::ResponseAppearance::Destructive);
                dialog.set_default_response(Some("cancel"));
                let run = run.clone();
                dialog.connect_response(Some("leave"), move |_, _| run(Box::new(|client, token| Box::pin(async move { client.remove_self(&token).await.map_err(|error| error.to_string()) }))));
                dialog.present(Some(&this.window));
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
        self.content.set_title(&conversation.display_name);
        self.content.set_child(Some(view.widget()));
        self.state.borrow_mut().open = Some((token.to_string(), view.clone()));
        self.split.set_show_content(true);
        view.focus_composer();
        // Opened from elsewhere (a notification, a search): its row is the selected one.
        let mut index = 0;
        while let Some(row) = self.list_box.row_at_index(index) {
            if row.widget_name() == token {
                self.list_box.select_row(Some(&row));
                break;
            }
            index += 1;
        }
        // Opening it reads it: the badge goes at once, the server learns when the view marks it read.
        if let Some(app) = self.window.application() {
            app.withdraw_notification(&format!("conversation-{token}"));
        }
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
        self.state.borrow_mut().notified.clear();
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
        self.state.borrow_mut().list.upsert(conversation.clone());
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
            let Some(mut conversation) = state.list.get(token).cloned() else { return };
            if !mark.lowers(&conversation) {
                return;
            }
            mark.apply(&mut conversation);
            state.notified.insert(token.to_string(), conversation.unread_messages);
            state.list.upsert(conversation);
            true
        };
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
        {
            let mut state = self.state.borrow_mut();
            state.notified.insert(token.to_string(), conversation.unread_messages);
            state.list.upsert(conversation);
        }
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

    /// A list may have been answered before the server took a read mark the open view set: where it has nothing
    /// newer than the timeline had, the timeline's count holds. Marks of conversations no longer open are dropped, as
    /// the server has them by then.
    fn keep_read_marks(&self) {
        let mut state = self.state.borrow_mut();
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

/// A server's host (and port, where it has one) from its address, for saying where an account is.
fn host_of(server: &str) -> String {
    url::Url::parse(server).ok().and_then(|url| url.host_str().map(|host| match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    })).unwrap_or_else(|| server.to_string())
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
    icon: gtk::Image,
    label: gtk::Label,
}

fn footer_row(name: &str, icon: &str, dim: bool) -> FooterRow {
    let content = gtk::Box::builder().spacing(10).margin_top(10).margin_bottom(10).margin_start(8).build();
    let icon = gtk::Image::from_icon_name(icon);
    let label = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).build();
    if dim {
        label.add_css_class("dim-label");
    }
    content.append(&icon);
    content.append(&label);
    let row = gtk::ListBoxRow::builder().child(&content).build();
    row.set_widget_name(name);
    FooterRow { row, icon, label }
}

/// What a conversation's row shows, to redraw it only when that changed.
#[derive(Clone, Debug, PartialEq, Eq)]
struct RowFace {
    name: String,
    preview: String,
    time: String,
    has_call: bool,
    favorite: bool,
    unread: u32,
    mentioned: bool,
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
    time: gtk::Label,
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
        let time = gtk::Label::builder().css_classes(["dim-label", "caption", "numeric"]).build();
        let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        top.append(&name);
        top.append(&call);
        top.append(&star);
        top.append(&time);
        let preview = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).hexpand(true).css_classes(["dim-label"]).build();
        let badge = gtk::Label::builder().css_classes(["unread-badge"]).valign(gtk::Align::Center).visible(false).build();
        let bottom = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        bottom.append(&preview);
        bottom.append(&badge);
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.append(&top);
        text.append(&bottom);
        let content = gtk::Box::builder().spacing(10).margin_top(6).margin_bottom(6).margin_start(4).margin_end(4).build();
        content.append(&avatar_overlay);
        content.append(&text);
        let row = gtk::ListBoxRow::builder().child(&content).build();
        row.set_widget_name(token);
        Self { row, avatar, status_dot, name, call, star, time, preview, badge, face: RefCell::new(None), avatar_key: RefCell::new(String::new()) }
    }

    /// Shows the conversation as it is now, changing only what differs from what the row shows.
    fn show(&self, window: &Rc<Window>, conversation: &Conversation, own_user: &str) {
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
            has_call: conversation.has_call,
            favorite: conversation.is_favorite,
            unread: conversation.unread_messages,
            mentioned: conversation.unread_mention,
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
        self.time.set_label(&face.time);
        self.preview.set_label(&face.preview);
        self.badge.set_visible(face.unread > 0);
        self.badge.set_label(&face.unread.to_string());
        if face.mentioned {
            self.badge.add_css_class("mentioned");
        } else {
            self.badge.remove_css_class("mentioned");
        }
        let unread = vox_core::conversations::unread_words(face.unread, face.mentioned);
        self.badge.update_property(&[gtk::accessible::Property::Label(&unread)]);
        self.badge.set_tooltip_text(Some(&unread));
        util::show_status(&self.status_dot, face.status.as_deref());
        let label = vox_core::conversations::row_label(&face.name, &face.time, &face.preview, face.unread, face.mentioned, face.has_call);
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
