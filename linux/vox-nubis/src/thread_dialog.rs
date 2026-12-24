//! The thread view (Talk's `threads`): a conversation's recent threads, one thread's messages with a reply field, and
//! New Thread, which starts one with a title, and Rename Thread… in a thread's page and its row, for its author and
//! the conversation's moderators (`vox_core::allowed::Here::rename_thread`). The timeline shows a thread in place
//! under its first message (DESIGN.md, "Threads"); this is where all of a long one is read, and where the threads are
//! found from the conversation's menu.

use crate::conversation::ConversationView;
use crate::tasks;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use gtk::gio;
use vox_core::talk_api::chat::Message;
use vox_core::talk_api::threads::ThreadInfo;
use vox_core::threads::ThreadList;
use vox_core::talk_api::Client;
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

/// The list follows the messages that come into the conversation's timeline while it is open
/// (`vox_core::threads::ThreadList`): a reply's count and the newest activity change without opening it again.
fn open(conversation: &Rc<ConversationView>, opening: Opening) {
    let (client, token) = (conversation.session.client.clone(), conversation.token.clone());
    let parent = conversation.widget().root().map(|root| root.upcast::<gtk::Widget>());
    // Translators: the title of the dialog listing a conversation's threads (replies gathered under a first message).
    let dialog = adw::Dialog::builder().title(tr("Threads")).content_width(480).content_height(600).build();
    let navigation = adw::NavigationView::new();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).valign(gtk::Align::Start).build();
    let view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    view.add_top_bar(&header);
    view.set_content(Some(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).build()));
    navigation.push(&adw::NavigationPage::new(&view, tr("Threads")));
    // A refused rename says so here, over the dialog, where the window's toasts would be hidden.
    let toasts = adw::ToastOverlay::new();
    toasts.set_child(Some(&navigation));
    dialog.set_child(Some(&toasts));
    dialog.present(parent.as_ref());

    let state = Rc::new((client, token, navigation, Rc::downgrade(conversation), RefCell::new(None), Shared { threads: RefCell::new(None), list: list.downgrade(), toasts: toasts.downgrade() }));
    // Starting a thread where the person may write and the server has threads; not offered where it can never be.
    if conversation.here().start_thread() {
        // Translators: the button in the Threads dialog's header, and the menus' item, that starts a thread.
        let new = gtk::Button::builder().icon_name("list-add-symbolic").tooltip_text(tr("New Thread…")).build();
        new.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| new_thread(&state)
        ));
        header.pack_start(&new);
    }
    match opening {
        Opening::List => {}
        Opening::Thread(id, title) => {
            open_thread(&state, id, &title);
        }
        Opening::NewThread => new_thread(&state),
    }
    // The threads as last fetched, then as the timeline's messages change them; `None` until the server answers.
    let (client, token) = (state.0.clone(), state.1.clone());
    tasks::run(async move { client.recent_threads(&token, 50).await }, glib::clone!(
        #[weak]
        list,
        #[strong]
        state,
        move |result| {
            match result {
                Ok(infos) => {
                    let mut known = ThreadList::default();
                    known.apply_infos(infos);
                    state.5.threads.replace(Some(known));
                    fill_list(&list, &state, state.5.threads.borrow().as_ref(), None);
                }
                Err(error) => list.append(&adw::ActionRow::builder().title(glib::markup_escape_text(&vox_core::failure::say(vox_core::failure::Action::ShowThread, &error))).build()),
            }
        }
    ));
    let (weak_list, weak_state) = (list.downgrade(), Rc::downgrade(&state));
    conversation.watch_threads(Box::new(move |messages: &[Message], held: &[Message]| {
        let (Some(list), Some(state)) = (weak_list.upgrade(), weak_state.upgrade()) else { return false };
        let changed = match state.5.threads.borrow_mut().as_mut() {
            // Oldest first, so the newest message of a thread has the last word on its count.
            // Every message is applied: a later one may change another thread.
            Some(known) => {
                let followed = messages.iter().filter(|message| known.apply_message(message).is_some()).count();
                // A rename shows as the first message renamed, which is not new (`ThreadList::apply_title`).
                let renamed = held.iter().filter(|message| known.apply_title(message).is_some()).count();
                followed + renamed > 0
            }
            None => false,
        };
        if changed {
            fill_list(&list, &state, state.5.threads.borrow().as_ref(), None);
        }
        follow_open_thread(&state, messages, state.5.threads.borrow().as_ref());
        true
    }));
}

/// The thread whose page shows follows the timeline: a message of it (another person's reply, an edit, a deletion)
/// reads the thread again, and a rename changes the page's title.
fn follow_open_thread(state: &State, messages: &[Message], threads: Option<&ThreadList>) {
    let Some((thread_id, shown, page)) = state.4.borrow().as_ref().and_then(OpenThread::alive) else { return };
    if messages.iter().any(|message| message.thread() == Some(thread_id)) {
        load_thread(state, thread_id, &shown);
    }
    let title = threads.and_then(|known| known.get(thread_id)).map(|info| info.thread.title.as_str()).filter(|title| !title.is_empty());
    if let Some(title) = title.filter(|title| page.title() != *title) {
        page.set_title(title);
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
    state.2.push(&adw::NavigationPage::new(&view, tr("New Thread")));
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
            let (client, token, busy) = (state.0.clone(), state.1.clone(), busy.clone());
            tasks::run(async move { client.send_message(&token, &first).await }, glib::clone!(
                #[strong]
                state,
                #[weak]
                why,
                #[weak]
                button,
                move |result| match result {
                    Ok(sent) => {
                        // The first message shows in the timeline as it comes, as a sent message does.
                        if let Some(view) = state.3.upgrade() {
                            view.jump_to_foot();
                        }
                        state.2.pop();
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

/// The list's rows, newest activity first, made again from what is known of the threads. With `focus`, that
/// thread's menu button takes the focus, as it had it before the rows were made again.
fn fill_list(list: &gtk::ListBox, state: &State, threads: Option<&ThreadList>, focus: Option<i64>) {
    let Some(threads) = threads else { return };
    list.remove_all();
    let ordered = threads.ordered();
    if ordered.is_empty() {
        list.append(&adw::ActionRow::builder().title(tr("No threads yet")).build());
    }
    for info in ordered {
        let thread = &info.thread;
        let replies = vox_core::threads::replies_line(thread.num_replies);
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&thread.title))
            .subtitle(format!("{replies} · {}", crate::util::short_time(thread.last_activity)))
            .activatable(true)
            .build();
        // Its actions, where the person may rename it: its author, or a moderator.
        if may_rename(state, info) {
            let menu = thread_menu(state, thread.id, &thread.title, false);
            row.add_suffix(&menu);
            if focus == Some(thread.id) {
                glib::idle_add_local_once(move || {
                    menu.grab_focus();
                });
            }
        }
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let (id, title) = (thread.id, thread.title.clone());
        row.connect_activated(glib::clone!(
            #[strong]
            state,
            move |_| {
                open_thread(&state, id, &title);
            }
        ));
        list.append(&row);
    }
}

/// Whether the person may rename this thread (`Here::rename_thread`): its first message's author, or an owner or a
/// moderator, where they may write.
fn may_rename(state: &State, info: &ThreadInfo) -> bool {
    let Some(view) = state.3.upgrade() else { return false };
    view.here().rename_thread(vox_core::threads::own_first(info, view.own_user()))
}

/// A thread's menu: Rename Thread…, on its row (`in_header` false) and in its page's header bar.
fn thread_menu(state: &State, thread_id: i64, title: &str, in_header: bool) -> gtk::MenuButton {
    let menu = gio::Menu::new();
    // Translators: in a thread's menu, on its row in the Threads dialog and in its page's header bar.
    menu.append(Some(tr("Rename Thread…")), Some("thread.rename"));
    let (tooltip, name) = if in_header {
        // Translators: the tooltip and the screen reader's name of the menu button in a thread's page's header bar.
        let both = tr("Thread Menu").to_string();
        (both.clone(), both)
    } else {
        // Translators: the tooltip of the menu button on a thread's row in the Threads dialog.
        let tooltip = tr("Thread Actions").to_string();
        // Translators: what a screen reader says for the menu button on a thread's row in the Threads dialog. {title}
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
        // The title as the dialog knows it now: another client may have renamed it since the menu was made.
        let current = state.5.threads.borrow().as_ref().and_then(|known| known.get(thread_id)).map(|info| info.thread.title.clone());
        rename(&state, thread_id, &current.unwrap_or_else(|| shown_title.clone()));
    });
    group.add_action(&rename_action);
    button.insert_action_group("thread", Some(&group));
    button
}

/// Rename Thread…: a dialog with the title, Rename dimmed until it is a new one Talk takes
/// (`vox_core::threads::new_title`), and the core's words where it is not. Renamed, the list and the thread's page
/// show the new title at once; others see it with the server's `thread_renamed`.
fn rename(state: &State, thread_id: i64, current: &str) {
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
            let (client, token) = (state.0.clone(), state.1.clone());
            tasks::run(async move { client.rename_thread(&token, thread_id, &title).await }, glib::clone!(
                #[strong]
                state,
                move |result| match result {
                    Ok(info) => renamed(&state, info),
                    Err(error) => {
                        if let Some(toasts) = state.5.toasts.upgrade() {
                            toasts.add_toast(adw::Toast::new(&vox_core::failure::say(vox_core::failure::Action::RenameThread, &error)));
                        }
                    }
                }
            ));
        }
    ));
    dialog.present(Some(&state.2));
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

/// The server answered a rename: the thread's row and, where it shows, its page take the new title.
fn renamed(state: &State, info: ThreadInfo) {
    let (id, title) = (info.thread.id, info.thread.title.clone());
    if let Some(known) = state.5.threads.borrow_mut().as_mut() {
        known.apply_infos(vec![info]);
    }
    if let Some(list) = state.5.list.upgrade() {
        // Renamed from its row, the focus stays on that row's menu button, not on the list's first row.
        let in_list = list.root().and_then(|root| root.focus()).is_some_and(|focused| focused.is_ancestor(&list));
        fill_list(&list, state, state.5.threads.borrow().as_ref(), in_list.then_some(id));
    }
    if let Some((open, _, page)) = state.4.borrow().as_ref().and_then(OpenThread::alive) {
        if open == id {
            page.set_title(&title);
        }
    }
}

/// What the dialog's parts share besides the pages: the threads as last known (`None` until the server answers), the
/// list they fill, and the toasts over the dialog.
struct Shared {
    threads: RefCell<Option<ThreadList>>,
    list: glib::WeakRef<gtk::ListBox>,
    toasts: glib::WeakRef<adw::ToastOverlay>,
}

/// The client, the conversation's token, the dialog's pages, the conversation's view (its timeline follows a thread
/// started here), the thread whose page was pushed last, and what the parts share.
type State = Rc<(Client, String, adw::NavigationView, std::rc::Weak<ConversationView>, RefCell<Option<OpenThread>>, Shared)>;

/// A thread's page, while it lives: its id, the box of its messages and the page.
struct OpenThread {
    id: i64,
    messages: glib::WeakRef<gtk::Box>,
    page: glib::WeakRef<adw::NavigationPage>,
}

impl OpenThread {
    fn alive(&self) -> Option<(i64, gtk::Box, adw::NavigationPage)> {
        Some((self.id, self.messages.upgrade()?, self.page.upgrade()?))
    }
}

/// A thread's page pushed: its messages and its reply field, which it answers.
fn open_thread(state: &State, thread_id: i64, title: &str) -> gtk::Entry {
    let messages = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(10).margin_start(12).margin_end(12).margin_top(12).build();
    // Translators: the placeholder of the field that replies in a thread.
    let entry = gtk::Entry::builder().placeholder_text(tr("Reply in thread")).hexpand(true).build();
    let send = gtk::Button::builder().icon_name("vox-send-symbolic").css_classes(["suggested-action", "circular"]).build();
    let composer = gtk::Box::builder().spacing(6).margin_start(12).margin_end(12).margin_top(6).margin_bottom(12).build();
    composer.append(&entry);
    composer.append(&send);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&gtk::ScrolledWindow::builder().child(&messages).vexpand(true).build());
    column.append(&composer);
    let view = adw::ToolbarView::new();
    let header = adw::HeaderBar::new();
    view.add_top_bar(&header);
    view.set_content(Some(&column));
    let page = adw::NavigationPage::new(&view, title);
    state.2.push(&page);
    state.4.replace(Some(OpenThread { id: thread_id, messages: messages.downgrade(), page: page.downgrade() }));
    load_thread(state, thread_id, &messages);
    // Rename Thread… in the header, once the thread as the server has it says the person may.
    let (client, token) = (state.0.clone(), state.1.clone());
    tasks::run(async move { client.thread(&token, thread_id).await }, glib::clone!(
        #[strong]
        state,
        #[weak]
        header,
        move |result| {
            let Ok(info) = result else { return };
            if may_rename(&state, &info) {
                header.pack_end(&thread_menu(&state, thread_id, &info.thread.title, true));
            }
            // Known now, the list follows this thread too (opened from the timeline before the list came).
            if let Some(known) = state.5.threads.borrow_mut().as_mut() {
                if known.get(thread_id).is_none() {
                    known.apply_infos(vec![info]);
                }
            }
        }
    ));
    let submit = Rc::new(glib::clone!(
        #[strong]
        state,
        #[weak]
        entry,
        #[weak]
        messages,
        move || {
            let text = entry.text().trim().to_string();
            if text.is_empty() {
                return;
            }
            entry.set_text("");
            let (client, token) = (state.0.clone(), state.1.clone());
            let Some(message) = vox_core::threads::reply(thread_id, &text) else { return };
            tasks::run(async move { client.send_message(&token, &message).await }, glib::clone!(
                #[strong]
                state,
                #[weak]
                messages,
                move |_| load_thread(&state, thread_id, &messages)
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

fn load_thread(state: &State, thread_id: i64, messages: &gtk::Box) {
    let (client, token) = (state.0.clone(), state.1.clone());
    tasks::run(async move { client.thread_history(&token, thread_id, None, 100).await }, glib::clone!(
        #[weak]
        messages,
        move |result| {
            while let Some(child) = messages.first_child() {
                messages.remove(&child);
            }
            let Ok(page) = result else { return };
            // Oldest first, as a conversation reads.
            for message in page.messages.iter().rev().filter(|message| message.is_visible() && !message.is_system()) {
                let row = gtk::Box::new(gtk::Orientation::Vertical, 2);
                let header = gtk::Box::new(gtk::Orientation::Horizontal, 8);
                header.append(&gtk::Label::builder().label(&message.actor_display_name).css_classes(["message-author"]).build());
                header.append(&gtk::Label::builder().label(crate::util::clock(message.timestamp)).css_classes(["dim-label", "message-time"]).build());
                row.append(&header);
                let text = vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters);
                row.append(&gtk::Label::builder().label(text).wrap(true).xalign(0.0).selectable(true).build());
                messages.append(&row);
            }
        }
    ));
}
