//! Threads in the conversation's details panel (Talk's `threads`; DESIGN.md, "Threads"): its Threads row pushes the
//! conversation's recent threads, and a thread's page over them, in the panel's `AdwNavigationView`, beside the
//! conversation (over it in a narrow window, as the details are), as GNOME's utility panes hold what goes with the
//! main view. The threads list marks a thread with new replies (the store's read state) with an accent dot and "2 new
//! replies"; New Thread starts one with a title; Rename Thread… is in a thread's page and its row, for its author and
//! the conversation's moderators (`vox_core::allowed::Here::rename_thread`).
//!
//! **What it draws is the store's** (`vox_core::store::threads`): the list as last kept, then as fetched and as the
//! timeline changes it (`AccountDriver::threads`), and a thread's page as the store holds it (`thread_page`), drawn
//! again as the view hears `ConversationEvent::Threads`. Renaming a thread and its level are the store's intents,
//! shown at once in every view; a refusal is said in a toast, the server's value back.
//!
//! A thread's page draws its messages as the timeline draws them (`message::thread_message_row`: bubbles, pictures,
//! files, reactions, links, mentions, the message menu), oldest first, older pages as the person scrolls up; it has a
//! reply field, and a bell menu with Talk's four levels for how the thread notifies (following it). Showing the
//! thread reads its replies, so its summary in the timeline drops its mark. The timeline shows a thread in place under
//! its first message; this is where all of a long one is read, and where threads are found.

use crate::conversation::ConversationView;
use crate::tasks;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use gtk::gio;
use vox_core::driver::AccountDriver;
use vox_core::store::intents::Gesture;
use vox_core::store::threads::{ThreadPage, ThreadsView};
use vox_core::talk_api::threads::ThreadInfo;
use vox_core::talk_api::{Client, IntentTicket};
use vox_core::threads::THREAD_LEVELS;
use vox_core::i18n::{fill, tr};

/// What the thread view opens at, the list of threads always behind it.
enum Opening {
    List,
    /// A thread, by its id and title.
    Thread(i64, String),
    /// New Thread's page.
    NewThread,
}

pub fn show(view: &Rc<ConversationView>) {
    open(view, Opening::List);
}

/// The thread view opened at one thread (its id and title) when given.
pub fn show_at(view: &Rc<ConversationView>, thread: Option<(i64, String)>) {
    open(view, thread.map_or(Opening::List, |(id, title)| Opening::Thread(id, title)));
}

/// New Thread (Add's Thread…, Go To's New Thread…): the thread view opened at the page that starts one, where the
/// person may (`Here::start_thread`).
pub fn start(view: &Rc<ConversationView>) {
    open(view, Opening::NewThread);
}

/// The panel shown, at its first page, with the threads list pushed over it (and the thread or New Thread over that).
/// The list is the store's: what it holds at once (kept from the last run where nothing is known yet), then the
/// server's and the timeline's changes as the view hears them.
fn open(conversation: &Rc<ConversationView>, opening: Opening) {
    let Some(details) = conversation.details() else { return };
    let navigation = details.navigation().clone();
    navigation.pop_to_tag("details");
    details.show();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).valign(gtk::Align::Start).build();
    let header = adw::HeaderBar::new();
    // Translators: the title of the page listing a conversation's threads (replies gathered under a first message), in
    // the conversation's details.
    let (page, _) = panel_page(tr("Threads"), "threads", &header, &gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build());
    navigation.push(&page);

    let state: State = Rc::new(Panel {
        account: conversation.account().clone(),
        client: conversation.session.client.clone(),
        token: conversation.token.clone(),
        navigation,
        view: Rc::downgrade(conversation),
        open: RefCell::new(None),
        list: list.downgrade(),
        shown: RefCell::new(None),
        focus_after: Cell::new(None),
    });
    // A thread's page in a window behind another is seen once its window comes forward (`saw` asks for both). The
    // details panel's navigation is often in its window already (shown just above), else it is watched once it is;
    // the window's handler goes at its first change after this view of the threads is gone.
    let weak = Rc::downgrade(&state);
    let watch = move |navigation: &adw::NavigationView| {
        let Some(window) = navigation.root().and_downcast::<gtk::Window>() else { return };
        let handler: Rc<Cell<Option<glib::SignalHandlerId>>> = Rc::default();
        let (weak, kept) = (weak.clone(), handler.clone());
        handler.set(Some(window.connect_is_active_notify(move |window| match weak.upgrade() {
            Some(state) if window.is_active() => saw(&state),
            Some(_) => {}
            None => {
                if let Some(id) = kept.take() {
                    window.disconnect(id);
                }
            }
        })));
    };
    if state.navigation.root().is_some() {
        watch(&state.navigation);
    } else {
        let watched = Cell::new(false);
        state.navigation.connect_realize(move |navigation| {
            if !watched.replace(true) {
                watch(navigation);
            }
        });
    }
    // Starting a thread where the person may write and the server has threads; not offered where it can never be.
    if conversation.here().start_thread() {
        // Translators: the button in the Threads page's header, and the menus' item, that starts a thread.
        let new = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text(tr("New Thread…")).build();
        new.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| new_thread(&state)
        ));
        header.pack_end(&new);
    }
    match opening {
        Opening::List => {}
        Opening::Thread(id, title) => {
            open_thread(&state, id, &title);
        }
        Opening::NewThread => new_thread(&state),
    }
    // What the store holds now, then the server's list and the timeline's changes as the view hears them.
    state.account.want_threads(&state.token);
    fill_list(&state);
    let weak_state = Rc::downgrade(&state);
    conversation.watch_threads(Box::new(move || {
        let Some(state) = weak_state.upgrade() else { return false };
        fill_list(&state);
        follow_open_thread(&state);
        true
    }));
}

/// A page of the panel: its header bar over the content, and toasts over both, which say a refusal where the
/// window's own would be covered in a narrow window.
fn panel_page(title: &str, tag: &str, header: &adw::HeaderBar, content: &impl IsA<gtk::Widget>) -> (adw::NavigationPage, adw::ToastOverlay) {
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(header);
    toolbar.set_content(Some(content));
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&toolbar));
    (adw::NavigationPage::builder().title(title).tag(tag).child(&toasts).build(), toasts)
}

/// The page that shows a thread follows the store: its messages, its title, its level and its menu.
fn follow_open_thread(state: &State) {
    let alive = state.open.borrow().as_ref().map(|open| (open.id, open.alive()));
    match alive {
        Some((_, Some(open))) => draw(state, &open),
        // Its page went (popped, or the panel closed): the store stops holding it.
        Some((id, None)) => {
            state.account.unwant_thread(&state.token, id);
            state.open.replace(None);
        }
        None => {}
    }
}

/// New Thread's page: a title and the first message, Start Thread dimmed with the core's reason under them until both
/// are there (`vox_core::threads::start_refusal`). Started, the page gives way to the new thread's.
fn new_thread(state: &State) {
    let page = adw::PreferencesPage::builder().vexpand(true).build();
    let group = adw::PreferencesGroup::new();
    // Translators: in the window that starts a thread: the field its title is typed in.
    let title = adw::EntryRow::builder().title(tr("Title")).build();
    group.add(&title);
    page.add(&group);
    // Translators: in the window that starts a thread: the heading over the field its first message is written in.
    let message_group = adw::PreferencesGroup::builder().title(tr("First Message")).build();
    let text = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).top_margin(10).bottom_margin(10).left_margin(12).right_margin(12).build();
    text.update_property(&[gtk::accessible::Property::Label(tr("First Message"))]);
    let frame = gtk::ScrolledWindow::builder().child(&text).min_content_height(120).max_content_height(240).propagate_natural_height(true).hscrollbar_policy(gtk::PolicyType::Never).css_classes(["card"]).build();
    message_group.add(&frame);
    page.add(&message_group);
    // The core's reason while it cannot be started, dim; the server's refusal, in red.
    let why = gtk::Label::builder().wrap(true).xalign(0.0).margin_start(24).margin_end(24).margin_bottom(12).css_classes(["dim-label"]).visible(false).build();
    // Translators: the button that starts a thread with its title and first message.
    let start = gtk::Button::builder().label(tr("Start Thread")).css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).margin_bottom(18).sensitive(false).build();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&page);
    column.append(&why);
    column.append(&start);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&column));
    // Translators: the title of the page that starts a thread.
    state.navigation.push(&adw::NavigationPage::new(&view, tr("New Thread")));
    crate::util::focus_once_shown(&title);
    let busy = Rc::new(Cell::new(false));
    let written = {
        let text = text.clone();
        move || {
            let buffer = text.buffer();
            buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string()
        }
    };
    let refresh = Rc::new(glib::clone!(
        #[weak]
        title,
        #[weak]
        start,
        #[weak]
        why,
        #[strong]
        busy,
        #[strong]
        written,
        move || {
            let (typed_title, typed_text) = (title.text(), written());
            let refusal = vox_core::threads::start_refusal(&typed_title, &typed_text);
            start.set_sensitive(refusal.is_none() && !busy.get());
            why.remove_css_class("error");
            why.add_css_class("dim-label");
            // Nothing said before anything is typed.
            let typed = !typed_title.is_empty() || !typed_text.is_empty();
            why.set_label(refusal.filter(|_| typed).unwrap_or(""));
            why.set_visible(!why.label().is_empty());
        }
    ));
    title.connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    text.buffer().connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    // Enter in the title goes on to the message.
    title.connect_entry_activated(glib::clone!(
        #[weak]
        text,
        move |_| {
            text.grab_focus();
        }
    ));
    start.connect_clicked(glib::clone!(
        #[strong]
        state,
        #[weak]
        title,
        #[weak]
        why,
        move |button| {
            let Ok(first) = vox_core::threads::first_message(&title.text(), &written()) else { return };
            let shown = title.text().trim().to_string();
            busy.set(true);
            button.set_sensitive(false);
            let (client, token, busy) = (state.client.clone(), state.token.clone(), busy.clone());
            tasks::run(async move { client.send_message(&IntentTicket::person(), &token, &first).await }, glib::clone!(
                #[strong]
                state,
                #[weak]
                why,
                #[weak]
                button,
                move |result| match result {
                    Ok(sent) => {
                        // The first message shows in the timeline as it comes, as a sent message does.
                        if let Some(view) = state.view.upgrade() {
                            view.jump_to_foot();
                        }
                        state.navigation.pop();
                        // The new thread's reply field takes the focus, the button that started it gone.
                        open_thread(&state, sent.thread().unwrap_or(sent.id), &shown).grab_focus();
                    }
                    Err(error) => {
                        busy.set(false);
                        button.set_sensitive(true);
                        why.remove_css_class("dim-label");
                        why.add_css_class("error");
                        why.set_label(&vox_core::failure::say(vox_core::failure::Action::Send, &error));
                        why.set_visible(true);
                    }
                }
            ));
        }
    ));
}

/// The list's rows, newest activity first, made again from the store where what it says changed. A thread renamed
/// from its row keeps the focus on that row's menu button, as it had it before the rows were made again.
fn fill_list(state: &State) {
    let Some(list) = state.list.upgrade() else { return };
    let Some(view) = state.account.threads(&state.token) else { return };
    if state.shown.borrow().as_ref() == Some(&view) {
        return;
    }
    let focus = state.focus_after.take();
    list.remove_all();
    match &view.threads {
        None => {
            // Nothing known yet: the server's failure where it failed, else nothing until it answers.
            if let Some(failed) = &view.failed {
                list.append(&adw::ActionRow::builder().title(glib::markup_escape_text(failed)).build());
            }
        }
        Some(rows) if rows.is_empty() => list.append(&adw::ActionRow::builder().title(tr("No threads yet")).build()),
        Some(rows) => {
            for row in rows {
                let thread = &row.info.thread;
                let replies = vox_core::threads::replies_line(thread.num_replies);
                let title = glib::markup_escape_text(&thread.title);
                let item = adw::ActionRow::builder()
                    // New replies: the title bold, as an unread conversation's name is in the list.
                    .title(if row.new_replies > 0 { format!("<b>{title}</b>") } else { title.to_string() })
                    // Translators: under a thread's title in the conversation's Threads page: {replies} counts its replies ("3
                    // replies"), {time} is its last activity (a clock time or a date).
                    .subtitle(fill(tr("{replies} · {time}"), &[("replies", &replies), ("time", &crate::util::short_time(thread.last_activity))]))
                    .activatable(true)
                    .build();
                if row.new_replies > 0 {
                    let line = vox_core::threads::new_replies_line(row.new_replies);
                    let mark = gtk::Box::builder().spacing(6).valign(gtk::Align::Center).build();
                    mark.append(&gtk::Box::builder().css_classes(["thread-dot"]).valign(gtk::Align::Center).build());
                    mark.append(&gtk::Label::builder().label(&line).css_classes(["caption-heading", "accent"]).build());
                    item.add_suffix(&mark);
                    item.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Description(&line)]);
                }
                // Its actions, where the person may rename it: its author, or a moderator.
                if may_rename(state, &row.info) {
                    let menu = thread_menu(state, thread.id, &thread.title, false);
                    item.add_suffix(&menu);
                    if focus == Some(thread.id) {
                        glib::idle_add_local_once(move || {
                            menu.grab_focus();
                        });
                    }
                }
                item.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                let (id, title) = (thread.id, thread.title.clone());
                item.connect_activated(glib::clone!(
                    #[strong]
                    state,
                    move |_| {
                        open_thread(&state, id, &title);
                    }
                ));
                list.append(&item);
            }
            // The list as last known, and why the server's could not be had, as the Mac says it under its list.
            if let Some(failed) = &view.failed {
                list.append(&adw::ActionRow::builder().title(glib::markup_escape_text(failed)).css_classes(["dim-label"]).activatable(false).build());
            }
        }
    }
    state.shown.replace(Some(view));
}

/// Whether the person may rename this thread (`Here::rename_thread`): its first message's author, or an owner or a
/// moderator, where they may write.
fn may_rename(state: &State, info: &ThreadInfo) -> bool {
    let Some(view) = state.view.upgrade() else { return false };
    view.here().rename_thread(vox_core::threads::own_first(info, view.own_user()))
}

/// A thread's menu: Rename Thread…, on its row (`in_header` false) and in its page's header bar.
fn thread_menu(state: &State, thread_id: i64, title: &str, in_header: bool) -> gtk::MenuButton {
    let menu = gio::Menu::new();
    // Translators: in a thread's menu, on its row in the Threads page and in its page's header bar.
    menu.append(Some(tr("Rename Thread…")), Some("thread.rename"));
    let (tooltip, name) = if in_header {
        // Translators: the tooltip and the screen reader's name of the menu button in a thread's page's header bar.
        let both = tr("Thread Menu").to_string();
        (both.clone(), both)
    } else {
        // Translators: the tooltip of the menu button on a thread's row in the Threads page.
        let tooltip = tr("Thread Actions").to_string();
        // Translators: what a screen reader says for the menu button on a thread's row in the Threads page. {title}
        // is the thread's title.
        (tooltip, fill(tr("Actions for “{title}”"), &[("title", &title)]))
    };
    let button = gtk::MenuButton::builder().icon_name("view-more-symbolic").tooltip_text(&tooltip).menu_model(&menu).valign(gtk::Align::Center).build();
    if !in_header {
        button.add_css_class("flat");
    }
    button.update_property(&[gtk::accessible::Property::Label(&name)]);
    let group = gio::SimpleActionGroup::new();
    let rename_action = gio::SimpleAction::new("rename", None);
    let (weak, shown_title) = (Rc::downgrade(state), title.to_string());
    rename_action.connect_activate(move |_, _| {
        let Some(state) = weak.upgrade() else { return };
        // The title as the store has it now: another client may have renamed it since the menu was made.
        let current = state.account.thread(&state.token, thread_id).map(|info| info.thread.title);
        rename(&state, thread_id, &current.unwrap_or_else(|| shown_title.clone()), !in_header);
    });
    group.add_action(&rename_action);
    button.insert_action_group("thread", Some(&group));
    button
}

/// Rename Thread…: a dialog with the title, Rename dimmed until it is a new one Talk takes
/// (`vox_core::threads::new_title`), and the core's words where it is not. Renamed, the list and the thread's page
/// show the new title at once (the store's intent); others see it with the server's `thread_renamed`. A refusal is
/// said in a toast, and the title as the server has it shows again. `from_row`: the row's menu keeps the focus.
fn rename(state: &State, thread_id: i64, current: &str, from_row: bool) {
    let entry = gtk::Entry::builder().text(current).activates_default(true).build();
    // Translators: the screen reader's name of the field in Rename Thread.
    entry.update_property(&[gtk::accessible::Property::Label(tr("Title"))]);
    let why = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["dim-label"]).visible(false).build();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
    column.append(&entry);
    column.append(&why);
    // Translators: the heading of the dialog that renames a thread.
    let dialog = adw::AlertDialog::builder().heading(tr("Rename Thread")).extra_child(&column).build();
    dialog.add_responses(&[("cancel", tr("Cancel")), ("rename", tr("Rename"))]);
    dialog.set_response_appearance("rename", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("rename"));
    dialog.set_close_response("cancel");
    let unchanged = current.to_string();
    let check = glib::clone!(
        #[weak]
        dialog,
        #[weak]
        why,
        move |entry: &gtk::Entry| {
            let text = entry.text();
            dialog.set_response_enabled("rename", vox_core::threads::new_title(&text, &unchanged).is_some());
            let refusal = vox_core::threads::rename_refusal(&text).unwrap_or("");
            why.set_label(refusal);
            why.set_visible(!refusal.is_empty());
        }
    );
    check(&entry);
    entry.connect_changed(check);
    let (weak, unchanged) = (Rc::downgrade(state), current.to_string());
    dialog.connect_response(Some("rename"), glib::clone!(
        #[weak]
        entry,
        move |_, _| {
            let (Some(state), Some(title)) = (weak.upgrade(), vox_core::threads::new_title(&entry.text(), &unchanged)) else { return };
            if from_row {
                state.focus_after.set(Some(thread_id));
            }
            let (account, token) = (state.account.clone(), state.token.clone());
            tasks::run(async move { account.rename_thread(&token, thread_id, &title, Gesture::Menu).await }, glib::clone!(
                #[strong]
                state,
                move |result| {
                    if let Err(error) = result {
                        toast(&state, &vox_core::failure::say(vox_core::failure::Action::RenameThread, &error));
                    }
                }
            ));
        }
    ));
    dialog.present(Some(&state.navigation));
    entry.grab_focus();
    // The field took the focus before the dialog showed, and Orca was not told: once it shows, the field is given
    // the focus again (Go To does the same).
    glib::timeout_add_local_once(std::time::Duration::from_millis(300), glib::clone!(
        #[weak]
        dialog,
        #[weak]
        entry,
        move || {
            if dialog.focus().is_some_and(|focus| focus.is_ancestor(&entry)) {
                dialog.set_focus(None::<&gtk::Widget>);
                entry.grab_focus();
            }
        }
    ));
}

/// The view of the threads: the account's driver whose store it draws, the account's client (a reply and a new
/// thread are sends, made as before), the conversation's token, the panel's pages, the conversation's view (its
/// timeline follows a thread started here, and draws the thread's messages), the thread whose page was pushed last,
/// the list and what it was last drawn from, and the row whose menu takes the focus back after a rename.
struct Panel {
    account: AccountDriver,
    client: Client,
    token: String,
    navigation: adw::NavigationView,
    view: std::rc::Weak<ConversationView>,
    open: RefCell<Option<OpenThread>>,
    list: glib::WeakRef<gtk::ListBox>,
    shown: RefCell<Option<ThreadsView>>,
    focus_after: Cell<Option<i64>>,
}

type State = Rc<Panel>;

/// A thread's page, while it lives: its id, where its messages are drawn, the page, its header and bell, and what it
/// was last drawn from.
struct OpenThread {
    id: i64,
    messages: glib::WeakRef<gtk::Box>,
    scrolled: glib::WeakRef<gtk::ScrolledWindow>,
    page: glib::WeakRef<adw::NavigationPage>,
    header: glib::WeakRef<adw::HeaderBar>,
    bell: glib::WeakRef<gtk::MenuButton>,
    level: gio::SimpleAction,
    drawn: Rc<RefCell<Option<ThreadPage>>>,
    /// Rename's menu is in the header.
    menu_shown: Rc<Cell<bool>>,
}

/// An open thread's page with its parts alive.
struct AliveThread {
    id: i64,
    messages: gtk::Box,
    scrolled: gtk::ScrolledWindow,
    page: adw::NavigationPage,
    header: adw::HeaderBar,
    bell: gtk::MenuButton,
    level: gio::SimpleAction,
    drawn: Rc<RefCell<Option<ThreadPage>>>,
    menu_shown: Rc<Cell<bool>>,
}

impl OpenThread {
    fn alive(&self) -> Option<AliveThread> {
        Some(AliveThread {
            id: self.id,
            messages: self.messages.upgrade()?,
            scrolled: self.scrolled.upgrade()?,
            page: self.page.upgrade()?,
            header: self.header.upgrade()?,
            bell: self.bell.upgrade()?,
            level: self.level.clone(),
            drawn: self.drawn.clone(),
            menu_shown: self.menu_shown.clone(),
        })
    }
}

/// A thread's page pushed: its messages, its bell menu (how it notifies), Rename Thread… where the person may, and its
/// reply field, which it answers. The store holds the thread while the page shows (`AccountDriver::want_thread`).
fn open_thread(state: &State, thread_id: i64, title: &str) -> gtk::Entry {
    let messages = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(6).margin_bottom(12).build();
    // Translators: the placeholder of the field that replies in a thread.
    let entry = gtk::Entry::builder().placeholder_text(tr("Reply in thread")).hexpand(true).build();
    let send = gtk::Button::builder().icon_name("vox-send-symbolic").tooltip_text(tr("Send")).css_classes(["suggested-action", "circular"]).build();
    let composer = gtk::Box::builder().spacing(6).margin_start(12).margin_end(12).margin_top(6).margin_bottom(12).build();
    composer.append(&entry);
    composer.append(&send);
    let scrolled = gtk::ScrolledWindow::builder().child(&messages).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&scrolled);
    column.append(&composer);
    let header = adw::HeaderBar::new();
    let (bell, level) = bell_menu(state, thread_id);
    header.pack_end(&bell);
    let (page, _) = panel_page(title, "thread", &header, &column);
    state.navigation.push(&page);
    // Another thread's page before this one: the store no longer holds it.
    if let Some(before) = state.open.borrow().as_ref().filter(|open| open.id != thread_id) {
        state.account.unwant_thread(&state.token, before.id);
    }
    state.open.replace(Some(OpenThread {
        id: thread_id,
        messages: messages.downgrade(),
        scrolled: scrolled.downgrade(),
        page: page.downgrade(),
        header: header.downgrade(),
        bell: bell.downgrade(),
        level,
        drawn: Rc::default(),
        menu_shown: Rc::default(),
    }));
    // What the store holds at once (the timeline's messages of the thread), then the server's.
    state.account.want_thread(&state.token, thread_id);
    follow_open_thread(state);
    // Older replies as the person scrolls to the top.
    scrolled.connect_edge_reached(glib::clone!(
        #[strong]
        state,
        move |_, edge| {
            if edge == gtk::PositionType::Top {
                state.account.older_thread(&state.token, thread_id);
            }
        }
    ));
    // Shown again (back from a page over it, or the panel opened), the thread is seen again.
    page.connect_shown(glib::clone!(
        #[strong]
        state,
        move |_| saw(&state)
    ));
    let submit = Rc::new(glib::clone!(
        #[strong]
        state,
        #[weak]
        entry,
        move || {
            let text = entry.text().trim().to_string();
            if text.is_empty() {
                return;
            }
            entry.set_text("");
            let Some(message) = vox_core::threads::reply(thread_id, &text) else { return };
            let account = state.account.clone();
            let Some(conversation) = account.key(&state.token) else { return };
            // The store's outbox sends it, as a message from the composer: kept until the server has it.
            let action = vox_core::store::Action::Send { conversation, message };
            tasks::run(async move { account.act_and_wait(vox_core::store::Origin::Person(vox_core::store::Gesture::Key), action).await }, glib::clone!(
                #[strong]
                state,
                #[weak]
                entry,
                move |result| {
                    let failed = match result {
                        Ok(acted) if acted.message.is_some() => {
                            // The store's page takes it with the thread's newest page.
                            state.account.want_thread(&state.token, thread_id);
                            return;
                        }
                        // Kept in the outbox, it goes by itself once the server answers.
                        Ok(acted) if acted.not_sent.is_none() => return,
                        Ok(acted) => {
                            let why = acted.not_sent.unwrap_or_default();
                            vox_core::i18n::fill(tr("{failed}: {why}."), &[("failed", &vox_core::failure::Action::Send.failed()), ("why", &why)])
                        }
                        Err(error) => vox_core::failure::say(vox_core::failure::Action::Send, &error),
                    };
                    // Nothing typed is lost: it goes back in the field.
                    if entry.text().is_empty() {
                        entry.set_text(&text);
                    }
                    toast(&state, &failed);
                }
            ));
        }
    ));
    send.connect_clicked(glib::clone!(
        #[strong]
        submit,
        move |_| submit()
    ));
    entry.connect_activate(move |_| submit());
    entry
}

/// Says a failure over the panel's page that shows.
fn toast(state: &State, words: &str) {
    if let Some(overlay) = state.navigation.visible_page().and_then(|page| page.child()).and_downcast::<adw::ToastOverlay>() {
        overlay.add_toast(adw::Toast::new(words));
    } else if let Some(view) = state.view.upgrade() {
        view.toast(words);
    }
}

/// The bell in a thread's header: how the thread notifies the account, Talk's four levels (Default as the
/// conversation, All Messages, Mentions Only, Off), one checked; a choice shows at once and goes to the server (the
/// store's intent), and a refusal puts the level before back with a toast.
fn bell_menu(state: &State, thread_id: i64) -> (gtk::MenuButton, gio::SimpleAction) {
    let menu = gio::Menu::new();
    for (index, (label, _)) in THREAD_LEVELS.iter().enumerate() {
        menu.append(Some(tr(label)), Some(&format!("bell.level::{index}")));
    }
    // Translators: the tooltip and the screen reader's name of the bell in a thread's header: how the thread notifies.
    let name = tr("Thread Notifications");
    let button = gtk::MenuButton::builder().icon_name("preferences-system-notifications-symbolic").tooltip_text(name).menu_model(&menu).valign(gtk::Align::Center).build();
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    let group = gio::SimpleActionGroup::new();
    let level = gio::SimpleAction::new_stateful("level", Some(glib::VariantTy::STRING), &"0".to_variant());
    level.set_enabled(false);
    let weak = Rc::downgrade(state);
    level.connect_change_state(move |_, value| {
        let (Some(state), Some(value)) = (weak.upgrade(), value.and_then(|value| value.get::<String>())) else { return };
        let Some((_, chosen)) = value.parse::<usize>().ok().and_then(|index| THREAD_LEVELS.get(index)).copied() else { return };
        let (account, token) = (state.account.clone(), state.token.clone());
        tasks::run(async move { account.set_thread_level(&token, thread_id, chosen, Gesture::Menu).await }, glib::clone!(
            #[strong]
            state,
            move |result| {
                if let Err(error) = result {
                    toast(&state, &vox_core::failure::say(vox_core::failure::Action::ThreadNotifications, &error));
                }
            }
        ));
    });
    group.add_action(&level);
    button.insert_action_group("bell", Some(&group));
    (button, level)
}

/// The bell shows the thread's level: its choice checked, and a bell struck through for Off.
fn show_level(button: &gtk::MenuButton, action: &gio::SimpleAction, level: vox_core::talk_api::conversations::NotificationLevel) {
    let index = vox_core::threads::thread_level_index(level);
    action.set_state(&index.to_string().to_variant());
    action.set_enabled(true);
    let off = level == vox_core::talk_api::conversations::NotificationLevel::Never;
    button.set_icon_name(if off { "notifications-disabled-symbolic" } else { "preferences-system-notifications-symbolic" });
    // Translators: what a screen reader says for the bell in a thread's header; {level} is how the thread notifies.
    let name = fill(tr("Thread Notifications: {level}"), &[("level", &tr(THREAD_LEVELS[index].0))]);
    button.update_property(&[gtk::accessible::Property::Label(&name)]);
}

/// The page drawn from the store, where what it holds changed: its title, bell and menu from the thread as it shows,
/// its messages as the timeline draws them, oldest first, one person's messages a few minutes apart under one header.
/// At the newest when it opens, kept there when a reply comes, and kept where the person reads when older ones come in
/// above.
fn draw(state: &State, open: &AliveThread) {
    let Some(page) = state.account.thread_page(&state.token, open.id) else { return };
    let before = open.drawn.borrow().clone();
    if before.as_ref() == Some(&page) {
        return;
    }
    if let Some(info) = &page.info {
        if !info.thread.title.is_empty() && open.page.title() != info.thread.title {
            open.page.set_title(&info.thread.title);
        }
        show_level(&open.bell, &open.level, info.attendee.notification_level);
        // The rename's menu in the header, once the thread as the server has it says the person may.
        if !open.menu_shown.get() && may_rename(state, info) {
            open.menu_shown.set(true);
            open.header.pack_end(&thread_menu(state, open.id, &info.thread.title, true));
        }
    }
    if let Some(failed) = page.failed.as_ref().filter(|failed| before.as_ref().and_then(|before| before.failed.as_ref()) != Some(*failed)) {
        toast(state, failed);
    }
    let drawn_ids: Vec<i64> = before.as_ref().map(|before| before.messages.iter().map(|message| message.id).collect()).unwrap_or_default();
    let ids: Vec<i64> = page.messages.iter().map(|message| message.id).collect();
    let keep = match drawn_ids.first() {
        None => Keep::Foot,
        Some(oldest) if ids.first().is_some_and(|first| first < oldest) => Keep::Place,
        Some(_) => Keep::FootIfThere,
    };
    let messages_changed = before.as_ref().is_none_or(|before| before.messages != page.messages || before.has_older != page.has_older);
    open.drawn.replace(Some(page.clone()));
    if messages_changed {
        draw_messages(state, open, &page, keep);
    }
    saw(state);
}

/// Where the page's view goes as it is drawn again.
enum Keep {
    /// At the newest: the page just opened.
    Foot,
    /// At the newest if it was there: a reply came.
    FootIfThere,
    /// Where the person reads: older replies came in above.
    Place,
}

fn draw_messages(state: &State, open: &AliveThread, page: &ThreadPage, keep: Keep) {
    let Some(view) = state.view.upgrade() else { return };
    let adjustment = open.scrolled.vadjustment();
    let at_foot = adjustment.value() + adjustment.page_size() >= adjustment.upper() - 4.0;
    let below = adjustment.upper() - adjustment.value();
    while let Some(child) = open.messages.first_child() {
        open.messages.remove(&child);
    }
    if page.has_older {
        // Translators: at the top of a thread's page, while it has older replies than shown.
        let older = gtk::Button::builder().label(tr("Show Older Replies")).css_classes(["flat"]).halign(gtk::Align::Center).margin_top(6).build();
        let thread_id = open.id;
        older.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| state.account.older_thread(&state.token, thread_id)
        ));
        open.messages.append(&older);
    }
    let own_user = view.own_user().to_string();
    let mut previous: Option<(String, i64)> = None;
    for message in page.messages.iter().filter(|message| message.is_visible() && !message.is_system()) {
        let own = message.actor_id == own_user && message.actor_type == vox_core::talk_api::chat::ActorType::Users;
        let author = format!("{:?}/{}", message.actor_type, message.actor_id);
        let grouped = previous.as_ref().is_some_and(|(before, at)| *before == author && message.timestamp - at < vox_core::rows::GROUP_SECONDS);
        previous = Some((author, message.timestamp));
        open.messages.append(&crate::message::thread_message_row(&view, message, grouped, own));
    }
    // Laid out first, then placed: the new height is known only once the rows are measured.
    match keep {
        Keep::Foot => to_foot(&open.scrolled),
        Keep::FootIfThere if at_foot => to_foot(&open.scrolled),
        Keep::FootIfThere => {}
        Keep::Place => {
            let scrolled = open.scrolled.clone();
            glib::idle_add_local_once(move || {
                let adjustment = scrolled.vadjustment();
                adjustment.set_value((adjustment.upper() - below).max(0.0));
            });
        }
    }
}

/// The page's view kept at its newest over the next frames, while a page just pushed is laid out and its rows are
/// measured; the person scrolling up first ends it.
fn to_foot(scrolled: &gtk::ScrolledWindow) {
    let frames = Cell::new(30);
    let put = Cell::new(None::<f64>);
    scrolled.add_tick_callback(move |scrolled, _| {
        let adjustment = scrolled.vadjustment();
        let foot = (adjustment.upper() - adjustment.page_size()).max(0.0);
        // Moved up by more than the list shrinking explains: the person scrolled.
        if put.get().is_some_and(|value| adjustment.value() < value.min(foot) - 1.0) {
            return glib::ControlFlow::Break;
        }
        adjustment.set_value(foot);
        put.set(Some(foot));
        frames.set(frames.get() - 1);
        if frames.get() == 0 { glib::ControlFlow::Break } else { glib::ControlFlow::Continue }
    });
}

/// The thread's page shows, in the panel that shows, in the window in front: its replies are seen, and its summary in
/// the timeline drops its mark (`ConversationView::saw_thread`).
fn saw(state: &State) {
    let Some(open) = state.open.borrow().as_ref().and_then(OpenThread::alive) else { return };
    let Some(view) = state.view.upgrade() else { return };
    let showing = state.navigation.visible_page().is_some_and(|page| page == open.page) && open.page.is_mapped();
    let in_front = open.page.root().and_downcast::<gtk::Window>().is_some_and(|window| window.is_active());
    let newest = open.drawn.borrow().as_ref().and_then(|page| page.messages.iter().map(|message| message.id).max());
    if let (true, true, Some(newest)) = (showing, in_front, newest) {
        view.saw_thread(open.id, newest);
    }
}
