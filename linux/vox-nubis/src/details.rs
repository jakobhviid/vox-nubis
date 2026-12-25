//! The conversation's details (DESIGN.md, "The conversation details"): a panel at the end of the open conversation,
//! as Fractal's room details and Talk's web client's sidebar have it. An `AdwOverlaySplitView` holds the
//! conversation as its content and the panel as its sidebar, which narrow windows show over the conversation. The
//! panel is an `AdwNavigationView`: its first page has the conversation's avatar, name and description, its
//! notifications, rows that push Participants, Shared Items and, for moderators, Conversation Settings, and at its
//! foot Archive Conversation beside Leave Conversation (a member's link while guests may join above them).
//!
//! Nothing editable takes the focus when the panel opens: the name and description change on a page of their own,
//! which saves only with its Save button. The picture changes from a button on the avatar, as Fractal's room
//! details have it, at once: a file is cropped to a square first, because Talk refuses any other shape.

use vox_core::talk_api::IntentTicket;
use crate::conversation::ConversationView;
use crate::people_picker::{Mode, Options, PeoplePicker};
use crate::tasks;
use crate::util;
use crate::window::{Session, Window};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::{Rc, Weak};
use vox_core::details::{Offers, EXPIRATIONS, LEVELS, LISTABLE, PERMISSIONS};
use vox_core::shared_items::{self, Content, Item};
use vox_core::talk_api::chat::SharedKind;
use vox_core::talk_api::conversations::{permissions, Conversation, ConversationType, NotificationLevel};
use vox_core::talk_api::participants::{Ban, Participant, PermissionMethod};
use vox_core::talk_api::Client;
use vox_core::i18n::{fill, to_translate, tr, tr_n};

/// The colours an emoji picture may have behind it, after GNOME's accent colours; Talk takes six hex digits.
const EMOJI_COLORS: [(&str, &str); 9] = [
    // Translators: colours behind an emoji used as a conversation's picture, after GNOME's accent colours. Use the
    // names GNOME's Settings gives them.
    (to_translate("Blue"), "3584e4"),
    (to_translate("Teal"), "2190a4"),
    (to_translate("Green"), "3a944a"),
    (to_translate("Yellow"), "c88800"),
    (to_translate("Orange"), "ed5b00"),
    (to_translate("Red"), "e62d42"),
    (to_translate("Pink"), "d56199"),
    (to_translate("Purple"), "9141ac"),
    (to_translate("Slate"), "6f8396"),
];

/// A change to make on the server, given the client and the conversation's token.
type Work = std::pin::Pin<Box<dyn Future<Output = vox_core::talk_api::Result<()>> + Send>>;

/// The longest description, in characters, that stays centred under the name: about two lines of the panel.
const SHORT_DESCRIPTION: usize = 70;

/// How many lines a long description shows until Show More.
const DESCRIPTION_LINES: i32 = 4;

/// How many of each kind the overview of shared items shows.
const OVERVIEW_LIMIT: u32 = 7;
/// How many items one page of a kind brings.
const PAGE_LIMIT: u32 = 50;

/// What the panel's pages are built for; when it changes (a moderator demoted, say), they are built again.
#[derive(Clone, PartialEq)]
struct Shape {
    moderator: bool,
    kind: ConversationType,
    can_leave: bool,
    can_delete: bool,
}

impl Shape {
    /// A public conversation is shaped as a group: allowing guests or not changes rows, not pages, so the page the
    /// switch is on stays open.
    fn of(conversation: &Conversation) -> Self {
        let kind = if conversation.kind == ConversationType::Public { ConversationType::Group } else { conversation.kind };
        Self { moderator: conversation.participant_type.is_moderator(), kind, can_leave: conversation.can_leave_conversation, can_delete: conversation.can_delete_conversation }
    }
}

/// The rows that show the conversation's state, filled again whenever it changes.
#[derive(Default)]
struct Rows {
    avatar: Option<adw::Avatar>,
    name: Option<gtk::Label>,
    description: Option<gtk::Label>,
    /// Show More or Show Less under a long description, which is otherwise clamped to a few lines.
    description_more: Option<gtk::Button>,
    /// The description in full, which a clamped label does not show.
    description_full: Rc<RefCell<String>>,
    notifications: Option<adw::ComboRow>,
    calls: Option<adw::SwitchRow>,
    participants: Option<adw::ActionRow>,
    /// Threads, with the count of new replies in its threads (`crate::threads_panel`).
    threads: Option<adw::ActionRow>,
    threads_count: Option<gtk::Label>,
    read_only: Option<adw::SwitchRow>,
    expiration: Option<adw::ComboRow>,
    lobby: Option<adw::SwitchRow>,
    lobby_time: Option<adw::ActionRow>,
    lobby_time_clear: Option<gtk::Button>,
    mentions: Option<adw::SwitchRow>,
    remove_picture: Option<gio::SimpleAction>,
    important: Option<adw::SwitchRow>,
    sensitive: Option<adw::SwitchRow>,
    archived: Option<adw::ButtonRow>,
    guests: Option<adw::SwitchRow>,
    password: Option<adw::ActionRow>,
    password_set: Option<gtk::Button>,
    password_remove: Option<gtk::Button>,
    link: Option<adw::ActionRow>,
    /// The first page's group holding a member's link, shown with it.
    member_link: Option<adw::PreferencesGroup>,
    listable: Option<adw::ComboRow>,
}

pub struct Details {
    view: Weak<ConversationView>,
    window: Weak<Window>,
    session: Session,
    token: String,
    conversation: RefCell<Conversation>,
    bin: adw::BreakpointBin,
    split: adw::OverlaySplitView,
    navigation: adw::NavigationView,
    shape: RefCell<Option<Shape>>,
    rows: RefCell<Rows>,
    /// While the conversation's state is put into the rows, their handlers send nothing.
    filling: Cell<bool>,
    /// The participants' avatars shown, with whose they are, loaded again when the style turns light or dark.
    participant_avatars: RefCell<Vec<(glib::WeakRef<adw::Avatar>, String)>>,
    /// The participants asked for so far: only the latest answer is shown, so one asked for before a change and
    /// answered after it does not undo it.
    participants_asked: Cell<u64>,
    /// Add People… from Go To: the Add People page opens once the participants are in.
    add_when_loaded: Cell<bool>,
    /// The participants in the call shown, by their sessions, with a raised hand and its number in the order raised
    /// (this client's call's, `CallWindow::hand_positions`).
    hand_marks: RefCell<Vec<(Vec<String>, gtk::Box, gtk::Label)>>,
}

/// The panel's width on every page: room for Shared Items' three thumbnails across.
const PANEL_WIDTH: f64 = 340.0;

thread_local! {
    /// Whether the panel was last open in a wide window, so the next conversation opens with it.
    static WAS_OPEN: Cell<bool> = const { Cell::new(false) };
}

impl Details {
    /// The panel beside `content` (the conversation's own view).
    pub fn new(view: &Rc<ConversationView>, window: Weak<Window>, conversation: &Conversation, content: &impl IsA<gtk::Widget>) -> Rc<Self> {
        let split = adw::OverlaySplitView::builder()
            .sidebar_position(gtk::PackType::End)
            // One width for every page, so the conversation beside it does not move as pages are pushed.
            .min_sidebar_width(PANEL_WIDTH)
            .max_sidebar_width(PANEL_WIDTH)
            .show_sidebar(WAS_OPEN.with(Cell::get))
            .pin_sidebar(true)
            .content(content)
            .build();
        let navigation = adw::NavigationView::new();
        split.set_sidebar(Some(&navigation));
        // Narrower than this, the conversation keeps the whole width and the panel opens over it.
        let bin = adw::BreakpointBin::builder().child(&split).width_request(360).height_request(294).build();
        let breakpoint = adw::Breakpoint::new(adw::BreakpointCondition::parse("max-width: 720sp").expect("a valid condition"));
        breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
        bin.add_breakpoint(breakpoint);
        let this = Rc::new(Details {
            view: Rc::downgrade(view),
            window,
            session: view.session.clone(),
            token: view.token.clone(),
            conversation: RefCell::new(conversation.clone()),
            bin,
            split,
            navigation,
            shape: RefCell::new(None),
            rows: RefCell::new(Rows::default()),
            filling: Cell::new(false),
            participant_avatars: RefCell::new(Vec::new()),
            participants_asked: Cell::new(0),
            add_when_loaded: Cell::new(false),
            hand_marks: RefCell::new(Vec::new()),
        });
        this.rebuild();

        // F9 shows and hides it, wherever the focus is in the window (GNOME's key for a window's side pane).
        let shortcuts = gtk::ShortcutController::new();
        shortcuts.set_scope(gtk::ShortcutScope::Managed);
        shortcuts.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("F9"),
            Some(gtk::CallbackAction::new(glib::clone!(
                #[weak(rename_to = this)]
                this,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, _| {
                    this.toggle();
                    glib::Propagation::Stop
                }
            ))),
        ));
        this.bin.add_controller(shortcuts);
        // Escape on the first page closes the panel where it covers the conversation; deeper, it goes back a page.
        let escape = gtk::ShortcutController::new();
        escape.add_shortcut(gtk::Shortcut::new(
            gtk::ShortcutTrigger::parse_string("Escape"),
            Some(gtk::CallbackAction::new(glib::clone!(
                #[weak(rename_to = this)]
                this,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, _| {
                    let at_root = this.navigation.navigation_stack().n_items() <= 1;
                    if at_root && this.split.is_collapsed() && this.split.shows_sidebar() {
                        this.split.set_show_sidebar(false);
                        return glib::Propagation::Stop;
                    }
                    glib::Propagation::Proceed
                }
            ))),
        ));
        this.navigation.add_controller(escape);

        this.split.connect_show_sidebar_notify(glib::clone!(
            #[weak(rename_to = this)]
            this,
            move |split| {
                if split.shows_sidebar() {
                    this.load_participant_count();
                }
                if !split.is_collapsed() {
                    WAS_OPEN.with(|open| open.set(split.shows_sidebar()));
                }
            }
        ));
        // Narrowed, the panel closes rather than cover the conversation; widened, it comes back if it was open.
        this.split.connect_collapsed_notify(|split| split.set_show_sidebar(!split.is_collapsed() && WAS_OPEN.with(Cell::get)));
        this
    }

    pub fn widget(&self) -> &adw::BreakpointBin {
        &self.bin
    }

    pub fn split(&self) -> &adw::OverlaySplitView {
        &self.split
    }

    /// The panel's pages, where the threads are pushed (`crate::threads_panel`).
    pub fn navigation(&self) -> &adw::NavigationView {
        &self.navigation
    }

    /// The Threads row's count: the new replies in the conversation's threads, as the timeline counts them.
    pub fn set_thread_unread(&self, count: u32) {
        let rows = self.rows.borrow();
        if let Some(label) = &rows.threads_count {
            label.set_visible(count > 0);
            label.set_label(&if count > 99 { "99+".to_string() } else { count.to_string() });
        }
        if let Some(row) = &rows.threads {
            if count > 0 {
                row.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Description(&vox_core::threads::new_replies_line(count))]);
            } else {
                row.upcast_ref::<gtk::Widget>().reset_property(gtk::AccessibleProperty::Description);
            }
        }
    }

    pub fn show(&self) {
        self.split.set_show_sidebar(true);
    }

    pub fn toggle(&self) {
        self.split.set_show_sidebar(!self.split.shows_sidebar());
    }

    /// Rename Conversation… from Go To: the panel's edit dialog.
    pub fn rename(self: &Rc<Self>) {
        self.edit_dialog();
    }

    /// Add People… from Go To: the panel open on its Add People page, as the participants' Add People row opens it,
    /// once the participants are in (those already in are not offered).
    pub fn add_people(self: &Rc<Self>) {
        self.add_when_loaded.set(true);
        self.show();
        self.show_participants();
    }

    /// The notifications level from Go To (1 all messages, 2 mentions, 3 off), as the panel's row sets it.
    pub fn set_notifications(self: &Rc<Self>, level: u8) {
        let (client, token) = (self.client(), self.token.clone());
        self.act(async move { client.set_notification_level(&IntentTicket::person(), &token, NotificationLevel::from(level)).await }, |_| {});
    }

    /// Delete Conversation… from Go To: the panel's own confirmation, naming the conversation, as Go To may have
    /// been opened far from it.
    pub fn delete(self: &Rc<Self>) {
        let name = self.conversation.borrow().display_name.clone();
        // Translators: the question before deleting a conversation from Go To. {name} is the conversation's name.
        let heading = fill(tr("Delete “{name}”?"), &[("name", &name)]);
        self.confirm(&heading, tr("It is deleted for everyone, with its messages."), tr("Delete"), true, |client: Client, token: String| -> Work { Box::pin(async move { client.delete_conversation(&IntentTicket::person(), &token).await }) });
    }

    /// The conversation as it is now: the rows show it, and the pages are built again when what they offer changed.
    pub fn update(self: &Rc<Self>, conversation: &Conversation) {
        *self.conversation.borrow_mut() = conversation.clone();
        if self.shape.borrow().as_ref() != Some(&Shape::of(conversation)) {
            self.rebuild();
        } else {
            self.fill();
        }
    }

    fn toast(&self, text: &str) {
        if let Some(window) = self.window.upgrade() {
            window.toast(text);
        }
    }

    fn parent(&self) -> Option<gtk::Widget> {
        self.bin.root().map(|root| root.upcast())
    }

    /// Runs a change on the server: says why when it fails, then fetches the conversation list (whose answer comes
    /// back through [`Details::update`]) and calls `done`.
    fn act<T: Send + 'static>(self: &Rc<Self>, work: impl Future<Output = vox_core::talk_api::Result<T>> + Send + 'static, done: impl FnOnce(&Rc<Self>) + 'static) {
        tasks::run(work, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                this.settle(result.map(|value| Box::new(value) as Box<dyn std::any::Any>));
                done(&this);
            }
        ));
    }

    /// After a change: says why when it failed; the window takes the conversation as the change left it at once
    /// (`Window::apply_conversation`): the server's answer where it is the conversation (settings), else the
    /// conversation fetched again; then the list is fetched.
    fn settle(self: &Rc<Self>, result: vox_core::talk_api::Result<Box<dyn std::any::Any>>) {
        let window = self.window.upgrade();
        match result {
            Ok(value) => match (value.downcast::<Conversation>(), &window) {
                (Ok(conversation), Some(window)) => window.apply_conversation(*conversation),
                (Err(_), Some(window)) => {
                    let (client, token) = (self.client(), self.token.clone());
                    tasks::run(async move { client.conversation(&token).await }, glib::clone!(
                        #[weak]
                        window,
                        move |result| {
                            if let Ok(conversation) = result {
                                window.apply_conversation(conversation);
                            }
                        }
                    ));
                }
                _ => {}
            },
            // Talk's own words where it words the reason (a password the policy refuses), `vox_core::failure`.
            Err(error) => self.toast(&vox_core::failure::say(vox_core::failure::Action::ChangeSetting, &error)),
        }
        if let Some(window) = window {
            window.refresh();
        }
    }

    fn client(&self) -> Client {
        self.session.client.clone()
    }

    /// What the panel offers in the conversation as it is now (`vox_core::details::Offers`).
    fn offers(&self) -> Offers {
        Offers::of(&self.conversation.borrow(), &self.session.talk())
    }

    // The first page.

    fn rebuild(self: &Rc<Self>) {
        let conversation = self.conversation.borrow().clone();
        let shape = Shape::of(&conversation);
        *self.rows.borrow_mut() = Rows::default();
        *self.shape.borrow_mut() = Some(shape.clone());

        let page = adw::PreferencesPage::new();
        // The conversation itself: avatar, name, description.
        let about = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).halign(gtk::Align::Center).build();
        let offers = self.offers();
        let avatar = adw::Avatar::new(96, Some(&conversation.display_name), true);
        if offers.picture {
            about.append(&self.editable_avatar(&avatar));
        } else {
            avatar.set_margin_bottom(6);
            about.append(&avatar);
        }
        let name = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).css_classes(["title-2"]).build();
        about.append(&name);
        let description = gtk::Label::builder().wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).css_classes(["dim-label"]).build();
        about.append(&description);
        let full_description = Rc::new(RefCell::new(String::new()));
        // Translators: under a conversation's description that is longer than shown.
        let more = gtk::Button::builder().label(tr("Show More")).halign(gtk::Align::Start).css_classes(["flat", "small"]).visible(false).build();
        more.connect_clicked(glib::clone!(
            #[weak]
            description,
            #[strong]
            full_description,
            move |button| {
                let clamped = description.lines() > 0;
                show_description(&description, &full_description.borrow(), !clamped);
                button.set_label(if clamped { tr("Show Less") } else { tr("Show More") });
            }
        ));
        about.append(&more);
        if offers.edit {
            // Translators: opens a dialog to change a conversation's name, description and picture.
            let edit = gtk::Button::builder().label(tr("Edit…")).halign(gtk::Align::Center).margin_top(6).css_classes(["pill", "small"]).build();
            edit.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.edit_dialog()
            ));
            about.append(&edit);
        }
        let about_group = adw::PreferencesGroup::new();
        about_group.add(&about);
        page.add(&about_group);

        // What people open the panel for first, Participants and Shared Items, then Notifications.
        let sections = adw::PreferencesGroup::new();
        if offers.people {
            let participants = navigation_row(tr("Participants"), "system-users-symbolic");
            participants.connect_activated(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.show_participants()
            ));
            sections.add(&participants);
            self.rows.borrow_mut().participants = Some(participants);
        }
        // Threads where the server has them: the list and a thread pushed here, beside the conversation.
        if self.view.upgrade().is_some_and(|view| view.here().threads()) {
            // Translators: the row in a conversation's details that lists its threads.
            let threads = adw::ActionRow::builder().title(tr("Threads")).activatable(true).build();
            threads.add_prefix(&gtk::Image::from_icon_name("mail-reply-all-symbolic"));
            // The count of new replies before the arrow, in the jump button's accent badge.
            let count = gtk::Label::builder().css_classes(["jump-badge", "numeric"]).valign(gtk::Align::Center).visible(false).build();
            threads.add_suffix(&count);
            threads.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            threads.connect_activated(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    if let Some(view) = this.view.upgrade() {
                        crate::threads_panel::show(&view);
                    }
                }
            ));
            sections.add(&threads);
            let mut rows = self.rows.borrow_mut();
            rows.threads = Some(threads);
            rows.threads_count = Some(count);
        }
        // Translators: pictures, files, links and polls shared in a conversation.
        let shared = navigation_row(tr("Shared Items"), "folder-symbolic");
        shared.connect_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.show_shared_items()
        ));
        sections.add(&shared);
        // The moderators' part has a page of its own; a member has nothing there (a page for one row is a dead end),
        // so what they may do is on this page.
        if offers.moderation() {
            // Translators: the row in a conversation's details that opens the settings moderators change.
            let settings = navigation_row(tr("Conversation Settings"), "preferences-system-symbolic");
            settings.connect_activated(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    let page = this.settings_page();
                    this.navigation.push(&page);
                }
            ));
            sections.add(&settings);
        }
        page.add(&sections);

        if offers.people {
            let notifications = adw::PreferencesGroup::builder().title(tr("Notifications")).build();
            let labels: Vec<&str> = LEVELS.iter().map(|(label, _)| tr(label)).collect();
            // Translators: a conversation's notifications: which messages notify (All Messages, Mentions Only, Off).
            let level = adw::ComboRow::builder().title(tr("Messages")).model(&gtk::StringList::new(&labels)).build();
            level.connect_selected_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |row| {
                    if this.filling.get() {
                        return;
                    }
                    let Some((_, level)) = LEVELS.get(row.selected() as usize).copied() else { return };
                    let (client, token) = (this.client(), this.token.clone());
                    this.act(async move { client.set_notification_level(&IntentTicket::person(), &token, level).await }, |_| {});
                }
            ));
            if offers.level {
                notifications.add(&level);
                self.rows.borrow_mut().notifications = Some(level);
            }
            if offers.calls {
                let calls = adw::SwitchRow::builder().title(tr("Calls")).subtitle(tr("Ring when a call starts")).build();
                calls.connect_active_notify(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |row| {
                        if this.filling.get() {
                            return;
                        }
                        let (client, token, on) = (this.client(), this.token.clone(), row.is_active());
                        this.act(async move { client.set_call_notifications(&IntentTicket::person(), &token, on).await }, |_| {});
                    }
                ));
                notifications.add(&calls);
                self.rows.borrow_mut().calls = Some(calls);
            }
            let mut flags = false;
            if offers.important {
                // Translators: a conversation marked important notifies even when one's status is Do not disturb.
                let important = self.flag_row(tr("Important"), tr("Notify even on Do Not Disturb"), |client, token, on| Box::pin(async move { client.set_important(&IntentTicket::person(), &token, on).await.map(|_| ()) }));
                notifications.add(&important);
                self.rows.borrow_mut().important = Some(important);
                flags = true;
            }
            if offers.sensitive {
                // Translators: a conversation marked sensitive does not show its messages' text in notifications and
                // in the conversation list.
                let sensitive = self.flag_row(tr("Sensitive"), tr("Hide message previews in notifications and the list"), |client, token, on| Box::pin(async move { client.set_sensitive(&IntentTicket::person(), &token, on).await.map(|_| ()) }));
                notifications.add(&sensitive);
                self.rows.borrow_mut().sensitive = Some(sensitive);
                flags = true;
            }
            if flags || self.rows.borrow().notifications.is_some() || self.rows.borrow().calls.is_some() {
                page.add(&notifications);
            }
        }
        // A member's link while guests may join (moderators have it with Allow Guests, in Conversation Settings). Made
        // for any member of a group, shown only while it is open (`fill`): opening it changes rows, not pages.
        let member_of_group = !conversation.participant_type.is_moderator() && shape.kind == ConversationType::Group;
        if !offers.guests && (offers.link || member_of_group) {
            let guests = adw::PreferencesGroup::new();
            guests.add(&self.link_row());
            page.add(&guests);
            self.rows.borrow_mut().member_link = Some(guests);
        }
        // At the foot: Archive beside Leave (`Window::set_archived`, `Window::ask_to_leave`). Archiving tidies the
        // list and keeps the notifications as set above.
        if offers.archive || offers.leave {
            let foot = adw::PreferencesGroup::new();
            if offers.archive {
                let archive = adw::ButtonRow::builder().title(tr("Archive Conversation")).build();
                archive.connect_activated(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |_| {
                        let archived = this.conversation.borrow().is_archived;
                        if let Some(window) = this.window.upgrade() {
                            window.set_archived(&this.token, !archived, false);
                        }
                    }
                ));
                foot.add(&archive);
                self.rows.borrow_mut().archived = Some(archive);
            }
            if offers.leave {
                foot.add(&self.leave_row());
            }
            page.add(&foot);
        }

        {
            let mut rows = self.rows.borrow_mut();
            rows.avatar = Some(avatar);
            rows.name = Some(name);
            rows.description = Some(description);
            rows.description_more = Some(more);
            rows.description_full = full_description;
        }
        // The first page has nowhere to go back to: in a narrow window, the header would otherwise offer the window's
        // own way back to the conversation list.
        let root = navigation_page_with(tr("Conversation Details"), "details", &page, |header| header.set_show_back_button(false));
        self.navigation.replace(&[root]);
        self.fill();
        if self.split.shows_sidebar() {
            self.load_participant_count();
        }
    }

    /// Puts the conversation's state into the rows that show it.
    fn fill(self: &Rc<Self>) {
        let conversation = self.conversation.borrow().clone();
        self.filling.set(true);
        let rows = self.rows.borrow();
        if let Some(avatar) = &rows.avatar {
            avatar.set_text(Some(&conversation.display_name));
            // A removed picture goes back to the generated one, which the window does not load.
            if !conversation.is_custom_avatar && conversation.kind != ConversationType::OneToOne {
                avatar.set_custom_image(None::<&gdk::Paintable>);
            }
            if let Some(window) = self.window.upgrade() {
                window.load_conversation_avatar(&conversation, avatar);
            }
        }
        if let Some(name) = &rows.name {
            name.set_label(&conversation.display_name);
        }
        if let Some(description) = &rows.description {
            description.set_visible(!conversation.description.is_empty());
            // A line or two stays centred under the name; a longer description reads left-aligned, as a paragraph.
            let short = conversation.description.lines().count() <= 1 && conversation.description.chars().count() <= SHORT_DESCRIPTION;
            description.set_justify(if short { gtk::Justification::Center } else { gtk::Justification::Left });
            description.set_xalign(if short { 0.5 } else { 0.0 });
            description.set_halign(if short { gtk::Align::Center } else { gtk::Align::Fill });
            // Long, it is clamped to a few lines, so Participants and Shared Items stay in view, with Show More.
            *rows.description_full.borrow_mut() = conversation.description.clone();
            show_description(description, &conversation.description, !short);
            if let Some(more) = &rows.description_more {
                more.set_visible(!short);
                more.set_label(tr("Show More"));
            }
        }
        if let Some(row) = &rows.notifications {
            row.set_selected(vox_core::details::level_index(&conversation) as u32);
        }
        if let Some(row) = &rows.calls {
            row.set_active(conversation.notification_calls == 1);
        }
        if let Some(row) = &rows.read_only {
            row.set_active(conversation.read_only == 1);
        }
        if let Some(row) = &rows.expiration {
            row.set_selected(vox_core::details::expiration_index(conversation.message_expiration) as u32);
        }
        if let Some(row) = &rows.lobby {
            row.set_active(conversation.lobby_on());
        }
        if let Some(row) = &rows.lobby_time {
            row.set_visible(conversation.lobby_on());
            row.set_subtitle(&match conversation.lobby_opens_at() {
                // Translators: a conversation's lobby start time: {date} is a date and a time.
                Some(at) => fill(tr("Opens by itself on {date}"), &[("date", &util::date_and_time(at))]),
                None => tr("None: a moderator turns the lobby off").to_string(),
            });
        }
        if let Some(button) = &rows.lobby_time_clear {
            button.set_visible(conversation.lobby_opens_at().is_some());
        }
        if let Some(row) = &rows.mentions {
            row.set_active(conversation.mention_permissions == 1);
        }
        if let Some(action) = &rows.remove_picture {
            action.set_enabled(conversation.is_custom_avatar);
        }
        if let Some(row) = &rows.important {
            row.set_active(conversation.is_important);
        }
        if let Some(row) = &rows.sensitive {
            row.set_active(conversation.is_sensitive);
        }
        if let Some(row) = &rows.archived {
            // Translators: buttons in a conversation's details, beside Leave Conversation: out of the conversation
            // list into Archived, and back.
            row.set_title(if conversation.is_archived { tr("Unarchive Conversation") } else { tr("Archive Conversation") });
        }
        let public = conversation.kind == ConversationType::Public;
        if let Some(row) = &rows.guests {
            row.set_active(public);
        }
        if let Some(row) = &rows.password {
            row.set_visible(public);
            // Translators: the password guests type to join a conversation: whether one is set.
            row.set_subtitle(if conversation.has_password { tr("Set: guests type it to join") } else { tr("Not set") });
        }
        if let Some(button) = &rows.password_set {
            button.set_label(if conversation.has_password { tr("Change…") } else { tr("Set…") });
        }
        if let Some(button) = &rows.password_remove {
            button.set_visible(conversation.has_password && !self.offers().passwords_forced);
        }
        if let Some(row) = &rows.link {
            row.set_visible(public || conversation.participant_type.is_moderator());
        }
        if let Some(group) = &rows.member_link {
            group.set_visible(public);
        }
        if let Some(row) = &rows.listable {
            row.set_selected(LISTABLE.iter().position(|(_, scope)| *scope == conversation.listable).unwrap_or(0) as u32);
        }
        drop(rows);
        self.filling.set(false);
    }

    /// The Participants row's count, "5 people · 2 online".
    fn load_participant_count(self: &Rc<Self>) {
        if self.rows.borrow().participants.is_none() {
            return;
        }
        let (client, token) = (self.client(), self.token.clone());
        // The participants' page asked for them after this: its answer is the newer.
        let asked = self.participants_asked.get();
        tasks::run(async move { client.participants(&token, true).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                let Ok(participants) = result else { return };
                if this.participants_asked.get() != asked {
                    return;
                }
                this.participants_known(&participants);
            }
        ));
    }

    /// The participants as just fetched: the Participants row's count, and the conversation header's.
    fn participants_known(&self, participants: &[Participant]) {
        // The view shows the count in the header and passes it back here (`show_participant_summary`).
        match self.view.upgrade() {
            Some(view) => view.participants_known(participants),
            None => self.show_participant_summary(&vox_core::participants::summary(participants)),
        }
    }

    /// The Participants row's count, as the header has it, so the two never differ.
    pub fn show_participant_summary(&self, summary: &str) {
        if let Some(row) = &self.rows.borrow().participants {
            row.set_subtitle(summary);
        }
    }

    /// A switch for one of the account's own flags on the conversation (important, sensitive), sent as it is turned.
    fn flag_row(self: &Rc<Self>, title: &str, subtitle: &str, work: impl Fn(Client, String, bool) -> Work + 'static) -> adw::SwitchRow {
        let row = adw::SwitchRow::builder().title(title).subtitle(subtitle).build();
        row.connect_active_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |row| {
                if this.filling.get() {
                    return;
                }
                let future = work(this.client(), this.token.clone(), row.is_active());
                this.act(future, |_| {});
            }
        ));
        row
    }

    // The conversation's picture.

    /// The avatar with a button at its foot that changes the picture: an image file, an emoji on a colour, or back to
    /// the generated one.
    fn editable_avatar(self: &Rc<Self>, avatar: &adw::Avatar) -> gtk::Overlay {
        let menu = gio::Menu::new();
        let choose = gio::Menu::new();
        // Translators: a conversation's picture: an image, or an emoji on a colour.
        choose.append(Some(tr("Choose Image…")), Some("picture.image"));
        // Shown while the clipboard holds an image (`crate::clipboard`).
        let paste_item = gio::MenuItem::new(Some(tr("Paste from Clipboard")), Some("picture.paste"));
        paste_item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        choose.append_item(&paste_item);
        choose.append(Some(tr("Choose Emoji…")), Some("picture.emoji"));
        menu.append_section(None, &choose);
        let remove_section = gio::Menu::new();
        let remove_item = gio::MenuItem::new(Some(tr("Remove Picture")), Some("picture.remove"));
        remove_item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
        remove_section.append_item(&remove_item);
        menu.append_section(None, &remove_section);
        let button = gtk::MenuButton::builder()
            .icon_name("document-edit-symbolic")
            .tooltip_text(tr("Change Picture"))
            .menu_model(&menu)
            .halign(gtk::Align::End)
            .valign(gtk::Align::End)
            .css_classes(["circular"])
            .build();
        let overlay = gtk::Overlay::builder().child(avatar).halign(gtk::Align::Center).margin_bottom(6).build();
        overlay.add_overlay(&button);

        let group = gio::SimpleActionGroup::new();
        let image = gio::SimpleAction::new("image", None);
        image.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| this.choose_picture()
        ));
        group.add_action(&image);
        // The clipboard's image as the picture, as a dropped one is set.
        let paste = gio::SimpleAction::new("paste", None);
        paste.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                glib::spawn_future_local(glib::clone!(
                    #[weak]
                    this,
                    async move {
                        match crate::clipboard::read_image().await {
                            Some(crate::clipboard::Image::File(path)) => this.set_picture(PictureSource::File(path)),
                            Some(crate::clipboard::Image::Picture(texture)) => this.set_picture(PictureSource::Bytes(texture.save_to_png_bytes().to_vec())),
                            // Translators: a toast when Paste from Clipboard finds the copied picture gone or unreadable.
                            None => this.toast(tr("The copied picture cannot be read")),
                        }
                    }
                ));
            }
        ));
        group.add_action(&paste);
        let paste_weak = paste.downgrade();
        crate::clipboard::follow(move |holds| {
            let Some(paste) = paste_weak.upgrade() else { return false };
            paste.set_enabled(holds);
            true
        });
        let emoji = gio::SimpleAction::new("emoji", None);
        emoji.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                let page = this.emoji_page();
                this.navigation.push(&page);
            }
        ));
        group.add_action(&emoji);
        let remove = gio::SimpleAction::new("remove", None);
        remove.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                let (client, token) = (this.client(), this.token.clone());
                this.act(async move { client.delete_conversation_avatar(&IntentTicket::person(), &token).await }, |_| {});
            }
        ));
        group.add_action(&remove);
        overlay.insert_action_group("picture", Some(&group));
        self.rows.borrow_mut().remove_picture = Some(remove);
        self.accept_picture_drops(&overlay);
        overlay
    }

    /// An image file as the picture: GNOME's file chooser (the portal's, in a sandbox), then the middle square of
    /// the picture, upright and at most 512 pixels wide, uploaded as a PNG (`vox_core::pictures::square_avatar`).
    fn choose_picture(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        // Translators: the file chooser's filter for pictures.
        filter.set_name(Some(tr("Pictures")));
        for mime_type in ["image/png", "image/jpeg", "image/webp", "image/bmp"] {
            filter.add_mime_type(mime_type);
        }
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let dialog = gtk::FileDialog::builder().title(tr("Choose a Picture")).filters(&filters).default_filter(&filter).modal(true).build();
        let parent = self.bin.root().and_downcast::<gtk::Window>();
        dialog.open(parent.as_ref(), None::<&gio::Cancellable>, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                let Ok(file) = result else { return };
                let Some(path) = file.path() else { return this.toast(tr("Choose a picture on this computer")) };
                this.set_picture(PictureSource::File(path));
            }
        ));
    }

    /// A picture from a file or as image data (a drop) made the conversation's: its middle square, upright, at most
    /// 512 pixels wide, uploaded as a PNG.
    fn set_picture(self: &Rc<Self>, source: PictureSource) {
        let (client, token) = (self.client(), self.token.clone());
        self.act(
            async move {
                let local = |source: std::io::Error| vox_core::talk_api::Error::Local { what: "reading the picture", source };
                let square = tokio::task::spawn_blocking(move || {
                    let bytes = match source {
                        PictureSource::File(path) => std::fs::read(&path)?,
                        PictureSource::Bytes(bytes) => bytes,
                    };
                    Ok::<_, std::io::Error>(vox_core::pictures::square_avatar(&bytes))
                });
                let png = square.await.map_err(|error| local(std::io::Error::other(error)))?.map_err(local)?;
                let png = png.ok_or_else(|| local(std::io::Error::other("not a picture that can be read (PNG, JPEG, WebP or BMP)")))?;
                client.set_conversation_avatar(&IntentTicket::person(), &token, png, "image/png").await
            },
            |_| {},
        );
    }

    /// A picture dropped on the avatar becomes the conversation's (ROADMAP.md, "Drag and drop").
    fn accept_picture_drops(self: &Rc<Self>, overlay: &gtk::Overlay) {
        let target = gtk::DropTarget::new(glib::Type::INVALID, gtk::gdk::DragAction::COPY);
        target.set_types(&[gtk::gdk::FileList::static_type(), gtk::gdk::Texture::static_type()]);
        target.connect_drop(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                if let Ok(files) = value.get::<gtk::gdk::FileList>() {
                    let Some(path) = files.files().first().and_then(|file| file.path()) else { return false };
                    this.set_picture(PictureSource::File(path));
                    return true;
                }
                if let Ok(texture) = value.get::<gtk::gdk::Texture>() {
                    this.set_picture(PictureSource::Bytes(texture.save_to_png_bytes().to_vec()));
                    return true;
                }
                false
            }
        ));
        overlay.add_controller(target);
    }

    /// An emoji as the picture, on one of [`EMOJI_COLORS`] or Talk's default: a preview that opens GTK's emoji
    /// chooser, the colours under it, and Set.
    fn emoji_page(self: &Rc<Self>) -> adw::NavigationPage {
        let emoji: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let color: Rc<Cell<Option<&'static str>>> = Rc::new(Cell::new(None));

        let preview = gtk::DrawingArea::builder().content_width(96).content_height(96).build();
        preview.set_draw_func(glib::clone!(
            #[strong]
            color,
            move |area, cairo, width, height| draw_disc(area, cairo, width, height, color.get())
        ));
        let glyph = gtk::Label::builder().label("?").halign(gtk::Align::Center).valign(gtk::Align::Center).build();
        let attributes = gtk::pango::AttrList::new();
        attributes.insert(gtk::pango::AttrFloat::new_scale(3.0));
        glyph.set_attributes(Some(&attributes));
        let face = gtk::Overlay::builder().child(&preview).build();
        face.add_overlay(&glyph);
        let chooser = gtk::EmojiChooser::new();
        let pick = gtk::MenuButton::builder().child(&face).popover(&chooser).halign(gtk::Align::Center).tooltip_text(tr("Choose an Emoji")).css_classes(["flat", "circular"]).build();

        let page = adw::PreferencesPage::new();
        let face_group = adw::PreferencesGroup::builder().description(tr("Choose an emoji, then the colour behind it.")).build();
        face_group.add(&pick);
        page.add(&face_group);

        // Translators: the colour behind an emoji used as a conversation's picture.
        let colors_group = adw::PreferencesGroup::builder().title(tr("Background")).build();
        let swatches = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).homogeneous(true).min_children_per_line(5).max_children_per_line(10).row_spacing(6).column_spacing(6).build();
        let mut first: Option<gtk::ToggleButton> = None;
        // Translators: the colour Talk gives an emoji picture when none is chosen.
        let choices = std::iter::once((tr("Default"), None)).chain(EMOJI_COLORS.iter().map(|(name, hex)| (tr(name), Some(*hex))));
        for (name, hex) in choices {
            let disc = gtk::DrawingArea::builder().content_width(28).content_height(28).build();
            disc.set_draw_func(move |area, cairo, width, height| draw_disc(area, cairo, width, height, hex));
            // The chosen colour carries a check, as GNOME's accent colours do in Settings.
            let check = gtk::Image::builder().icon_name("object-select-symbolic").halign(gtk::Align::Center).valign(gtk::Align::Center).visible(first.is_none()).build();
            let mark = gtk::Overlay::builder().child(&disc).build();
            mark.add_overlay(&check);
            let swatch = gtk::ToggleButton::builder().child(&mark).tooltip_text(name).css_classes(["flat", "circular"]).active(first.is_none()).build();
            swatch.bind_property("active", &check, "visible").build();
            swatch.update_property(&[gtk::accessible::Property::Label(name)]);
            match &first {
                Some(first) => swatch.set_group(Some(first)),
                None => first = Some(swatch.clone()),
            }
            swatch.connect_toggled(glib::clone!(
                #[strong]
                color,
                #[weak]
                preview,
                move |swatch| {
                    if swatch.is_active() {
                        color.set(hex);
                        preview.queue_draw();
                    }
                }
            ));
            swatches.append(&swatch);
        }
        colors_group.add(&swatches);
        page.add(&colors_group);

        // Translators: sets the chosen emoji as the conversation's picture.
        let set = gtk::Button::builder().label(tr("Set")).sensitive(false).css_classes(["suggested-action"]).build();
        chooser.connect_emoji_picked(glib::clone!(
            #[strong]
            emoji,
            #[weak]
            glyph,
            #[weak]
            set,
            move |_, picked| {
                glyph.set_label(picked);
                *emoji.borrow_mut() = Some(picked.to_string());
                set.set_sensitive(true);
            }
        ));
        let navigation_page = navigation_page_with(tr("Emoji"), "emoji", &page, |header| header.pack_end(&set));
        set.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                let Some(picked) = emoji.borrow().clone() else { return };
                let (client, token, hex) = (this.client(), this.token.clone(), color.get());
                this.act(async move { client.set_emoji_avatar(&IntentTicket::person(), &token, &picked, hex).await }, |this| {
                    this.navigation.pop();
                });
            }
        ));
        // Opened to choose an emoji: the chooser opens with the page.
        navigation_page.connect_shown(move |_| pick.popup());
        navigation_page
    }

    /// The name and description in a dialog, as "Edit…" says (a row with an arrow slides in a page; a button with an
    /// ellipsis asks in a dialog), changed only by Save. The dialog stays open, with what was typed, where the server
    /// refuses, and says why there.
    fn edit_dialog(self: &Rc<Self>) {
        let conversation = self.conversation.borrow().clone();
        let page = adw::PreferencesPage::new();
        let group = adw::PreferencesGroup::new();
        let name = adw::EntryRow::builder().title(tr("Name")).text(&conversation.name).build();
        group.add(&name);
        page.add(&group);
        let description_group = adw::PreferencesGroup::builder().title(tr("Description")).build();
        let description = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).top_margin(12).bottom_margin(12).left_margin(12).right_margin(12).height_request(120).build();
        description.buffer().set_text(&conversation.description);
        description.add_css_class("inline");
        let frame = gtk::Frame::builder().child(&description).css_classes(["card"]).build();
        description_group.add(&frame);
        page.add(&description_group);
        let cancel = gtk::Button::builder().label(tr("Cancel")).build();
        let save = gtk::Button::builder().label(tr("Save")).css_classes(["suggested-action"]).build();
        let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
        header.pack_start(&cancel);
        header.pack_end(&save);
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&page));
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&toolbar));
        let dialog = adw::Dialog::builder().title(tr("Edit Conversation")).content_width(420).child(&toasts).default_widget(&save).build();
        cancel.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                dialog.close();
            }
        ));
        // The name has the focus as the dialog opens, selected as in GNOME's rename dialogs (a key replaces it, an
        // arrow keeps it), rather than Cancel, the first button.
        dialog.set_focus(Some(&name));
        save.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            name,
            #[weak]
            description,
            #[weak]
            dialog,
            #[weak]
            toasts,
            move |save| {
                let new_name = name.text().trim().to_string();
                let buffer = description.buffer();
                let new_description = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).trim().to_string();
                let client = this.client();
                let old = this.conversation.borrow().clone();
                save.set_sensitive(false);
                tasks::run(
                    async move { vox_core::details::edit(&client, &old, &new_name, &new_description).await },
                    glib::clone!(
                        #[weak]
                        this,
                        #[weak]
                        save,
                        move |result| match result {
                            Ok(()) => {
                                dialog.close();
                                this.settle(Ok(Box::new(())));
                            }
                            Err(error) => {
                                save.set_sensitive(true);
                                let why = vox_core::failure::say(vox_core::failure::Action::ChangeSetting, &error);
                                toasts.add_toast(adw::Toast::new(&why));
                            }
                        }
                    ),
                );
            }
        ));
        dialog.present(self.parent().as_ref());
    }

    // Participants.

    fn show_participants(self: &Rc<Self>) {
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        toolbar.set_content(Some(&loading()));
        let page = adw::NavigationPage::builder().title(tr("Participants")).tag("participants").child(&toolbar).build();
        self.navigation.push(&page);
        self.load_participants(&toolbar);
    }

    fn load_participants(self: &Rc<Self>, toolbar: &adw::ToolbarView) {
        let (client, token) = (self.client(), self.token.clone());
        let bans = self.offers().bans;
        let asked = self.participants_asked.get() + 1;
        self.participants_asked.set(asked);
        tasks::run(
            async move {
                let participants = client.participants(&token, true).await?;
                let bans = if bans { client.bans(&token).await.ok() } else { None };
                Ok::<_, vox_core::talk_api::Error>((participants, bans))
            },
            glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[weak]
                toolbar,
                move |result| match result {
                    _ if this.participants_asked.get() != asked => {}
                    Ok((participants, bans)) => {
                        this.participants_known(&participants);
                        // Shown again after a change, the page keeps its place.
                        let offset = toolbar.content().and_downcast::<adw::PreferencesPage>().map(|old| scroll_offset(&old));
                        this.hand_marks.borrow_mut().clear();
                        let page = this.participants_content(&toolbar, &participants, bans.as_deref());
                        toolbar.set_content(Some(&page));
                        this.show_call_hands();
                        if let Some(offset) = offset {
                            glib::idle_add_local_once(glib::clone!(
                                #[weak]
                                page,
                                move || set_scroll_offset(&page, offset)
                            ));
                        }
                    }
                    Err(error) => toolbar.set_content(Some(&adw::StatusPage::builder().icon_name("dialog-error-symbolic").title(tr("Cannot Show the Participants")).description(glib::markup_escape_text(&vox_core::failure::briefly(&error))).build())),
                }
            ),
        );
    }

    fn participants_content(self: &Rc<Self>, toolbar: &adw::ToolbarView, participants: &[Participant], bans: Option<&[Ban]>) -> adw::PreferencesPage {
        let conversation = self.conversation.borrow().clone();
        let page = adw::PreferencesPage::new();
        let add_now = self.add_when_loaded.take();
        if self.offers().add_people {
            let add_group = adw::PreferencesGroup::new();
            let add = adw::ButtonRow::builder().title(tr("Add People")).start_icon_name("list-add-symbolic").build();
            let participants = participants.to_vec();
            add.connect_activated(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[weak]
                toolbar,
                move |_| {
                    let page = add_people_page(&this.session, &this.token, &participants, glib::clone!(
                        #[weak]
                        this,
                        #[weak]
                        toolbar,
                        move || {
                            if let Some(window) = this.window.upgrade() {
                                window.refresh();
                            }
                            this.load_participants(&toolbar);
                        }
                    ));
                    this.navigation.push(&page);
                }
            ));
            add_group.add(&add);
            page.add(&add_group);
            if add_now {
                add.emit_by_name::<()>("activated", &[]);
            }
        }
        let online = vox_core::participants::online_count(participants);
        let group = adw::PreferencesGroup::builder()
            // Translators: the heading of a conversation's participants, and how many of them are online under it.
            .title(fill(tr_n("{count} Participant", "{count} Participants", participants.len() as u64), &[("count", &participants.len())]))
            .description(fill(tr_n("{count} online", "{count} online", online as u64), &[("count", &online)]))
            .build();
        let can_ban = self.session.talk().has("ban-v1");
        for participant in vox_core::participants::ordered(participants) {
            let actions = vox_core::participants::actions(conversation.participant_type, conversation.attendee_id, participant, can_ban);
            group.add(&self.participant_row(toolbar, participant, actions));
        }
        page.add(&group);
        if let Some(bans) = bans.filter(|bans| !bans.is_empty()) {
            // Translators: people banned from a conversation, who cannot join again until a moderator lifts the ban
            // (Unban).
            let banned = adw::PreferencesGroup::builder().title(tr("Banned")).build();
            for ban in bans {
                let name = if ban.banned_display_name.is_empty() { &ban.banned_actor_id } else { &ban.banned_display_name };
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(name)).subtitle(glib::markup_escape_text(&ban.internal_note)).build();
                let unban = gtk::Button::builder().label(tr("Unban")).valign(gtk::Align::Center).build();
                let id = ban.id;
                unban.connect_clicked(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    #[weak]
                    toolbar,
                    move |_| {
                        let (client, token) = (this.client(), this.token.clone());
                        this.act(async move { client.unban(&IntentTicket::person(), &token, id).await }, move |this| this.load_participants(&toolbar));
                    }
                ));
                row.add_suffix(&unban);
                banned.add(&row);
            }
            page.add(&banned);
        }
        page
    }

    /// A person's picture, as Talk draws it for the style (generated ones are light or dark).
    fn load_user_avatar(&self, avatar: &adw::Avatar, user: &str) {
        let (client, user) = (self.client(), user.to_string());
        let dark = adw::StyleManager::default().is_dark();
        tasks::run(async move { client.user_avatar(&user, 64, dark).await.ok() }, glib::clone!(
            #[weak]
            avatar,
            move |bytes: Option<Vec<u8>>| {
                if let Some(texture) = bytes.and_then(|bytes| util::texture(&bytes)) {
                    avatar.set_custom_image(Some(&texture));
                }
            }
        ));
    }

    /// The raised hands of this client's call in the conversation, on the people list: the first of a person's
    /// sessions that has one.
    pub fn show_call_hands(&self) {
        let hands = self.window.upgrade().map(|window| window.call_hands(&self.token)).unwrap_or_default();
        for (sessions, hand, number) in self.hand_marks.borrow().iter() {
            match sessions.iter().filter_map(|session| hands.get(session)).min() {
                Some(&(position, count)) => {
                    number.set_label(&position.to_string());
                    hand.set_tooltip_text(Some(&vox_core::call_basics::hand_tooltip(position, count)));
                    hand.set_visible(true);
                }
                None => hand.set_visible(false),
            }
        }
    }

    /// The style turned light or dark: the pictures are loaded again in it (the window has dropped its own).
    pub fn restyle(self: &Rc<Self>) {
        self.fill();
        let avatars: Vec<(adw::Avatar, String)> = {
            let mut known = self.participant_avatars.borrow_mut();
            known.retain(|(avatar, _)| avatar.upgrade().is_some());
            known.iter().filter_map(|(avatar, user)| avatar.upgrade().map(|avatar| (avatar, user.clone()))).collect()
        };
        for (avatar, user) in avatars {
            self.load_user_avatar(&avatar, &user);
        }
    }

    fn participant_row(self: &Rc<Self>, toolbar: &adw::ToolbarView, participant: &Participant, actions: vox_core::participants::Actions) -> adw::ActionRow {
        let row = adw::ActionRow::builder().title(glib::markup_escape_text(participant.name())).subtitle(glib::markup_escape_text(&vox_core::details::participant_line(participant))).build();
        let avatar = adw::Avatar::new(32, Some(participant.name()), true);
        if participant.actor_type == "users" {
            self.load_user_avatar(&avatar, &participant.actor_id);
            self.participant_avatars.borrow_mut().push((avatar.downgrade(), participant.actor_id.clone()));
        }
        let (avatar_overlay, dot) = util::avatar_with_status(&avatar);
        util::show_status(&dot, participant.status.as_deref().filter(|_| !participant.is_collective()));
        row.add_prefix(&avatar_overlay);
        if participant.in_call() {
            // A raised hand, numbered in the order raised, where this client is in the call too.
            let hand = gtk::Box::builder().spacing(4).valign(gtk::Align::Center).visible(false).build();
            let number = gtk::Label::builder().css_classes(["numeric"]).build();
            hand.append(&gtk::Image::from_icon_name("vox-raise-hand-symbolic"));
            hand.append(&number);
            row.add_suffix(&hand);
            self.hand_marks.borrow_mut().push((participant.session_ids.clone(), hand, number));
            row.add_suffix(&gtk::Image::builder().icon_name("call-start-symbolic").tooltip_text(tr("In the Call")).build());
        }
        if !actions.any() {
            return row;
        }
        let menu = gio::Menu::new();
        let first = gio::Menu::new();
        if actions.promote {
            // Translators: a participant's menu, for a moderator.
            first.append(Some(tr("Make Moderator")), Some("participant.promote"));
        }
        if actions.demote {
            first.append(Some(tr("Remove as Moderator")), Some("participant.demote"));
        }
        if actions.set_permissions {
            first.append(Some(tr("Permissions…")), Some("participant.permissions"));
        }
        if actions.resend_invitation {
            // Translators: for someone invited by email who has not joined yet.
            first.append(Some(tr("Send Invitation Again")), Some("participant.resend"));
        }
        menu.append_section(None, &first);
        let last = gio::Menu::new();
        if actions.remove {
            last.append(Some(tr("Remove from Conversation…")), Some("participant.remove"));
        }
        if actions.ban {
            last.append(Some(tr("Ban…")), Some("participant.ban"));
        }
        menu.append_section(None, &last);
        let button = gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text(tr("Participant Actions")).menu_model(&menu).valign(gtk::Align::Center).css_classes(["flat"]).build();
        row.add_suffix(&button);

        let group = gio::SimpleActionGroup::new();
        let attendee = participant.attendee_id;
        let reload = {
            let toolbar = toolbar.downgrade();
            move |this: &Rc<Self>| {
                if let Some(toolbar) = toolbar.upgrade() {
                    this.load_participants(&toolbar);
                }
            }
        };
        let simple = |name: &str, work: Rc<dyn Fn(Client, String) -> Work>| {
            let action = gio::SimpleAction::new(name, None);
            let reload = reload.clone();
            action.connect_activate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, _| {
                    let future = work(this.client(), this.token.clone());
                    this.act(future, reload.clone());
                }
            ));
            group.add_action(&action);
        };
        simple("promote", Rc::new(move |client: Client, token: String| -> Work { Box::pin(async move { client.promote_moderator(&IntentTicket::person(), &token, attendee).await }) }));
        simple("demote", Rc::new(move |client: Client, token: String| -> Work { Box::pin(async move { client.demote_moderator(&IntentTicket::person(), &token, attendee).await }) }));
        simple("resend", Rc::new(move |client: Client, token: String| -> Work { Box::pin(async move { client.resend_invitations(&IntentTicket::person(), &token, Some(attendee)).await }) }));

        let permissions = gio::SimpleAction::new("permissions", None);
        let (name, current) = (participant.name().to_string(), participant.permissions);
        permissions.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            reload,
            move |_, _| {
                let set = {
                    let this = Rc::downgrade(&this);
                    let reload = reload.clone();
                    move |bits: Option<u32>| {
                        let Some(this) = this.upgrade() else { return };
                        let (client, token) = (this.client(), this.token.clone());
                        // `None`: back to the conversation's defaults.
                        let bits = bits.unwrap_or(permissions::DEFAULT);
                        this.act(async move { client.set_attendee_permissions(&IntentTicket::person(), &token, attendee, PermissionMethod::Set, bits).await }, reload.clone());
                    }
                };
                // Translators: above one participant's permissions; {name} is the participant's name.
                let page = permissions_page(tr("Permissions"), &fill(tr("What {name} may do here."), &[("name", &name)]), current, set);
                this.navigation.push(&page);
            }
        ));
        group.add_action(&permissions);

        let remove = gio::SimpleAction::new("remove", None);
        let name = participant.name().to_string();
        remove.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            reload,
            move |_, _| {
                // Translators: asks before a participant is removed from the conversation; {name} is the
                // participant's name.
                let confirm = adw::AlertDialog::new(Some(&fill(tr("Remove {name}?"), &[("name", &name)])), Some(tr("They can come back only if someone adds them again, or it is open to join.")));
                confirm.add_responses(&[("cancel", tr("Cancel")), ("remove", tr("Remove"))]);
                confirm.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
                confirm.connect_response(Some("remove"), glib::clone!(
                    #[weak]
                    this,
                    #[strong]
                    reload,
                    move |_, _| {
                        let (client, token) = (this.client(), this.token.clone());
                        this.act(async move { client.remove_attendee(&IntentTicket::person(), &token, attendee).await }, reload.clone());
                    }
                ));
                confirm.present(this.parent().as_ref());
            }
        ));
        group.add_action(&remove);

        let ban = gio::SimpleAction::new("ban", None);
        let (actor_type, actor_id, name) = (participant.actor_type.clone(), participant.actor_id.clone(), participant.name().to_string());
        ban.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            reload,
            move |_, _| {
                // Translators: asks before a participant is banned from the conversation; {name} is the participant's
                // name.
                let confirm = adw::AlertDialog::new(Some(&fill(tr("Ban {name}?"), &[("name", &name)])), Some(tr("They are removed and cannot join again until the ban is lifted.")));
                // Translators: a note with the ban, which only moderators see.
                let note = gtk::Entry::builder().placeholder_text(tr("Note for moderators (optional)")).build();
                confirm.set_extra_child(Some(&note));
                confirm.add_responses(&[("cancel", tr("Cancel")), ("ban", tr("Ban"))]);
                confirm.set_response_appearance("ban", adw::ResponseAppearance::Destructive);
                confirm.connect_response(Some("ban"), glib::clone!(
                    #[weak]
                    this,
                    #[weak]
                    note,
                    #[strong]
                    actor_type,
                    #[strong]
                    actor_id,
                    #[strong]
                    reload,
                    move |_, _| {
                        let (client, token, actor_type, actor_id, text) = (this.client(), this.token.clone(), actor_type.clone(), actor_id.clone(), note.text().to_string());
                        this.act(async move { client.ban(&IntentTicket::person(), &token, &actor_type, &actor_id, &text).await }, reload.clone());
                    }
                ));
                confirm.present(this.parent().as_ref());
            }
        ));
        group.add_action(&ban);
        row.insert_action_group("participant", Some(&group));
        row
    }

    // Shared items.

    fn show_shared_items(self: &Rc<Self>) {
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        toolbar.set_content(Some(&loading()));
        let page = adw::NavigationPage::builder().title(tr("Shared Items")).tag("shared").child(&toolbar).build();
        self.navigation.push(&page);
        let (client, token) = (self.client(), self.token.clone());
        let pins = self.session.talk().has("pinned-messages");
        let work = async move {
            let overview = client.shared_overview(&token, OVERVIEW_LIMIT);
            let pinned = async {
                if pins {
                    client.pinned_messages(&token, PAGE_LIMIT).await.unwrap_or_default()
                } else {
                    Vec::new()
                }
            };
            tokio::join!(overview, pinned)
        };
        tasks::run(work, glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            toolbar,
            move |(result, pinned)| {
                let now = glib::DateTime::now_utc().map(|now| now.to_unix()).unwrap_or_default();
                let pinned = vox_core::pins::Pins::new(pinned);
                let pinned = pinned.list(now);
                let sections = match result {
                    Ok(overview) => shared_items::sections(&overview),
                    Err(error) => {
                        toolbar.set_content(Some(&adw::StatusPage::builder().icon_name("dialog-error-symbolic").title(tr("Cannot Show the Shared Items")).description(glib::markup_escape_text(&vox_core::failure::briefly(&error))).build()));
                        return;
                    }
                };
                if sections.is_empty() && pinned.is_empty() {
                    toolbar.set_content(Some(&adw::StatusPage::builder().icon_name("folder-symbolic").title(tr("Nothing Shared Yet")).description(tr("Pictures, files, links and polls shared here show up here.")).build()));
                    return;
                }
                let page = adw::PreferencesPage::new();
                if !pinned.is_empty() {
                    // Translators: messages pinned to the top of the conversation.
                    let group = adw::PreferencesGroup::builder().title(tr("Pinned")).build();
                    for message in pinned {
                        group.add(&this.pinned_row(message));
                    }
                    page.add(&group);
                }
                for section in sections {
                    let group = adw::PreferencesGroup::builder().title(shared_items::title(section.kind)).build();
                    if section.items.len() >= OVERVIEW_LIMIT as usize {
                        let all = gtk::Button::builder().label(tr("Show All")).valign(gtk::Align::Center).css_classes(["flat"]).build();
                        let kind = section.kind;
                        all.connect_clicked(glib::clone!(
                            #[weak]
                            this,
                            move |_| this.show_shared_kind(kind)
                        ));
                        group.set_header_suffix(Some(&all));
                    }
                    this.add_shared_items(&group, section.kind, Rc::new(section.items));
                    page.add(&group);
                }
                toolbar.set_content(Some(&page));
            }
        ));
    }

    /// Every item of one kind, a page at a time.
    fn show_shared_kind(self: &Rc<Self>, kind: SharedKind) {
        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&adw::HeaderBar::new());
        toolbar.set_content(Some(&loading()));
        let page = adw::NavigationPage::builder().title(shared_items::title(kind)).child(&toolbar).build();
        self.navigation.push(&page);
        self.load_shared_kind(&toolbar, kind, Rc::new(Vec::new()), None);
    }

    fn load_shared_kind(self: &Rc<Self>, toolbar: &adw::ToolbarView, kind: SharedKind, known: Rc<Vec<Item>>, before: Option<i64>) {
        let (client, token) = (self.client(), self.token.clone());
        tasks::run(async move { client.shared_items(&token, kind, before, PAGE_LIMIT).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            toolbar,
            move |result| {
                let chat_page = match result {
                    Ok(chat_page) => chat_page,
                    Err(error) => return this.toast(&vox_core::failure::say(vox_core::failure::Action::ShowSharedItems, &error)),
                };
                let more = chat_page.messages.len() >= PAGE_LIMIT as usize;
                let oldest = chat_page.messages.iter().map(|message| message.id).min();
                let mut items = (*known).clone();
                items.extend(shared_items::items(kind, &chat_page.messages));
                let items = Rc::new(items);
                let page = adw::PreferencesPage::new();
                let group = adw::PreferencesGroup::new();
                this.add_shared_items(&group, kind, items.clone());
                page.add(&group);
                if let (true, Some(oldest)) = (more, oldest) {
                    let load_more = adw::PreferencesGroup::new();
                    let button = adw::ButtonRow::builder().title(tr("Load More")).build();
                    button.connect_activated(glib::clone!(
                        #[weak]
                        this,
                        #[weak]
                        toolbar,
                        #[strong]
                        items,
                        move |button| {
                            button.set_sensitive(false);
                            this.load_shared_kind(&toolbar, kind, items.clone(), Some(oldest));
                        }
                    ));
                    load_more.add(&button);
                    page.add(&load_more);
                }
                // Loading more keeps the place in the list.
                let offset = toolbar.content().and_downcast::<adw::PreferencesPage>().filter(|_| before.is_some()).map(|old| scroll_offset(&old));
                toolbar.set_content(Some(&page));
                if let Some(offset) = offset {
                    glib::idle_add_local_once(glib::clone!(
                        #[weak]
                        page,
                        move || set_scroll_offset(&page, offset)
                    ));
                }
            }
        ));
    }

    /// One kind's items into a group: pictures and videos as a grid of thumbnails, the rest as rows.
    fn add_shared_items(self: &Rc<Self>, group: &adw::PreferencesGroup, kind: SharedKind, items: Rc<Vec<Item>>) {
        if kind == SharedKind::Media {
            let grid = gtk::FlowBox::builder().homogeneous(true).min_children_per_line(3).max_children_per_line(6).selection_mode(gtk::SelectionMode::None).row_spacing(6).column_spacing(6).build();
            for (index, item) in items.iter().enumerate() {
                let Content::File(file) = &item.content else { continue };
                grid.append(&self.thumbnail(file, items.clone(), index));
            }
            group.add(&grid);
            return;
        }
        for item in items.iter() {
            group.add(&self.shared_row(item));
        }
    }

    fn thumbnail(self: &Rc<Self>, file: &vox_core::talk_api::rich::FileRef, items: Rc<Vec<Item>>, index: usize) -> gtk::Widget {
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).width_request(80).height_request(80).build();
        let overlay = gtk::Overlay::builder().child(&picture).overflow(gtk::Overflow::Hidden).css_classes(["card"]).build();
        if file.is_video() {
            overlay.add_overlay(&gtk::Image::builder().icon_name("media-playback-start-symbolic").pixel_size(24).halign(gtk::Align::Center).valign(gtk::Align::Center).css_classes(["osd", "circular"]).build());
        }
        let button = gtk::Button::builder().child(&overlay).tooltip_text(&file.name).css_classes(["flat"]).build();
        if let (true, Some(view)) = (crate::heif::shows_as_picture(file), self.view.upgrade()) {
            crate::heif::load(&view, file, 160, 160, glib::clone!(
                #[weak]
                picture,
                move |texture: Option<gdk::Texture>| {
                    if let Some(texture) = texture {
                        picture.set_paintable(Some(&texture));
                    }
                }
            ));
        }
        let file = file.clone();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                // A picture opens in the viewer, among the others shown; a video in the player, as in the timeline.
                let (set, start) = shared_items::pictures(&items, index, crate::heif::shows_as_picture);
                // Who sent each and when, in the set's order (the pictures `shared_items::pictures` takes).
                let captions = items
                    .iter()
                    .filter(|item| matches!(&item.content, Content::File(file) if file.is_image() && crate::heif::shows_as_picture(file)))
                    .map(|item| Some(crate::viewer::Caption { author: item.author.clone(), timestamp: item.timestamp }))
                    .collect();
                match (start, this.view.upgrade()) {
                    (Some(start), Some(view)) => crate::viewer::show_pictures(&view, set, captions, start),
                    (None, Some(view)) if crate::player::plays(&file) => crate::player::show(&view, &file),
                    _ => {
                        if let Some(link) = &file.link {
                            util::open_uri(link);
                        }
                    }
                }
            }
        ));
        button.upcast()
    }

    /// A pinned message: its text, its author and time; a click goes to it in the timeline where it is loaded.
    fn pinned_row(self: &Rc<Self>, message: &vox_core::talk_api::chat::Message) -> adw::ActionRow {
        let text = vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters).replace('\n', " ");
        let byline = format!("{} · {}", message.actor_display_name, util::short_time(message.timestamp));
        let row = adw::ActionRow::builder().title(glib::markup_escape_text(&text)).title_lines(2).subtitle(glib::markup_escape_text(&byline)).activatable(true).tooltip_text(tr("Go to the Message")).build();
        row.add_prefix(&gtk::Image::from_icon_name("vox-pin-symbolic"));
        let id = message.id;
        row.connect_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                let Some(view) = this.view.upgrade() else { return };
                if view.reveal_message(id, None) {
                    // Over the conversation, the panel makes way for the message.
                    if this.split.is_collapsed() {
                        this.split.set_show_sidebar(false);
                    }
                } else {
                    this.toast(tr("That message is older than those loaded"));
                }
            }
        ));
        row
    }

    fn shared_row(self: &Rc<Self>, item: &Item) -> adw::ActionRow {
        let byline = format!("{} · {}", item.author, util::short_time(item.timestamp));
        let row = adw::ActionRow::builder().subtitle(glib::markup_escape_text(&byline)).title_lines(1).build();
        match &item.content {
            Content::File(file) => {
                row.set_title(&glib::markup_escape_text(&file.name));
                if let Some(size) = file.size {
                    row.set_subtitle(&glib::markup_escape_text(&format!("{} · {byline}", util::file_size(size))));
                }
                row.add_prefix(&gtk::Image::from_gicon(&gio::content_type_get_symbolic_icon(&file.mimetype)));
                let save = gtk::Button::builder().icon_name("document-save-symbolic").tooltip_text(tr("Save As…")).valign(gtk::Align::Center).css_classes(["flat"]).build();
                let saved = file.clone();
                save.connect_clicked(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |_| {
                        if let Some(view) = this.view.upgrade() {
                            crate::viewer::save_as(&view, &saved);
                        }
                    }
                ));
                row.add_suffix(&save);
                if crate::player::plays(file) {
                    row.set_tooltip_text(Some(tr("Play")));
                    row.set_activatable(true);
                    let played = file.clone();
                    row.connect_activated(glib::clone!(
                        #[weak(rename_to = this)]
                        self,
                        move |_| {
                            if let Some(view) = this.view.upgrade() {
                                crate::player::show(&view, &played);
                            }
                        }
                    ));
                } else if let Some(link) = file.link.clone() {
                    row.set_tooltip_text(Some(tr("Open in Browser")));
                    row.set_activatable(true);
                    row.connect_activated(move |_| util::open_uri(&link));
                }
            }
            Content::Link { url, text } => {
                row.set_title(&glib::markup_escape_text(url));
                if text != url {
                    row.set_subtitle(&glib::markup_escape_text(&format!("{} · {byline}", text.replace('\n', " "))));
                    row.set_subtitle_lines(2);
                }
                row.add_prefix(&gtk::Image::from_icon_name("web-browser-symbolic"));
                let url = url.clone();
                row.set_activatable(true);
                row.connect_activated(move |_| util::open_uri(&url));
            }
            Content::Poll { id, question } => {
                row.set_title(&glib::markup_escape_text(question));
                row.add_prefix(&gtk::Image::from_icon_name("vox-list-symbolic"));
                row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                let id = *id;
                row.set_activatable(true);
                row.connect_activated(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |_| {
                        if let Some(view) = this.view.upgrade() {
                            view.open_poll(id);
                        }
                    }
                ));
            }
            Content::Object { name, link } => {
                row.set_title(&glib::markup_escape_text(name));
                if let Some(link) = link.clone() {
                    row.set_activatable(true);
                    row.connect_activated(move |_| util::open_uri(&link));
                }
            }
        }
        row
    }

    // Settings.

    fn settings_page(self: &Rc<Self>) -> adw::NavigationPage {
        let offers = self.offers();
        let page = adw::PreferencesPage::new();

        let general = adw::PreferencesGroup::builder().title(tr("Conversation")).build();
        let mut has_general = false;
        if offers.read_only {
            let read_only = adw::SwitchRow::builder().title(tr("Read-Only")).subtitle(tr("Nobody can write until it is turned off")).build();
            read_only.connect_active_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |row| {
                    if this.filling.get() {
                        return;
                    }
                    let (client, token, on) = (this.client(), this.token.clone(), row.is_active());
                    this.act(async move { client.set_read_only(&IntentTicket::person(), &token, on).await }, |_| {});
                }
            ));
            general.add(&read_only);
            has_general = true;
            self.rows.borrow_mut().read_only = Some(read_only);
        }
        if offers.expiration {
            let labels: Vec<&str> = EXPIRATIONS.iter().map(|(label, _)| tr(label)).collect();
            let expiration = adw::ComboRow::builder().title(tr("Message Expiration")).subtitle(tr("Messages disappear after this long")).model(&gtk::StringList::new(&labels)).build();
            expiration.connect_selected_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |row| {
                    if this.filling.get() {
                        return;
                    }
                    let seconds = EXPIRATIONS.get(row.selected() as usize).map(|(_, seconds)| *seconds).unwrap_or(0);
                    let (client, token) = (this.client(), this.token.clone());
                    this.act(async move { client.set_message_expiration(&IntentTicket::person(), &token, seconds).await }, |_| {});
                }
            ));
            general.add(&expiration);
            has_general = true;
            self.rows.borrow_mut().expiration = Some(expiration);
        }
        if offers.lobby {
            // Translators: a conversation's lobby: while it is on, others wait until a moderator lets them in.
            let lobby = adw::SwitchRow::builder().title(tr("Lobby")).subtitle(tr("Only moderators can chat and call until it is turned off")).build();
            lobby.connect_active_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |row| {
                    if this.filling.get() {
                        return;
                    }
                    let (client, token, on) = (this.client(), this.token.clone(), row.is_active());
                    this.act(async move { client.set_lobby(&IntentTicket::person(), &token, on, None).await }, |_| {});
                }
            ));
            general.add(&lobby);
            has_general = true;
            let time = self.lobby_time_row();
            general.add(&time);
            self.rows.borrow_mut().lobby = Some(lobby);
        }
        if offers.mentions {
            // Translators: @all is what one types to mention everyone; keep it as it is.
            let mentions = adw::SwitchRow::builder().title(tr("Only Moderators Mention Everyone")).subtitle(tr("Others cannot write @all")).build();
            mentions.connect_active_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |row| {
                    if this.filling.get() {
                        return;
                    }
                    let (client, token, on) = (this.client(), this.token.clone(), row.is_active());
                    this.act(async move { client.set_mention_permissions(&IntentTicket::person(), &token, on).await }, |_| {});
                }
            ));
            general.add(&mentions);
            has_general = true;
            self.rows.borrow_mut().mentions = Some(mentions);
        }
        if offers.listable {
            let labels: Vec<&str> = LISTABLE.iter().map(|(label, _)| tr(label)).collect();
            // Translators: Talk's open conversations, which people can find and join without an invitation (not the
            // verb).
            let listable = adw::ComboRow::builder().title(tr("Open Conversation")).subtitle(tr("Who can join without an invitation")).model(&gtk::StringList::new(&labels)).build();
            listable.connect_selected_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |row| {
                    if this.filling.get() {
                        return;
                    }
                    let Some((_, scope)) = LISTABLE.get(row.selected() as usize).copied() else { return };
                    let (client, token) = (this.client(), this.token.clone());
                    this.act(async move { client.set_listable(&IntentTicket::person(), &token, scope).await }, |_| {});
                }
            ));
            general.add(&listable);
            has_general = true;
            self.rows.borrow_mut().listable = Some(listable);
        }
        if offers.permissions {
            let defaults = navigation_row(tr("Permissions"), "channel-secure-symbolic");
            defaults.set_subtitle(tr("What participants may do"));
            defaults.connect_activated(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    // The server's default lets everyone do everything.
                    let current = vox_core::details::shown_defaults(this.conversation.borrow().default_permissions);
                    let set = {
                        let this = Rc::downgrade(&this);
                        move |bits: Option<u32>| {
                            let Some(this) = this.upgrade() else { return };
                            let (client, token) = (this.client(), this.token.clone());
                            let bits = bits.unwrap_or(permissions::DEFAULT);
                            this.act(async move { client.set_default_permissions(&IntentTicket::person(), &token, bits).await }, |_| {});
                        }
                    };
                    let page = permissions_page(tr("Permissions"), tr("What participants may do here, unless a moderator sets their own."), current, set);
                    this.navigation.push(&page);
                }
            ));
            general.add(&defaults);
            has_general = true;
        }
        if has_general {
            page.add(&general);
        }

        // Guests: moderators open a group conversation to them, with a link and a password; Talk keeps breakout rooms
        // closed. Others get the link on the first page while it is open.
        if offers.guests {
            page.add(&self.guests_group());
        }

        // Leave is on the first page, beside Archive; these are the moderators' own.
        let can_clear = offers.clear_history;
        if offers.delete || can_clear {
            let danger = adw::PreferencesGroup::new();
            if can_clear {
                let clear = util::button_row(adw::ButtonRow::builder().title(tr("Clear History")).build(), "destructive-action");
                clear.connect_activated(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |_| this.confirm(tr("Clear History?"), tr("Every message is deleted for everyone. This cannot be undone."), tr("Clear"), false, |client: Client, token: String| -> Work { Box::pin(async move { client.clear_history(&IntentTicket::person(), &token).await.map(|_| ()) }) })
                ));
                danger.add(&clear);
            }
            if offers.delete {
                let delete = util::button_row(adw::ButtonRow::builder().title(tr("Delete Conversation")).build(), "destructive-action");
                delete.connect_activated(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |_| this.confirm(tr("Delete Conversation?"), tr("It is deleted for everyone, with its messages."), tr("Delete"), true, |client: Client, token: String| -> Work { Box::pin(async move { client.delete_conversation(&IntentTicket::person(), &token).await }) })
                ));
                danger.add(&delete);
            }
            page.add(&danger);
        }
        let navigation_page = navigation_page(tr("Conversation Settings"), "settings", &page);
        // Rows built now show the conversation as it is.
        self.fill();
        navigation_page
    }

    /// When the lobby opens by itself: shown while it is on, set with a date and a time (`time_picker`), and cleared.
    fn lobby_time_row(self: &Rc<Self>) -> adw::ActionRow {
        // Translators: when the lobby opens by itself.
        let row = adw::ActionRow::builder().title(tr("Start Time")).build();
        let picker = Rc::new(crate::time_picker::TimePicker::new());
        let set = gtk::Button::builder().label(tr("Set")).css_classes(["suggested-action"]).build();
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        content.append(picker.widget());
        content.append(&set);
        let popover = gtk::Popover::builder().child(&content).build();
        let choose = crate::time_picker::button(&popover, tr("Set Start Time"));
        // Opened, the picker shows the time set, or the next full hour.
        popover.connect_show(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[strong]
            picker,
            move |_| {
                let next_hour = glib::DateTime::now_local().ok().and_then(|now| now.add_hours(1).ok()).and_then(|later| later.add_minutes(-later.minute()).ok()).map(|time| time.to_unix());
                if let Some(shown) = this.conversation.borrow().lobby_opens_at().or(next_hour) {
                    picker.set(shown);
                }
            }
        ));
        set.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            popover,
            #[strong]
            picker,
            move |_| {
                let now = glib::DateTime::now_local().map(|now| now.to_unix()).unwrap_or_default();
                let Some(at) = picker.chosen().filter(|at| *at > now) else { return this.toast(tr("Choose a time still to come")) };
                popover.popdown();
                let (client, token) = (this.client(), this.token.clone());
                this.act(async move { client.set_lobby(&IntentTicket::person(), &token, true, Some(at)).await }, |_| {});
            }
        ));
        let clear = gtk::Button::builder().icon_name("edit-clear-symbolic").tooltip_text(tr("Clear Start Time")).valign(gtk::Align::Center).css_classes(["flat"]).build();
        clear.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                let (client, token) = (this.client(), this.token.clone());
                this.act(async move { client.set_lobby(&IntentTicket::person(), &token, true, None).await }, |_| {});
            }
        ));
        row.add_suffix(&clear);
        row.add_suffix(&choose);
        let mut rows = self.rows.borrow_mut();
        rows.lobby_time = Some(row.clone());
        rows.lobby_time_clear = Some(clear);
        row
    }

    /// Guests, for moderators: Allow Guests, the password and the link.
    fn guests_group(self: &Rc<Self>) -> adw::PreferencesGroup {
        // Translators: people without an account, who join a conversation by its link.
        let group = adw::PreferencesGroup::builder().title(tr("Guests")).build();
        let allow = adw::SwitchRow::builder().title(tr("Allow Guests")).subtitle(tr("Anyone with the link can join")).build();
        allow.connect_active_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |row| {
                if this.filling.get() {
                    return;
                }
                // Where the server wants a password, it comes first: the switch waits for it.
                if row.is_active() && this.offers().passwords_forced {
                    this.fill();
                    this.ask_password(true);
                    return;
                }
                let (client, token, on) = (this.client(), this.token.clone(), row.is_active());
                tasks::run(async move { client.set_public(&IntentTicket::person(), &token, on, None).await }, glib::clone!(
                    #[weak]
                    this,
                    move |result| match result {
                        // An admin turned forced passwords on since sign-in, which the capabilities did not say
                        // (Talk's hash does not change with it): the password is asked for now, as after a restart.
                        Err(vox_core::talk_api::Error::PasswordNeeded { .. }) => {
                            this.fill();
                            this.ask_password(true);
                        }
                        result => this.settle(result.map(|conversation| Box::new(conversation) as Box<dyn std::any::Any>)),
                    }
                ));
            }
        ));
        group.add(&allow);
        let password = adw::ActionRow::builder().title(tr("Password")).build();
        let remove = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(tr("Remove Password")).valign(gtk::Align::Center).css_classes(["flat"]).build();
        remove.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                let (client, token) = (this.client(), this.token.clone());
                this.act(async move { client.set_password(&IntentTicket::person(), &token, "").await }, |this| this.toast(tr("Password removed")));
            }
        ));
        let set = gtk::Button::builder().label(tr("Set…")).valign(gtk::Align::Center).build();
        set.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.ask_password(false)
        ));
        password.add_suffix(&remove);
        password.add_suffix(&set);
        group.add(&password);
        let mut rows = self.rows.borrow_mut();
        rows.guests = Some(allow);
        rows.password = Some(password);
        rows.password_set = Some(set);
        rows.password_remove = Some(remove);
        drop(rows);
        group.add(&self.link_row());
        group
    }

    /// Copy Link, with the link under it: shown while guests may join, and to moderators always (`fill`).
    fn link_row(self: &Rc<Self>) -> adw::ActionRow {
        let link_text = self.client().conversation_link(&self.token);
        let link = adw::ActionRow::builder().title(tr("Copy Link")).subtitle(glib::markup_escape_text(&link_text)).subtitle_lines(1).activatable(true).build();
        link.add_suffix(&gtk::Image::from_icon_name("edit-copy-symbolic"));
        link.connect_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |row| {
                row.clipboard().set_text(&link_text);
                this.toast(tr("Link copied"));
            }
        ));
        self.rows.borrow_mut().link = Some(link.clone());
        link
    }

    /// Leave Conversation, which asks first and offers to archive instead (`Window::ask_to_leave`).
    fn leave_row(self: &Rc<Self>) -> adw::ButtonRow {
        let leave = util::button_row(adw::ButtonRow::builder().title(tr("Leave Conversation")).build(), "destructive-action");
        leave.connect_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                if let Some(window) = this.window.upgrade() {
                    window.ask_to_leave(&this.token);
                }
            }
        ));
        leave
    }

    /// Asks for a password for guests, never showing the one set: to set or change it, or with `opening`, to allow
    /// guests with it. Talk's words say why a password is refused.
    fn ask_password(self: &Rc<Self>, opening: bool) {
        let has = self.conversation.borrow().has_password;
        // Translators: a dialog that asks for the password guests type to join.
        let heading = if opening { tr("Allow Guests") } else if has { tr("Change Password") } else { tr("Set Password") };
        let body = if opening { tr("This server asks for a password: guests type it to join.") } else { tr("Guests type it to join.") };
        let dialog = adw::AlertDialog::new(Some(heading), Some(body));
        let entry = adw::PasswordEntryRow::builder().title(tr("Password")).activates_default(true).build();
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        list.append(&entry);
        dialog.set_extra_child(Some(&list));
        dialog.add_responses(&[("cancel", tr("Cancel")), ("set", if opening { tr("Allow") } else { tr("Set") })]);
        dialog.set_response_appearance("set", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("set"));
        dialog.set_response_enabled("set", false);
        entry.connect_changed(glib::clone!(
            #[weak]
            dialog,
            move |entry| dialog.set_response_enabled("set", !entry.text().is_empty())
        ));
        dialog.connect_response(Some("set"), glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            entry,
            move |_, _| {
                let (client, token, password) = (this.client(), this.token.clone(), entry.text().to_string());
                tasks::run(
                    async move {
                        if opening {
                            client.set_public(&IntentTicket::person(), &token, true, Some(&password)).await
                        } else {
                            client.set_password(&IntentTicket::person(), &token, &password).await
                        }
                    },
                    glib::clone!(
                        #[weak]
                        this,
                        move |result| {
                            if result.is_ok() {
                                this.toast(if opening { tr("Guests can join with the password") } else { tr("Password set") });
                            }
                            this.settle(result.map(|conversation| Box::new(conversation) as Box<dyn std::any::Any>));
                        }
                    ),
                );
            }
        ));
        dialog.present(self.parent().as_ref());
        entry.grab_focus();
    }

    /// Asks before something that cannot be undone (clearing, deleting), then does it and fetches the whole list.
    /// With `gone` (deleting), the conversation leaves the list and closes as soon as the server says it is done.
    fn confirm(self: &Rc<Self>, heading: &str, body: &str, verb: &str, gone: bool, work: impl FnOnce(Client, String) -> Work + 'static) {
        let dialog = adw::AlertDialog::new(Some(heading), Some(body));
        dialog.add_responses(&[("cancel", tr("Cancel")), ("confirm", verb)]);
        dialog.set_response_appearance("confirm", adw::ResponseAppearance::Destructive);
        let work = RefCell::new(Some(work));
        dialog.connect_response(Some("confirm"), glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, _| {
                let Some(work) = work.borrow_mut().take() else { return };
                let future = work(this.client(), this.token.clone());
                tasks::run(future, glib::clone!(
                    #[weak]
                    this,
                    move |result| {
                        let Some(window) = this.window.upgrade() else { return };
                        match result {
                            Ok(()) if gone => window.conversation_gone(&this.token),
                            Ok(()) => {}
                            Err(error) => this.toast(&vox_core::failure::say(if gone { vox_core::failure::Action::DeleteConversation } else { vox_core::failure::Action::ChangeSetting }, &error)),
                        }
                        window.refresh_fully();
                    }
                ));
            }
        ));
        dialog.present(self.parent().as_ref());
    }
}

/// The Add People page: the people picker (`people_picker.rs`), each pick added at once and said in a toast on the
/// page, which stays for the next; the account and those already in are not offered. `added` follows each addition
/// (the participants shown again).
fn add_people_page(session: &Session, token: &str, participants: &[Participant], added: impl Fn() + 'static) -> adw::NavigationPage {
    let client = session.client.clone();
    let picker = PeoplePicker::new(client.clone(), &session.talk(), Options { item: token.to_string(), mode: Mode::AddAtOnce, suggest_when_empty: false, fill: false });
    for (source, id) in vox_core::details::already_in(&session.account.user_id, participants) {
        picker.hide_person(source, id);
    }
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    group.add(&picker.widget());
    page.add(&group);
    let navigation_page = navigation_page(tr("Add People"), "add-people", &page);
    let (token, added) = (token.to_string(), Rc::new(added));
    let weak_picker = Rc::downgrade(&picker);
    picker.connect_picked(glib::clone!(
        #[weak]
        navigation_page,
        move |person| {
            let (client, token, added, name, picker) = (client.clone(), token.clone(), added.clone(), person.name.clone(), weak_picker.clone());
            let (source, id) = (person.source, person.id.clone());
            tasks::run(async move { client.add_participant(&IntentTicket::person(), &token, &person.id, person.source).await }, glib::clone!(
                #[weak]
                navigation_page,
                move |result| {
                    let said = match result {
                        // Translators: a toast after a person was added to the conversation; {name} is their name.
                        Ok(_) => fill(tr("{name} added"), &[("name", &name)]),
                        Err(error) => {
                            // Not added: offered again, to try once the reason is gone.
                            if let Some(picker) = picker.upgrade() {
                                picker.unhide_person(source, &id);
                            }
                            vox_core::failure::say_on(vox_core::failure::Action::AddPeople, &name, &error)
                        }
                    };
                    if let Some(overlay) = navigation_page.child().and_downcast::<adw::ToastOverlay>() {
                        // The panel is narrow: the words wrap rather than end in "…".
                        let title = gtk::Label::builder().label(&said).wrap(true).build();
                        overlay.add_toast(adw::Toast::builder().custom_title(&title).build());
                    }
                    added();
                }
            ));
        }
    ));
    // Opened to find someone: the search takes the focus. The picker's handlers hold it weakly, so the page keeps it
    // while it lives.
    navigation_page.connect_shown(move |_| picker.start());
    navigation_page
}

/// A page that sets permissions: a switch for each, applied as it is turned, and Reset to Default. `set` gets the
/// new bits, or `None` to go back to the defaults. Bits the page does not show are kept.
fn permissions_page(title: &str, description: &str, current: u32, set: impl Fn(Option<u32>) + 'static) -> adw::NavigationPage {
    let set = Rc::new(set);
    let bits = Rc::new(Cell::new(current & !permissions::CUSTOM));
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::builder().description(description).build();
    for (bit, label) in PERMISSIONS {
        let row = adw::SwitchRow::builder().title(tr(label)).active(current & bit != 0).build();
        row.connect_active_notify(glib::clone!(
            #[strong]
            bits,
            #[strong]
            set,
            move |row| {
                let changed = if row.is_active() { bits.get() | bit } else { bits.get() & !bit };
                if changed != bits.get() {
                    bits.set(changed);
                    set(Some(changed));
                }
            }
        ));
        group.add(&row);
    }
    page.add(&group);
    let reset_group = adw::PreferencesGroup::new();
    // Translators: sets a participant's permissions back to the conversation's.
    let reset = adw::ButtonRow::builder().title(tr("Reset to Default")).build();
    reset.connect_activated(move |row| {
        set(None);
        // What the defaults are shows on the page of the person, or of the conversation, when it opens again.
        if let Some(navigation) = row.ancestor(adw::NavigationView::static_type()).and_downcast::<adw::NavigationView>() {
            navigation.pop();
        }
    });
    reset_group.add(&reset);
    page.add(&reset_group);
    navigation_page(title, "permissions", &page)
}

/// Six hex digits as red, green and blue from 0 to 1.
fn rgb(hex: &str) -> Option<(f64, f64, f64)> {
    if hex.len() != 6 {
        return None;
    }
    let channel = |at: usize| u8::from_str_radix(hex.get(at..at + 2)?, 16).ok().map(|value| f64::from(value) / 255.0);
    Some((channel(0)?, channel(2)?, channel(4)?))
}

/// A filled circle in a colour, or for Talk's default, in a neutral tint of the text's colour.
fn draw_disc(area: &gtk::DrawingArea, cairo: &gtk::cairo::Context, width: i32, height: i32, hex: Option<&str>) {
    let (width, height) = (f64::from(width), f64::from(height));
    cairo.arc(width / 2.0, height / 2.0, width.min(height) / 2.0, 0.0, std::f64::consts::TAU);
    match hex.and_then(rgb) {
        Some((red, green, blue)) => cairo.set_source_rgb(red, green, blue),
        None => {
            let text = area.color();
            cairo.set_source_rgba(text.red().into(), text.green().into(), text.blue().into(), 0.15);
        }
    }
    let _ = cairo.fill();
}

/// A date and time as people read them: "18 December 2026, 14:00".
/// The description in full, or clamped to a few lines: Pango limits lines per paragraph, so the clamped text is one
/// paragraph.
fn show_description(label: &gtk::Label, full: &str, clamped: bool) {
    if clamped {
        label.set_label(&full.split_whitespace().collect::<Vec<_>>().join(" "));
        label.set_lines(DESCRIPTION_LINES);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
    } else {
        label.set_label(full);
        label.set_lines(-1);
        label.set_ellipsize(gtk::pango::EllipsizeMode::None);
    }
}

fn navigation_row(title: &str, icon: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).activatable(true).build();
    row.add_prefix(&gtk::Image::from_icon_name(icon));
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row
}

fn navigation_page(title: &str, tag: &str, content: &impl IsA<gtk::Widget>) -> adw::NavigationPage {
    navigation_page_with(title, tag, content, |_| {})
}

/// A page with a header bar (`header` adds to it) over `content`, in a toast overlay for the page's own messages.
fn navigation_page_with(title: &str, tag: &str, content: &impl IsA<gtk::Widget>, header: impl FnOnce(&adw::HeaderBar)) -> adw::NavigationPage {
    let bar = adw::HeaderBar::new();
    header(&bar);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&bar);
    toolbar.set_content(Some(content));
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&toolbar));
    adw::NavigationPage::builder().title(title).tag(tag).child(&toasts).build()
}

fn loading() -> gtk::Widget {
    adw::Spinner::builder().width_request(32).height_request(32).halign(gtk::Align::Center).valign(gtk::Align::Center).build().upcast()
}

fn scroll_offset(page: &adw::PreferencesPage) -> f64 {
    scrolled_in(page.upcast_ref()).map_or(0.0, |scrolled| scrolled.vadjustment().value())
}

fn set_scroll_offset(page: &adw::PreferencesPage, offset: f64) {
    if let Some(scrolled) = scrolled_in(page.upcast_ref()) {
        scrolled.vadjustment().set_value(offset);
    }
}

/// The scrolled window inside a preferences page (its own, which it does not expose).
fn scrolled_in(widget: &gtk::Widget) -> Option<gtk::ScrolledWindow> {
    let mut child = widget.first_child();
    while let Some(current) = child {
        if let Some(scrolled) = current.downcast_ref::<gtk::ScrolledWindow>() {
            return Some(scrolled.clone());
        }
        if let Some(found) = scrolled_in(&current) {
            return Some(found);
        }
        child = current.next_sibling();
    }
    None
}

/// Where a new conversation picture comes from.
enum PictureSource {
    File(std::path::PathBuf),
    Bytes(Vec<u8>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_read_from_six_hex_digits() {
        assert_eq!(rgb("ff0000"), Some((1.0, 0.0, 0.0)));
        assert_eq!(rgb("3584e4").map(|(red, _, _)| (red * 255.0).round()), Some(53.0));
        assert_eq!(rgb("#ff000"), None);
        assert_eq!(rgb("zz0000"), None);
        assert!(EMOJI_COLORS.iter().all(|(_, hex)| rgb(hex).is_some()), "Talk takes them all");
    }

    #[test]
    fn a_public_conversation_is_shaped_as_a_group() {
        let conversation = |kind: u8| -> Conversation {
            serde_json::from_value(serde_json::json!({ "id": 1, "token": "t", "type": kind, "displayName": "D", "participantType": 1, "lastActivity": 1 })).unwrap()
        };
        assert!(Shape::of(&conversation(3)) == Shape::of(&conversation(2)), "allowing guests keeps the pages");
        assert!(Shape::of(&conversation(1)) != Shape::of(&conversation(2)));
    }
}
