//! Breakout rooms on GNOME (DESIGN.md, "Breakout rooms"): the moderator's dialog (make them, place people, open
//! and close them, message them all, see who asks for help, join one), the banner a breakout room and an open
//! parent show, and moving a call between a parent and its rooms. What is where, and when a call moves, is
//! `vox_core::breakout`'s.

use crate::tasks;
use crate::window::{Session, Window};
use crate::util;
use adw::prelude::*;
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::{Rc, Weak};
use vox_core::breakout::{BreakoutRooms, Draft, Place};
use vox_core::talk_api::breakout::{BreakoutRoomMode, MAX_ROOMS, MIN_ROOMS};
use vox_core::talk_api::conversations::{Conversation, ConversationType};
use vox_core::talk_api::Client;
use vox_core::i18n::{fill, to_translate, tr, tr_in, tr_n};

/// The modes a moderator picks from, in the order the dialog lists them.
const MODES: [(BreakoutRoomMode, &str, &str); 3] = [
    // Translators: how participants are put in breakout rooms, with a line under each: at random, by the moderator,
    // or each picks one.
    (BreakoutRoomMode::Automatic, to_translate("Automatic"), to_translate("Spread evenly at random")),
    (BreakoutRoomMode::Manual, to_translate("Manual"), to_translate("You choose who goes where")),
    (BreakoutRoomMode::Free, to_translate("Free"), to_translate("Each participant picks a room")),
];

fn mode_label(mode: BreakoutRoomMode) -> &'static str {
    MODES.iter().find(|(known, _, _)| *known == mode).map(|(_, label, _)| tr(label)).unwrap_or(tr("Unknown mode"))
}

/// Whether the account may manage breakout rooms here: a moderator of a group or public conversation that is not a
/// breakout room itself, on a server that has them on.
pub fn can_manage(session: &Session, conversation: &Conversation) -> bool {
    session.talk().breakout_rooms()
        && conversation.participant_type.is_moderator()
        && matches!(conversation.kind, ConversationType::Group | ConversationType::Public)
        && conversation.breakout_parent().is_none()
}

// Moving between a parent and its rooms.

/// After each refresh of the list: the calls that move because breakout rooms opened or closed (without the HPB's
/// `switchto`; with it, the move has usually happened already and nothing is left to do).
pub fn follow(window: &Rc<Window>) {
    let calls = window.open_calls();
    let conversations = window.conversations();
    let moves = window.breakout.borrow_mut().observe(&conversations, &calls);
    for step in moves {
        switch_call(window, &step.from, &step.to);
    }
}

/// Moves the call in `from` to `to`'s: leaves it, opens `to` and joins its call with the camera as it was. Only
/// when `from`'s call is open here, and once: `switchto` and the list may both ask.
pub fn switch_call(window: &Rc<Window>, from: &str, to: &str) {
    if window.in_call(to) {
        return;
    }
    let (Some(call), Some(session)) = (window.call_window(from), window.session()) else { return };
    let video = call.camera_on();
    window.hang_up_in(from);
    open(window, session, to, Some(video));
}

/// Opens a conversation as it is now (a breakout room may not be in the list yet) and, with `call`, joins its call
/// with the camera on or off.
fn open(window: &Rc<Window>, session: Session, token: &str, call: Option<bool>) {
    let client = session.client.clone();
    let token = token.to_string();
    tasks::run(async move { client.conversation(&token).await }, glib::clone!(
        #[weak]
        window,
        move |result| match result {
            Ok(conversation) => {
                window.show_conversation(conversation.clone());
                if let Some(video) = call {
                    window.start_call(session, conversation, video, vox_core::call_basics::Entry::Move);
                }
            }
            Err(error) => window.toast(&vox_core::failure::say(vox_core::failure::Action::OpenConversation, &error)),
        }
    ));
}

/// From one conversation to another: the call moves along when it is open, else the other is opened.
fn go(window: &Rc<Window>, from: &str, to: &str) {
    if window.in_call(from) {
        switch_call(window, from, to);
    } else if let Some(session) = window.session() {
        open(window, session, to, None);
    }
}

/// Picking freely: the rooms of `parent` to choose from, under `anchor`; the chosen one is joined and opened.
fn choose_room(window: &Rc<Window>, client: Client, parent: String, anchor: &gtk::Button) {
    let fetch = client.clone();
    let fetch_parent = parent.clone();
    tasks::run(async move { fetch.breakout_rooms(&fetch_parent).await }, glib::clone!(
        #[weak]
        window,
        #[weak]
        anchor,
        move |result| {
            let rooms = match result {
                Ok(rooms) => rooms,
                Err(error) => return window.toast(&vox_core::failure::say(vox_core::failure::Action::BreakoutRooms, &error)),
            };
            // A menu of the rooms, as GNOME's menus are (DESIGN.md, "Menus").
            let menu = gio::Menu::new();
            for room in &rooms {
                menu.append_item(&crate::menus::item(&room.display_name, "rooms.join", Some(&room.token.to_variant())));
            }
            let actions = gio::SimpleActionGroup::new();
            let join = gio::SimpleAction::new("join", Some(glib::VariantTy::STRING));
            join.connect_activate(glib::clone!(
                #[weak]
                window,
                #[strong]
                client,
                #[strong]
                parent,
                move |_, target| {
                    let Some(target) = target.and_then(|target| target.get::<String>()) else { return };
                    let (client, from) = (client.clone(), parent.clone());
                    tasks::run(async move { client.switch_breakout_room(&from, &target).await }, glib::clone!(
                        #[weak]
                        window,
                        #[strong]
                        parent,
                        move |result| match result {
                            Ok(joined) => go(&window, &parent, &joined.token),
                            Err(error) => window.toast(&vox_core::failure::say(vox_core::failure::Action::JoinRoom, &error)),
                        }
                    ));
                }
            ));
            actions.add_action(&join);
            let popover = crate::menus::popover(&anchor, &menu, "rooms", &actions);
            crate::menus::show(&popover, None);
        }
    ));
}

// The banner.

/// The bar over a conversation that a breakout room, or a parent whose rooms are open, shows (DESIGN.md).
pub struct Banner {
    revealer: gtk::Revealer,
    title: gtk::Label,
    help: gtk::Button,
    go: gtk::Button,
    window: Weak<Window>,
    client: Client,
    token: String,
    place: RefCell<Place>,
}

impl Banner {
    pub fn new(window: &Rc<Window>, session: &Session, token: &str) -> Rc<Self> {
        let title = gtk::Label::builder().xalign(0.0).hexpand(true).wrap(true).build();
        // Translators: the bar in a breakout room: asking for help calls a moderator to the room.
        let help = gtk::Button::builder().label(tr("Ask for Help")).valign(gtk::Align::Center).build();
        let go = gtk::Button::builder().valign(gtk::Align::Center).css_classes(["suggested-action"]).build();
        let bar = gtk::Box::builder().spacing(12).margin_start(12).margin_end(12).margin_top(6).margin_bottom(6).build();
        bar.append(&title);
        bar.append(&help);
        bar.append(&go);
        let revealer = gtk::Revealer::builder().child(&bar).reveal_child(false).build();
        let this = Rc::new(Banner {
            revealer,
            title,
            help,
            go,
            window: Rc::downgrade(window),
            client: session.client.clone(),
            token: token.to_string(),
            place: RefCell::new(Place::Elsewhere),
        });
        this.help.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |_| this.toggle_help()
        ));
        this.go.connect_clicked(glib::clone!(
            #[weak]
            this,
            move |button| this.go_on(button)
        ));
        this
    }

    pub fn widget(&self) -> &gtk::Revealer {
        &self.revealer
    }

    /// Shows what the account's place offers, from the conversation as it is and the list. A participant picking a
    /// room freely has none in the list to tell when the rooms open, and an incremental list does not bring the main
    /// conversation again when they do (`vox_core::breakout::rooms_open`), so it is fetched for them on each update.
    pub fn update(self: &Rc<Self>, conversation: &Conversation) {
        self.show(conversation);
        let free = conversation.breakout_room_mode == BreakoutRoomMode::Free && !conversation.participant_type.is_moderator();
        if !free {
            return;
        }
        let (client, token) = (self.client.clone(), self.token.clone());
        tasks::run(async move { client.conversation(&token).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                if let Ok(fresh) = result {
                    this.show(&fresh);
                }
            }
        ));
    }

    fn show(&self, conversation: &Conversation) {
        let Some(window) = self.window.upgrade() else { return };
        let conversations = window.conversations();
        let place = vox_core::breakout::place(conversation, conversations.iter().filter(|known| known.token != conversation.token).chain([conversation]));
        match &place {
            Place::InRoom { moderator, asking_for_help, .. } => {
                self.title.set_label(if *asking_for_help { tr("You asked a moderator for help") } else { tr("You are in a breakout room") });
                self.help.set_visible(!moderator);
                self.help.set_label(if *asking_for_help { tr("Withdraw Request") } else { tr("Ask for Help") });
                self.go.set_label(tr("Back to Main Room"));
                self.go.set_visible(true);
            }
            Place::ParentOpen { own_room, free } => {
                self.help.set_visible(false);
                self.go.set_visible(own_room.is_some() || *free);
                if own_room.is_some() || *free {
                    // Translators: the bar in the main conversation while its breakout rooms are open.
                    self.title.set_label(tr("Breakout rooms are open"));
                    self.go.set_label(if own_room.is_some() { tr("Go to Your Room") } else { tr("Choose a Room") });
                } else {
                    self.title.set_label(tr("Breakout rooms are open; you stay in the main room"));
                }
            }
            Place::Elsewhere => {}
        }
        self.revealer.set_reveal_child(place != Place::Elsewhere);
        *self.place.borrow_mut() = place;
    }

    fn toggle_help(self: &Rc<Self>) {
        let Place::InRoom { asking_for_help, .. } = *self.place.borrow() else { return };
        let (client, token) = (self.client.clone(), self.token.clone());
        tasks::run(
            async move { if asking_for_help { client.reset_assistance(&token).await } else { client.request_assistance(&token).await } },
            glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |result| match result {
                    Ok(room) => {
                        this.show(&room);
                        if let Some(window) = this.window.upgrade() {
                            window.refresh();
                        }
                    }
                    Err(error) => {
                        if let Some(window) = this.window.upgrade() {
                            window.toast(&vox_core::failure::say(vox_core::failure::Action::AskForHelp, &error));
                        }
                    }
                }
            ),
        );
    }

    fn go_on(self: &Rc<Self>, button: &gtk::Button) {
        let Some(window) = self.window.upgrade() else { return };
        let place = self.place.borrow().clone();
        match place {
            Place::InRoom { parent, .. } => go(&window, &self.token, &parent),
            Place::ParentOpen { own_room: Some(room), .. } => go(&window, &self.token, &room),
            Place::ParentOpen { own_room: None, free: true } => choose_room(&window, self.client.clone(), self.token.clone(), button),
            Place::ParentOpen { .. } | Place::Elsewhere => {}
        }
    }
}

// The moderator's dialog.

struct Dialog {
    window: Weak<Window>,
    client: Client,
    parent: String,
    dialog: adw::Dialog,
    view: adw::ToolbarView,
    page: RefCell<adw::PreferencesPage>,
    rooms: RefCell<Option<BreakoutRooms>>,
    draft: RefCell<Draft>,
    /// The "who goes where" group, last on the page, drawn again when the number of rooms or the mode changes.
    assignments: RefCell<Option<adw::PreferencesGroup>>,
    apply: RefCell<Option<adw::ButtonRow>>,
    message: RefCell<Option<adw::EntryRow>>,
    busy: Cell<bool>,
}

/// The "Breakout Rooms" dialog for a moderator of `parent` ([`can_manage`]).
pub fn show(window: &Rc<Window>, session: &Session, parent: &Conversation, root: Option<&gtk::Widget>) {
    // Translators: the moderators' dialog of breakout rooms: smaller conversations split off a conversation for a
    // while.
    let dialog = adw::Dialog::builder().title(tr("Breakout Rooms")).content_width(480).content_height(640).build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&adw::Spinner::new()));
    dialog.set_child(Some(&view));
    let state = Rc::new(Dialog {
        window: Rc::downgrade(window),
        client: session.client.clone(),
        parent: parent.token.clone(),
        dialog: dialog.clone(),
        view,
        page: RefCell::new(adw::PreferencesPage::new()),
        rooms: RefCell::new(None),
        draft: RefCell::new(Draft::new(BreakoutRoomMode::Automatic, 2)),
        assignments: RefCell::new(None),
        apply: RefCell::new(None),
        message: RefCell::new(None),
        busy: Cell::new(false),
    });
    // The dialog holds the state while it is open; every handler holds it weakly, so closing frees both.
    let keep = RefCell::new(Some(state.clone()));
    dialog.connect_closed(move |_| {
        keep.take();
    });
    // Requests for help and who joined which room change while the dialog is open.
    glib::timeout_add_seconds_local(10, glib::clone!(
        #[weak]
        state,
        #[upgrade_or]
        glib::ControlFlow::Break,
        move || {
            if !state.editing() {
                state.load(false);
            }
            glib::ControlFlow::Continue
        }
    ));
    dialog.present(root);
    state.load(true);
}

impl Dialog {
    /// Whether the moderator is in the middle of something that drawing the page again would lose.
    fn editing(&self) -> bool {
        let rooms = self.rooms.borrow();
        let Some(rooms) = rooms.as_ref() else { return true };
        let unsent = self.message.borrow().as_ref().is_some_and(|entry| !entry.text().is_empty());
        self.busy.get() || !rooms.configured() || unsent || !rooms.changes(&self.draft.borrow()).is_empty()
    }

    /// Fetches the parent, its rooms and everyone, then draws the page. `fresh` starts the draft again from the
    /// server's state.
    fn load(self: &Rc<Self>, fresh: bool) {
        let (client, parent) = (self.client.clone(), self.parent.clone());
        let work = async move {
            let conversation = client.conversation(&parent).await?;
            if conversation.has_breakout_rooms() {
                let rooms = client.breakout_rooms(&parent).await?;
                let participants = client.breakout_room_participants(&parent).await?;
                Ok(BreakoutRooms::new(&conversation, &rooms, &participants))
            } else {
                let participants = client.participants(&parent, false).await?;
                Ok::<_, vox_core::talk_api::Error>(BreakoutRooms::new(&conversation, &[], &participants))
            }
        };
        tasks::run(work, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                let rooms = match result {
                    Ok(rooms) => rooms,
                    Err(error) => return this.toast(&vox_core::failure::say(vox_core::failure::Action::BreakoutRooms, &error)),
                };
                let was_configured = this.rooms.borrow().as_ref().is_some_and(|known| known.configured());
                // A poll only comes while nothing is being edited, so the draft is the server's state anyway.
                if fresh || rooms.configured() || was_configured {
                    *this.draft.borrow_mut() = if rooms.configured() { rooms.draft() } else { Draft::new(BreakoutRoomMode::Automatic, 2) };
                }
                *this.rooms.borrow_mut() = Some(rooms);
                this.render();
            }
        ));
    }

    fn toast(&self, text: &str) {
        if let Some(window) = self.window.upgrade() {
            window.toast(text);
        }
    }

    /// Runs a change on the server, then draws the page from what the server has (and the list).
    fn act(self: &Rc<Self>, work: impl Future<Output = vox_core::talk_api::Result<()>> + Send + 'static, done: Option<&'static str>) {
        self.busy.set(true);
        tasks::run(work, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| {
                this.busy.set(false);
                match result {
                    Ok(()) => {
                        if let Some(text) = done {
                            this.toast(text);
                        }
                    }
                    Err(error) => this.toast(&vox_core::failure::say(vox_core::failure::Action::BreakoutRooms, &error)),
                }
                this.load(true);
                if let Some(window) = this.window.upgrade() {
                    window.refresh();
                }
            }
        ));
    }

    fn render(self: &Rc<Self>) {
        let page = adw::PreferencesPage::new();
        *self.page.borrow_mut() = page.clone();
        *self.assignments.borrow_mut() = None;
        *self.apply.borrow_mut() = None;
        *self.message.borrow_mut() = None;
        let configured = self.rooms.borrow().as_ref().is_some_and(|rooms| rooms.configured());
        if configured {
            self.render_configured(&page);
        } else {
            self.render_new(&page);
        }
        self.render_assignments();
        self.view.set_content(Some(&page));
    }

    /// No rooms yet: how many, and how they are filled.
    fn render_new(self: &Rc<Self>, page: &adw::PreferencesPage) {
        let group = adw::PreferencesGroup::builder().title(tr("New Breakout Rooms")).description(tr("Split the participants into smaller conversations for a while, then bring them back.")).build();
        let amount = adw::SpinRow::with_range(MIN_ROOMS as f64, MAX_ROOMS as f64, 1.0);
        // Translators: the number of breakout rooms to make.
        amount.set_title(tr("Rooms"));
        amount.set_value(self.draft.borrow().amount() as f64);
        amount.connect_value_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |row| {
                this.draft.borrow_mut().set_amount(row.value() as u32);
                this.render_assignments();
            }
        ));
        group.add(&amount);
        let labels: Vec<&str> = MODES.iter().map(|(_, label, _)| tr(label)).collect();
        // Translators: the choice of how participants are put in breakout rooms.
        let mode = adw::ComboRow::builder().title(tr("Participants")).model(&gtk::StringList::new(&labels)).build();
        let current = MODES.iter().position(|(known, _, _)| *known == self.draft.borrow().mode()).unwrap_or(0);
        mode.set_selected(current as u32);
        mode.set_subtitle(tr(MODES[current].2));
        mode.connect_selected_notify(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |row| {
                let (chosen, _, about) = MODES[(row.selected() as usize).min(MODES.len() - 1)];
                row.set_subtitle(tr(about));
                this.draft.borrow_mut().set_mode(chosen);
                this.render_assignments();
            }
        ));
        group.add(&mode);
        let create = util::button_row(adw::ButtonRow::builder().title(tr("Create Rooms")).build(), "suggested-action");
        create.connect_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                let draft = this.draft.borrow().clone();
                let (client, parent) = (this.client.clone(), this.parent.clone());
                this.act(async move { client.configure_breakout_rooms(&parent, draft.mode(), draft.amount(), &draft.attendee_map()).await.map(|_| ()) }, None);
            }
        ));
        group.add(&create);
        page.add(&group);
    }

    /// Rooms configured: open or close them, who asks for help, the rooms with who is in each, a message to all, and
    /// removing them.
    fn render_configured(self: &Rc<Self>, page: &adw::PreferencesPage) {
        let rooms = self.rooms.borrow().clone().expect("loaded");
        // Translators: the heading over breakout rooms that are open (participants are in them) or closed.
        let state = if rooms.started() { tr_in("rooms", "Open") } else { tr_in("rooms", "Closed") };
        // Translators: how many breakout rooms there are, before how participants are put in them (3 rooms ·
        // Automatic).
        let count = fill(tr_n("{count} room", "{count} rooms", rooms.rooms.len() as u64), &[("count", &rooms.rooms.len())]);
        let session = adw::PreferencesGroup::builder().title(state).description(format!("{count} · {}", mode_label(rooms.mode))).build();
        let toggle = util::button_row(
            adw::ButtonRow::builder().title(if rooms.started() { tr("Close Rooms") } else { tr("Open Rooms") }).build(),
            if rooms.started() { "destructive-action" } else { "suggested-action" },
        );
        let started = rooms.started();
        toggle.connect_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                let (client, parent) = (this.client.clone(), this.parent.clone());
                if started {
                    this.act(async move { client.stop_breakout_rooms(&parent).await.map(|_| ()) }, Some(tr("Everyone is back in the main room")));
                } else {
                    this.act(async move { client.start_breakout_rooms(&parent).await.map(|_| ()) }, Some(tr("The breakout rooms are open")));
                }
            }
        ));
        session.add(&toggle);
        page.add(&session);

        let asking = rooms.asking_for_help();
        if !asking.is_empty() {
            // Translators: the breakout rooms whose participants asked a moderator for help.
            let help = adw::PreferencesGroup::builder().title(tr("Asking for Help")).build();
            for room in asking {
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(&room.name)).build();
                row.add_prefix(&gtk::Image::from_icon_name("dialog-question-symbolic"));
                let dismiss = gtk::Button::builder().label(tr("Dismiss")).valign(gtk::Align::Center).css_classes(["flat"]).build();
                let token = room.token.clone();
                dismiss.connect_clicked(glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move |_| {
                        let (client, token) = (this.client.clone(), token.clone());
                        this.act(async move { client.reset_assistance(&token).await.map(|_| ()) }, None);
                    }
                ));
                row.add_suffix(&dismiss);
                row.add_suffix(&self.join_button(&room.token));
                help.add(&row);
            }
            page.add(&help);
        }

        let list = adw::PreferencesGroup::builder().title(tr("Rooms")).build();
        for room in &rooms.rooms {
            let members: Vec<&str> = rooms.members(&room.token).iter().map(|person| person.name.as_str()).collect();
            // Translators: under a breakout room nobody is in yet.
            let subtitle = if members.is_empty() { tr("Nobody yet").to_string() } else { members.join(", ") };
            let row = adw::ActionRow::builder().title(glib::markup_escape_text(&room.name)).subtitle(glib::markup_escape_text(&subtitle)).build();
            if room.assistance_requested {
                row.add_prefix(&gtk::Image::from_icon_name("dialog-question-symbolic"));
            }
            let rename = gtk::Button::builder().icon_name("document-edit-symbolic").tooltip_text(tr("Rename Room")).valign(gtk::Align::Center).css_classes(["flat"]).build();
            let (token, name) = (room.token.clone(), room.name.clone());
            rename.connect_clicked(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.rename(&token, &name)
            ));
            row.add_suffix(&rename);
            row.add_suffix(&self.join_button(&room.token));
            list.add(&row);
        }
        page.add(&list);

        let broadcast = adw::PreferencesGroup::builder().title(tr("Message All Rooms")).build();
        // Translators: the field of a message sent to every breakout room.
        let message = adw::EntryRow::builder().title(tr("Message")).show_apply_button(true).build();
        message.connect_apply(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |row| {
                let text = row.text().trim().to_string();
                if text.is_empty() {
                    return;
                }
                row.set_text("");
                let (client, parent) = (this.client.clone(), this.parent.clone());
                this.act(async move { client.broadcast_to_breakout_rooms(&parent, &text).await.map(|_| ()) }, Some(tr("Sent to every room")));
            }
        ));
        broadcast.add(&message);
        *self.message.borrow_mut() = Some(message);
        page.add(&broadcast);

        // Removing them while they are open would end the calls in them; closing comes first.
        if !rooms.started() {
            let danger = adw::PreferencesGroup::new();
            let remove = util::button_row(adw::ButtonRow::builder().title(tr("Remove Breakout Rooms")).build(), "destructive-action");
            remove.connect_activated(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    let confirm = adw::AlertDialog::new(Some(tr("Remove Breakout Rooms?")), Some(tr("The rooms are deleted, with their messages.")));
                    confirm.add_responses(&[("cancel", tr("Cancel")), ("remove", tr("Remove"))]);
                    confirm.set_response_appearance("remove", adw::ResponseAppearance::Destructive);
                    confirm.connect_response(Some("remove"), glib::clone!(
                        #[weak]
                        this,
                        move |_, _| {
                            let (client, parent) = (this.client.clone(), this.parent.clone());
                            this.act(async move { client.remove_breakout_rooms(&parent).await.map(|_| ()) }, None);
                        }
                    ));
                    confirm.present(Some(&this.dialog));
                }
            ));
            danger.add(&remove);
            page.add(&danger);
        }
    }

    /// Asks for a room's new name, and renames it (a breakout room is a conversation, renamed as any other).
    fn rename(self: &Rc<Self>, token: &str, name: &str) {
        let entry = gtk::Entry::builder().text(name).activates_default(true).build();
        let dialog = adw::AlertDialog::builder().heading(tr("Rename Room")).extra_child(&entry).build();
        dialog.add_responses(&[("cancel", tr("Cancel")), ("rename", tr("Rename"))]);
        dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("rename"));
        dialog.set_close_response("cancel");
        // A name, and a new one.
        let unchanged = name.to_string();
        let check = glib::clone!(
            #[weak]
            dialog,
            move |entry: &gtk::Entry| {
                let text = entry.text();
                dialog.set_response_enabled("rename", !text.trim().is_empty() && text.trim() != unchanged);
            }
        );
        check(&entry);
        entry.connect_changed(check);
        let token = token.to_string();
        dialog.connect_response(Some("rename"), glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            entry,
            move |_, _| {
                let (client, token, name) = (this.client.clone(), token.clone(), entry.text().trim().to_string());
                this.act(async move { client.rename_conversation(&token, &name).await.map(|_| ()) }, None);
            }
        ));
        dialog.present(Some(&self.dialog));
        entry.grab_focus();
    }

    /// Joins a room as a moderator (they are in every room): the call moves along when it is open.
    fn join_button(self: &Rc<Self>, token: &str) -> gtk::Button {
        // Translators: beside a breakout room one may join.
        let button = gtk::Button::builder().label(tr("Join")).valign(gtk::Align::Center).build();
        let token = token.to_string();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                if let Some(window) = this.window.upgrade() {
                    go(&window, &this.parent, &token);
                }
                this.dialog.close();
            }
        ));
        button
    }

    /// Who goes where: with rooms configured, the rooms people are in, to change and apply; before, in manual mode,
    /// the assignment the rooms are made with. Drawn last on the page, again when the draft's shape changes.
    fn render_assignments(self: &Rc<Self>) {
        let page = self.page.borrow().clone();
        if let Some(old) = self.assignments.borrow_mut().take() {
            page.remove(&old);
        }
        let rooms = self.rooms.borrow().clone();
        let Some(rooms) = rooms else { return };
        let configured = rooms.configured();
        let draft = self.draft.borrow().clone();
        if !configured && draft.mode() != BreakoutRoomMode::Manual {
            return;
        }
        // Translators: a breakout room's name before the rooms are made: Room 1, Room 2.
        let names: Vec<String> = if configured { rooms.rooms.iter().map(|room| room.name.clone()).collect() } else { (1..=draft.amount()).map(|number| fill(tr("Room {number}"), &[("number", &number)])).collect() };
        // Translators: the choice that puts a participant in no breakout room.
        let mut labels = vec![tr("No Room").to_string()];
        labels.extend(names);
        let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
        let group = adw::PreferencesGroup::builder()
            .title(tr("Who Goes Where"))
            .description(tr("Moderators are in every room. Guests stay in the main room."))
            .build();
        let placeable: Vec<_> = rooms.people.iter().filter(|person| person.placeable()).collect();
        if placeable.is_empty() {
            group.add(&adw::ActionRow::builder().title(tr("Nobody to place")).subtitle(tr("Only users who are not moderators go to a room")).build());
        }
        for person in placeable {
            let row = adw::ComboRow::builder().title(glib::markup_escape_text(&person.name)).model(&gtk::StringList::new(&labels)).build();
            row.set_selected(draft.room_of(person.attendee_id).map_or(0, |room| room + 1));
            let attendee_id = person.attendee_id;
            row.connect_selected_notify(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |row| {
                    this.draft.borrow_mut().assign(attendee_id, row.selected().checked_sub(1));
                    this.update_apply();
                }
            ));
            group.add(&row);
        }
        if configured {
            let apply = util::button_row(adw::ButtonRow::builder().title(tr("Apply Changes")).sensitive(false).build(), "suggested-action");
            apply.connect_activated(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    let Some(changes) = this.rooms.borrow().as_ref().map(|rooms| rooms.changes(&this.draft.borrow())) else { return };
                    let (client, parent) = (this.client.clone(), this.parent.clone());
                    this.act(
                        async move {
                            if !changes.assignments.is_empty() {
                                client.apply_breakout_assignments(&parent, &changes.assignments).await?;
                            }
                            for (room, attendee_id) in &changes.removals {
                                client.remove_attendee(room, *attendee_id).await?;
                            }
                            Ok(())
                        },
                        None,
                    );
                }
            ));
            group.add(&apply);
            *self.apply.borrow_mut() = Some(apply);
        }
        page.add(&group);
        *self.assignments.borrow_mut() = Some(group);
        self.update_apply();
    }

    fn update_apply(&self) {
        let changed = self.rooms.borrow().as_ref().is_some_and(|rooms| !rooms.changes(&self.draft.borrow()).is_empty());
        if let Some(apply) = self.apply.borrow().as_ref() {
            apply.set_sensitive(changed);
        }
    }
}
