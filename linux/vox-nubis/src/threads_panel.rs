//! Threads in the conversation's details panel (Talk's `threads`; DESIGN.md, "Threads"): its Threads row pushes the
//! conversation's recent threads, and a thread's page over them, in the panel's `AdwNavigationView`, beside the
//! conversation (over it in a narrow window, as the details are), as GNOME's utility panes hold what goes with the
//! main view. The threads list marks a thread with new replies (`vox_core::threads::Seen`, the timeline's count) with
//! an accent dot and "2 new replies"; New Thread starts one with a title; Rename Thread… is in a thread's page and its
//! row, for its author and the conversation's moderators (`vox_core::allowed::Here::rename_thread`).
//!
//! A thread's page draws its messages as the timeline draws them (`message::thread_message_row`: bubbles, pictures,
//! files, reactions, links, mentions, the message menu), oldest first, older pages as the person scrolls up; it has a
//! reply field, and a bell menu with Talk's four levels for how the thread notifies (following it). Showing the
//! thread reads its replies, so its summary in the timeline drops its mark. The timeline shows a thread in place under
//! its first message; this is where all of a long one is read, and where threads are found.

use vox_core::talk_api::IntentTicket;
use crate::conversation::ConversationView;
use crate::tasks;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;
use gtk::gio;
use vox_core::talk_api::chat::Message;
use vox_core::talk_api::threads::ThreadInfo;
use vox_core::threads::{ThreadList, THREAD_LEVELS};
use vox_core::talk_api::Client;
use vox_core::i18n::{fill, tr};

/// How many of a thread's messages a page brings: the newest at first, then older ones as the person scrolls up.
const THREAD_PAGE: u32 = 100;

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
/// The list follows the messages that come into the conversation's timeline while it is open
/// (`vox_core::threads::ThreadList`): a reply's count and the newest activity change without opening it again, and a
/// thread's new replies are marked as the timeline counts them.
fn open(conversation: &Rc<ConversationView>, opening: Opening) {
    let Some(details) = conversation.details() else { return };
    let (client, token) = (conversation.session.client.clone(), conversation.token.clone());
    let navigation = details.navigation().clone();
    navigation.pop_to_tag("details");
    details.show();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).valign(gtk::Align::Start).build();
    let header = adw::HeaderBar::new();
    // Translators: the title of the page listing a conversation's threads (replies gathered under a first message), in
    // the conversation's details.
    let (page, _) = panel_page(tr("Threads"), "threads", &header, &gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build());
    navigation.push(&page);

    let state = Rc::new((client, token, navigation, Rc::downgrade(conversation), RefCell::new(None), Shared { threads: RefCell::new(None), list: list.downgrade(), unread: RefCell::new(Vec::new()) }));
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
    if state.2.root().is_some() {
        watch(&state.2);
    } else {
        let watched = Cell::new(false);
        state.2.connect_realize(move |navigation| {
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
        // The new replies as the timeline counts them now: a thread seen there loses its mark here too.
        let unread = unread_of(&state);
        let unread_changed = *state.5.unread.borrow() != unread;
        if changed || unread_changed {
            fill_list(&list, &state, state.5.threads.borrow().as_ref(), None);
        }
        follow_open_thread(&state, messages, held, state.5.threads.borrow().as_ref());
        true
    }));
}

/// The threads with new replies, by their first messages, and how many each has, as the timeline counts them.
fn unread_of(state: &State) -> Vec<(i64, u32)> {
    state.3.upgrade().map(|view| view.unread_threads().iter().map(|thread| (thread.root, thread.replies)).collect()).unwrap_or_default()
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

/// The thread whose page shows follows the timeline: a message of it (another person's reply, an edit, a deletion,
/// a reaction, as the timeline holds them) reads the thread again, and a rename changes the page's title.
fn follow_open_thread(state: &State, messages: &[Message], held: &[Message], threads: Option<&ThreadList>) {
    let Some(open) = state.4.borrow().as_ref().and_then(OpenThread::alive) else { return };
    let thread_id = open.id;
    let fingerprint = thread_fingerprint(held, thread_id);
    let changed = open.fingerprint.replace(fingerprint) != fingerprint;
    if changed || messages.iter().any(|message| message.thread() == Some(thread_id)) {
        load_thread(state, &open, None);
    }
    let title = threads.and_then(|known| known.get(thread_id)).map(|info| info.thread.title.as_str()).filter(|title| !title.is_empty());
    if let Some(title) = title.filter(|title| open.page.title() != *title) {
        open.page.set_title(title);
    }
}

/// What the timeline holds of a thread, as its rows would show it: changes with a reply, an edit, a reaction.
fn thread_fingerprint(held: &[Message], thread_id: i64) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for message in held.iter().filter(|message| message.thread() == Some(thread_id)) {
        vox_core::rows::fingerprint_message(message, false).hash(&mut hasher);
    }
    hasher.finish()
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
    let unread = unread_of(state);
    state.5.unread.replace(unread.clone());
    let ordered = threads.ordered();
    if ordered.is_empty() {
        list.append(&adw::ActionRow::builder().title(tr("No threads yet")).build());
    }
    for info in ordered {
        let thread = &info.thread;
        let replies = vox_core::threads::replies_line(thread.num_replies);
        let new_replies = unread.iter().find(|(root, _)| *root == thread.id).map(|(_, count)| *count);
        let title = glib::markup_escape_text(&thread.title);
        let row = adw::ActionRow::builder()
            // New replies: the title bold, as an unread conversation's name is in the list.
            .title(if new_replies.is_some() { format!("<b>{title}</b>") } else { title.to_string() })
            // Translators: under a thread's title in the conversation's Threads page: {replies} counts its replies ("3
            // replies"), {time} is its last activity (a clock time or a date).
            .subtitle(fill(tr("{replies} · {time}"), &[("replies", &replies), ("time", &crate::util::short_time(thread.last_activity))]))
            .activatable(true)
            .build();
        if let Some(count) = new_replies {
            let line = vox_core::threads::new_replies_line(count);
            let mark = gtk::Box::builder().spacing(6).valign(gtk::Align::Center).build();
            mark.append(&gtk::Box::builder().css_classes(["thread-dot"]).valign(gtk::Align::Center).build());
            mark.append(&gtk::Label::builder().label(&line).css_classes(["caption-heading", "accent"]).build());
            row.add_suffix(&mark);
            row.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Description(&line)]);
        }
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
            tasks::run(async move { client.rename_thread(&IntentTicket::person(), &token, thread_id, &title).await }, glib::clone!(
                #[strong]
                state,
                move |result| match result {
                    Ok(info) => renamed(&state, info),
                    Err(error) => {
                        toast(&state, &vox_core::failure::say(vox_core::failure::Action::RenameThread, &error));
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
    if let Some(open) = state.4.borrow().as_ref().and_then(OpenThread::alive) {
        if open.id == id {
            open.page.set_title(&title);
        }
    }
}

/// What the pages share: the threads as last known (`None` until the server answers), the list they fill, and the
/// new replies the list's rows were marked with.
struct Shared {
    threads: RefCell<Option<ThreadList>>,
    list: glib::WeakRef<gtk::ListBox>,
    unread: RefCell<Vec<(i64, u32)>>,
}

/// The client, the conversation's token, the panel's pages, the conversation's view (its timeline follows a thread
/// started here, and draws the thread's messages), the thread whose page was pushed last, and what the parts share.
type State = Rc<(Client, String, adw::NavigationView, std::rc::Weak<ConversationView>, RefCell<Option<OpenThread>>, Shared)>;

/// A thread's page, while it lives: its id, where its messages are drawn, the page, the messages fetched (by id,
/// oldest first), whether older ones are there, and what the timeline held of it when last drawn.
struct OpenThread {
    id: i64,
    messages: glib::WeakRef<gtk::Box>,
    scrolled: glib::WeakRef<gtk::ScrolledWindow>,
    page: glib::WeakRef<adw::NavigationPage>,
    fetched: Rc<RefCell<BTreeMap<i64, Message>>>,
    has_older: Rc<Cell<bool>>,
    loading_older: Rc<Cell<bool>>,
    fingerprint: Rc<Cell<u64>>,
}

/// An open thread's page with its parts alive.
struct AliveThread {
    id: i64,
    messages: gtk::Box,
    scrolled: gtk::ScrolledWindow,
    page: adw::NavigationPage,
    fetched: Rc<RefCell<BTreeMap<i64, Message>>>,
    has_older: Rc<Cell<bool>>,
    loading_older: Rc<Cell<bool>>,
    fingerprint: Rc<Cell<u64>>,
}

impl OpenThread {
    fn alive(&self) -> Option<AliveThread> {
        Some(AliveThread {
            id: self.id,
            messages: self.messages.upgrade()?,
            scrolled: self.scrolled.upgrade()?,
            page: self.page.upgrade()?,
            fetched: self.fetched.clone(),
            has_older: self.has_older.clone(),
            loading_older: self.loading_older.clone(),
            fingerprint: self.fingerprint.clone(),
        })
    }
}

/// A thread's page pushed: its messages, its bell menu (how it notifies), Rename Thread… where the person may, and its
/// reply field, which it answers.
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
    state.2.push(&page);
    let open = OpenThread {
        id: thread_id,
        messages: messages.downgrade(),
        scrolled: scrolled.downgrade(),
        page: page.downgrade(),
        fetched: Rc::new(RefCell::new(BTreeMap::new())),
        has_older: Rc::new(Cell::new(false)),
        loading_older: Rc::new(Cell::new(false)),
        fingerprint: Rc::new(Cell::new(0)),
    };
    let alive = open.alive();
    state.4.replace(Some(open));
    if let Some(alive) = alive {
        load_thread(state, &alive, None);
    }
    // Older replies as the person scrolls to the top.
    scrolled.connect_edge_reached(glib::clone!(
        #[strong]
        state,
        move |_, edge| {
            if edge == gtk::PositionType::Top {
                load_older(&state);
            }
        }
    ));
    // Shown again (back from a page over it, or the panel opened), the thread is seen again.
    page.connect_shown(glib::clone!(
        #[strong]
        state,
        move |_| saw(&state)
    ));
    // The rename's menu in the header, and the bell's level, once the thread as the server has it says them.
    let (client, token) = (state.0.clone(), state.1.clone());
    tasks::run(async move { client.thread(&token, thread_id).await }, glib::clone!(
        #[strong]
        state,
        #[weak]
        header,
        #[weak]
        bell,
        #[weak]
        level,
        move |result| {
            let Ok(info) = result else { return };
            show_level(&bell, &level, info.attendee.notification_level);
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
        move || {
            let text = entry.text().trim().to_string();
            if text.is_empty() {
                return;
            }
            entry.set_text("");
            let Some(message) = vox_core::threads::reply(thread_id, &text) else { return };
            let Some(account) = state.3.upgrade().map(|view| view.account().clone()) else { return };
            let Some(conversation) = account.key(&state.1) else { return };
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
                            if let Some(open) = state.4.borrow().as_ref().and_then(OpenThread::alive) {
                                load_thread(&state, &open, None);
                            }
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
    if let Some(overlay) = state.2.visible_page().and_then(|page| page.child()).and_downcast::<adw::ToastOverlay>() {
        overlay.add_toast(adw::Toast::new(words));
    } else if let Some(view) = state.3.upgrade() {
        view.toast(words);
    }
}

/// The bell in a thread's header: how the thread notifies the account, Talk's four levels (Default as the
/// conversation, All Messages, Mentions Only, Off), one checked; a choice goes to the server at once.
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
    level.connect_change_state(glib::clone!(
        #[weak]
        button,
        move |action, value| {
            let (Some(state), Some(value)) = (weak.upgrade(), value.and_then(|value| value.get::<String>())) else { return };
            let Some((_, chosen)) = value.parse::<usize>().ok().and_then(|index| THREAD_LEVELS.get(index)).copied() else { return };
            let before = action.state();
            action.set_state(&value.to_variant());
            let (client, token) = (state.0.clone(), state.1.clone());
            tasks::run(async move { client.set_thread_notification_level(&IntentTicket::person(), &token, thread_id, chosen).await }, glib::clone!(
                #[strong]
                state,
                #[weak]
                button,
                #[weak]
                action,
                move |result| match result {
                    Ok(info) => show_level(&button, &action, info.attendee.notification_level),
                    Err(error) => {
                        if let Some(before) = &before {
                            action.set_state(before);
                        }
                        toast(&state, &vox_core::failure::say(vox_core::failure::Action::ThreadNotifications, &error));
                    }
                }
            ));
        }
    ));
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

/// The thread's newest page fetched again (or, with `before`, the page before that message), merged into what the page
/// holds, and drawn.
fn load_thread(state: &State, open: &AliveThread, before: Option<i64>) {
    let (client, token, thread_id) = (state.0.clone(), state.1.clone(), open.id);
    let (fetched, has_older, loading_older) = (open.fetched.clone(), open.has_older.clone(), open.loading_older.clone());
    tasks::run(async move { client.thread_history(&token, thread_id, before, THREAD_PAGE).await }, glib::clone!(
        #[strong]
        state,
        move |result| {
            loading_older.set(false);
            let page = match result {
                Ok(page) => page,
                Err(error) => {
                    toast(&state, &vox_core::failure::say(vox_core::failure::Action::ShowThread, &error));
                    return;
                }
            };
            let first_load = fetched.borrow().is_empty();
            // The first page says whether there is more before it; an older page says so for itself.
            if first_load || before.is_some() {
                has_older.set(page.messages.len() as u32 >= THREAD_PAGE);
            }
            {
                let mut held = fetched.borrow_mut();
                for message in page.messages {
                    if message.thread() == Some(thread_id) {
                        held.insert(message.id, message);
                    }
                }
            }
            let Some(open) = state.4.borrow().as_ref().filter(|open| open.id == thread_id).and_then(OpenThread::alive) else { return };
            draw(&state, &open, if before.is_some() { Keep::Place } else if first_load { Keep::Foot } else { Keep::FootIfThere });
            saw(&state);
        }
    ));
}

/// Older replies, once, while there are more.
fn load_older(state: &State) {
    let Some(open) = state.4.borrow().as_ref().and_then(OpenThread::alive) else { return };
    if !open.has_older.get() || open.loading_older.replace(true) {
        return;
    }
    let oldest = open.fetched.borrow().keys().next().copied();
    load_thread(state, &open, oldest);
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

/// The page's messages drawn as the timeline draws them, oldest first, each as the timeline holds it where it does
/// (its reactions and edits as they are now), one person's messages a few minutes apart under one header.
fn draw(state: &State, open: &AliveThread, keep: Keep) {
    let Some(view) = state.3.upgrade() else { return };
    let adjustment = open.scrolled.vadjustment();
    let at_foot = adjustment.value() + adjustment.page_size() >= adjustment.upper() - 4.0;
    let below = adjustment.upper() - adjustment.value();
    while let Some(child) = open.messages.first_child() {
        open.messages.remove(&child);
    }
    if open.has_older.get() {
        // Translators: at the top of a thread's page, while it has older replies than shown.
        let older = gtk::Button::builder().label(tr("Show Older Replies")).css_classes(["flat"]).halign(gtk::Align::Center).margin_top(6).build();
        older.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| load_older(&state)
        ));
        open.messages.append(&older);
    }
    let own_user = view.own_user().to_string();
    let mut previous: Option<(String, i64)> = None;
    let fetched = open.fetched.borrow();
    for fetched_message in fetched.values().filter(|message| message.is_visible() && !message.is_system()) {
        let held = view.held_message(fetched_message.id);
        let message = held.as_ref().unwrap_or(fetched_message);
        let own = message.actor_id == own_user && message.actor_type == vox_core::talk_api::chat::ActorType::Users;
        let author = format!("{:?}/{}", message.actor_type, message.actor_id);
        let grouped = previous.as_ref().is_some_and(|(before, at)| *before == author && message.timestamp - at < vox_core::rows::GROUP_SECONDS);
        previous = Some((author, message.timestamp));
        open.messages.append(&crate::message::thread_message_row(&view, message, grouped, own));
    }
    drop(fetched);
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
    let Some(open) = state.4.borrow().as_ref().and_then(OpenThread::alive) else { return };
    let Some(view) = state.3.upgrade() else { return };
    let showing = state.2.visible_page().is_some_and(|page| page == open.page) && open.page.is_mapped();
    let in_front = open.page.root().and_downcast::<gtk::Window>().is_some_and(|window| window.is_active());
    let newest = open.fetched.borrow().keys().next_back().copied();
    if let (true, true, Some(newest)) = (showing, in_front, newest) {
        view.saw_thread(open.id, newest);
    }
}
