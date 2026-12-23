//! A message in the timeline (DESIGN.md, "The timeline"): grouped under its author, its rich text, files, link
//! preview, the message it replies to, reactions, and its state; system messages as one quiet line; days apart.

use crate::conversation::{Command, ConversationView, RowInfo};
use crate::menus;
use crate::tasks;
use crate::util;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;
use vox_core::links::{preview_links, PreviewState};
use vox_core::talk_api::chat::{Message, Parent};
use vox_core::talk_api::references::LinkPreview;
use vox_core::talk_api::rich::{FileRef, MentionKind, Segment};
use crate::shrink::ShrinkBin;
use vox_core::timeline::{Gap, Outgoing, OutgoingContent, OutgoingState};
use vox_core::i18n::{fill, to_translate, tr, tr_in, tr_n};

/// What the timeline shows.
#[derive(Clone, Debug)]
pub enum Item {
    Message(Box<Message>),
    Pending(Outgoing),
    /// Messages not loaded between two runs (`vox_core::timeline::Gap`).
    Gap(Gap),
    /// A thread's summary under its first message, with the replies held.
    Thread(Box<ThreadItem>),
    /// A reply under its open thread's summary.
    ThreadReply(Box<Message>),
    /// A reply on its way into an open thread, under its replies.
    ThreadPending(Outgoing),
}

/// A thread's summary, as `vox_core::timeline::ThreadSummary` gives it.
#[derive(Clone, Debug)]
pub struct ThreadItem {
    pub root: i64,
    /// Who wrote the first message: under one's own, the summary keeps to one's own side.
    pub root_actor: String,
    pub title: String,
    pub replies: u32,
    /// The newest reply's author and time.
    pub last: Option<(String, i64)>,
    /// The replies held, which count as unread like any message.
    pub held: Vec<Message>,
    pub open: bool,
    pub not_shown: u32,
    pub newest: i64,
}

impl ThreadItem {
    pub fn from_summary(summary: &vox_core::timeline::ThreadSummary) -> Self {
        Self {
            root: summary.root.id,
            root_actor: summary.root.actor_id.clone(),
            title: summary.title.clone(),
            replies: summary.replies,
            last: summary.last.map(|last| (author_name(last), last.timestamp)),
            held: summary.held.iter().map(|message| (*message).clone()).collect(),
            open: summary.open,
            not_shown: summary.not_shown,
            newest: summary.newest(),
        }
    }
}

/// The messages the items hold, a thread's folded replies among them (once each): for counting what is unread.
pub fn held_messages(items: &[Item]) -> impl Iterator<Item = &Message> {
    items.iter().flat_map(|item| -> Box<dyn Iterator<Item = &Message> + '_> {
        match item {
            Item::Message(message) => Box::new(std::iter::once(message.as_ref())),
            Item::Thread(thread) => Box::new(thread.held.iter()),
            _ => Box::new(std::iter::empty()),
        }
    })
}

/// Messages from one person this close together share one header.
const GROUP_SECONDS: i64 = 300;
/// The app's own type for a file or message dragged out of a timeline, to pass on to another conversation.
pub const PASSED_MIME: &str = "application/x-vox-nubis-share";
/// A file larger than this, dragged out to another app, is offered as its link rather than fetched.
const DRAG_FETCH_LIMIT: u64 = 20 * 1024 * 1024;

/// A file or a message dragged from a timeline onto another conversation, written as lines so the drag needs no
/// more than text: the kind, the conversation it came from, then the file's path and name, or the author and text.
pub enum Passed {
    File { from: String, path: String, name: String },
    Message { from: String, author: String, text: String },
}

impl Passed {
    fn encode(&self) -> String {
        match self {
            Passed::File { from, path, name } => format!("file\n{from}\n{path}\n{name}"),
            Passed::Message { from, author, text } => format!("message\n{from}\n{author}\n{text}"),
        }
    }

    pub fn parse(text: &str) -> Option<Passed> {
        let mut lines = text.splitn(4, '\n');
        let (kind, from, first, rest) = (lines.next()?, lines.next()?.to_string(), lines.next()?.to_string(), lines.next()?.to_string());
        match kind {
            "file" => Some(Passed::File { from, path: first, name: rest }),
            "message" => Some(Passed::Message { from, author: first, text: rest }),
            _ => None,
        }
    }

    pub fn source_conversation(&self) -> &str {
        match self {
            Passed::File { from, .. } | Passed::Message { from, .. } => from,
        }
    }
}

/// A message dragged: to another conversation it is forwarded, to another app it is its text.
fn drag_message(view: &Rc<ConversationView>, widget: &impl IsA<gtk::Widget>, message: &Message) {
    let text = vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters);
    if text.trim().is_empty() {
        return;
    }
    let passed = Passed::Message { from: view.token.clone(), author: message.actor_display_name.clone(), text: text.clone() };
    let content = gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_bytes(PASSED_MIME, &glib::Bytes::from_owned(passed.encode().into_bytes())),
        gdk::ContentProvider::for_value(&text.to_value()),
    ]);
    let source = gtk::DragSource::builder().actions(gdk::DragAction::COPY).build();
    // A drag that starts on a link card, a file or a picture in the bubble is theirs, not the message's.
    source.connect_prepare(move |source, x, y| {
        let bubble = source.widget()?;
        let mut picked = bubble.pick(x, y, gtk::PickFlags::DEFAULT);
        while let Some(widget) = picked {
            if widget == bubble {
                break;
            }
            if widget.has_css_class("link-card") || widget.has_css_class("file-card") || widget.is::<gtk::Picture>() {
                return None;
            }
            picked = widget.parent();
        }
        Some(content.clone())
    });
    widget.add_controller(source);
}

/// A file or picture dragged: to another conversation it is shared there; to another app it is the file itself,
/// fetched into the cache as the drag starts (or its link, when it is too large to fetch quickly).
fn drag_file(view: &Rc<ConversationView>, widget: &impl IsA<gtk::Widget>, file: &FileRef) {
    let source = gtk::DragSource::builder().actions(gdk::DragAction::COPY).build();
    let (view, file) = (Rc::downgrade(view), file.clone());
    source.connect_prepare(move |_, _, _| {
        let view = view.upgrade()?;
        let passed = Passed::File { from: view.token.clone(), path: file.path.clone(), name: file.name.clone() };
        let mut providers = vec![gdk::ContentProvider::for_bytes(PASSED_MIME, &glib::Bytes::from_owned(passed.encode().into_bytes()))];
        if file.size.unwrap_or(0) <= DRAG_FETCH_LIMIT {
            let folder = view.store.dragged_folder().join(&file.id);
            let local = folder.join(&file.name);
            if !local.exists() {
                let (client, user, source_path, target) = (view.session.client.clone(), view.own_user().to_string(), file.path.clone(), local.clone());
                tasks::runtime().spawn(async move {
                    let _ = tokio::fs::create_dir_all(&folder).await;
                    let partial = target.with_extension("partial");
                    if let Ok(mut writer) = tokio::fs::File::create(&partial).await {
                        if client.download_to(&user, &source_path, &mut writer, |_| {}).await.is_ok() {
                            let _ = tokio::fs::rename(&partial, &target).await;
                        }
                    }
                });
            }
            let list = gdk::FileList::from_array(&[gtk::gio::File::for_path(&local)]);
            providers.push(gdk::ContentProvider::for_value(&list.to_value()));
        } else if let Some(link) = &file.link {
            providers.push(gdk::ContentProvider::for_value(&link.to_value()));
        }
        Some(gdk::ContentProvider::new_union(&providers))
    });
    widget.add_controller(source);
}

/// A link dragged out: its address, as a link and as text.
fn drag_link(widget: &impl IsA<gtk::Widget>, url: &str) {
    let content = gdk::ContentProvider::new_union(&[
        gdk::ContentProvider::for_bytes("text/uri-list", &glib::Bytes::from_owned(format!("{url}\r\n").into_bytes())),
        gdk::ContentProvider::for_value(&url.to_value()),
    ]);
    widget.add_controller(gtk::DragSource::builder().actions(gdk::DragAction::COPY).content(&content).build());
}

/// This many system messages in a row, or more, fold into one line.
const SYSTEM_RUN: usize = 3;

/// Pictures sent alone this close together share one bubble.
const PICTURE_RUN_SECONDS: i64 = 120;

/// A row of the timeline: what it shows, and its widget, built the first time the list view shows it
/// ([`widget`]). The list's model holds these, so a page of messages costs a plan per row, not a widget tree; rows
/// that never come into view are never built.
pub struct Row {
    /// The key it was made under (`kept`), or took over (`adopt`): a row reached under another key (a picture in a
    /// group) is not changed in place for it.
    key: RefCell<String>,
    plan: RefCell<Plan>,
    widget: RefCell<Option<gtk::Widget>>,
}

/// What a row shows, enough to build its widget.
enum Plan {
    NewMessages,
    Day(String),
    SystemRun(Vec<Message>),
    System(Box<Message>),
    Message { message: Box<Message>, grouped: bool, own: bool },
    Pictures { run: Vec<Message>, grouped: bool, own: bool },
    Pending { outgoing: Outgoing, in_thread: bool },
    Gap(Gap),
    Thread(Box<ThreadItem>),
    ThreadReply { message: Box<Message>, own: bool },
    /// The timeline's last row: who is typing, its line there whether or not anyone is.
    Typing,
}

/// A row of the timeline in the list's model.
pub type RowObject = glib::BoxedAnyObject;

fn row_object(key: String, plan: Plan) -> RowObject {
    glib::BoxedAnyObject::new(Row { key: RefCell::new(key), plan: RefCell::new(plan), widget: RefCell::new(None) })
}

/// The row `old`, which the list is dropping, takes over what the new row `new` shows, and its widget is made again in
/// the list item that shows it (`ConversationView::remake`): the item stays, so the list keeps its place, where a
/// new item standing in for the old one made the view move by about the row's height (a picture run split by a
/// deletion, a pending message become sent, system messages folding into a run). Returns whether it did: not for a
/// new row that is built already.
pub fn adopt(view: &ConversationView, old: &RowObject, new: &RowObject) -> bool {
    let (old_row, new_row) = (old.borrow::<Row>(), new.borrow::<Row>());
    if new_row.widget.borrow().is_some() {
        return false;
    }
    old_row.key.replace(new_row.key.borrow().clone());
    std::mem::swap(&mut *old_row.plan.borrow_mut(), &mut *new_row.plan.borrow_mut());
    let widget = old_row.widget.take();
    drop((old_row, new_row));
    if let Some(widget) = widget {
        view.remake(old, widget);
    }
    true
}

/// The row's widget, built now if it was not yet (as the list view binds it, or a jump goes to it).
pub fn widget(view: &Rc<ConversationView>, row: &RowObject) -> gtk::Widget {
    let row = row.borrow::<Row>();
    if let Some(widget) = row.widget.borrow().as_ref() {
        return widget.clone();
    }
    let widget = build(view, &row.plan.borrow());
    row.widget.replace(Some(widget.clone()));
    widget
}

/// The row's widget, if it was built.
pub fn built(row: &RowObject) -> Option<gtk::Widget> {
    row.borrow::<Row>().widget.borrow().clone()
}

/// Whether the row is one the keyboard moves to: not the line of who is typing.
pub fn takes_focus(row: &RowObject) -> bool {
    !matches!(*row.borrow::<Row>().plan.borrow(), Plan::Typing)
}

fn build(view: &Rc<ConversationView>, plan: &Plan) -> gtk::Widget {
    match plan {
        Plan::NewMessages => {
            let widget = new_messages_line();
            // Translators: what a screen reader says for the line above the first unread message.
            view.describe_row(&widget, RowInfo::text(tr("New messages")));
            widget
        }
        Plan::Day(text) => {
            let widget = day_separator(text);
            view.describe_row(&widget, RowInfo::text(text));
            widget
        }
        Plan::SystemRun(events) => {
            let events: Vec<&Message> = events.iter().collect();
            let widget = system_run_row(&events);
            view.describe_row(&widget, RowInfo { newest: events[events.len() - 1].id, ..RowInfo::text(&system_run_label(&events)) });
            widget
        }
        Plan::System(message) => {
            let widget = system_row(message);
            view.describe_row(&widget, RowInfo { newest: message.id, ..RowInfo::text(&format!("{}, {}", system_text(message), util::clock(message.timestamp))) });
            widget
        }
        Plan::Message { message, grouped, own } => message_row(view, message, *grouped, *own, false),
        Plan::Pictures { run, grouped, own } => picture_group_row(view, &run.iter().collect::<Vec<_>>(), *grouped, *own),
        Plan::Pending { outgoing, in_thread } => {
            let widget = pending_row(view, outgoing);
            if *in_thread {
                widget.add_css_class("thread-reply");
                widget.set_margin_start(widget.margin_start() + THREAD_INDENT);
            }
            widget
        }
        Plan::Gap(gap) => gap_row(view, *gap),
        Plan::Thread(thread) => thread_row(view, thread),
        Plan::ThreadReply { message, own } => {
            let widget = message_row(view, message, false, *own, true);
            widget.add_css_class("thread-reply");
            widget.set_margin_start(widget.margin_start() + THREAD_INDENT);
            widget
        }
        Plan::Typing => {
            // The view's one label, which changes in place as people start and stop typing.
            let row = gtk::Box::builder().margin_start(INSET + AVATAR + AVATAR_GAP).margin_end(INSET).margin_top(4).margin_bottom(4).build();
            let label = view.typing_label();
            if let Some(parent) = label.parent().and_downcast::<gtk::Box>() {
                parent.remove(label);
            }
            row.append(label);
            // Translators: what a screen reader says for the line under the timeline naming who is typing.
            view.describe_row(&row, RowInfo::text(tr("Who is typing")));
            row.upcast()
        }
    }
}

/// A row from the cache while it shows the same (its fingerprint); the same row shown anew where what it shows changed
/// (a reaction, an edit), so the list keeps its item and its place; else a new one, kept under `key`.
fn kept(view: &ConversationView, key: String, fingerprint: u64, plan: impl FnOnce() -> Plan) -> RowObject {
    if let Some(row) = view.cached_row(&key, fingerprint) {
        return row;
    }
    if let Some(row) = view.cached_row_any(&key).filter(|row| *row.borrow::<Row>().key.borrow() == key) {
        let old = {
            let inner = row.borrow::<Row>();
            inner.plan.replace(plan());
            inner.widget.take()
        };
        if let Some(old) = old {
            view.remake(&row, old);
        }
        view.cache_row(key, fingerprint, &row);
        return row;
    }
    let row = row_object(key.clone(), plan());
    view.cache_row(key, fingerprint, &row);
    row
}

/// The rows for the view's items, reusing those whose message did not change. No widget is built here: the list view
/// builds a row's as it comes into view.
pub fn layout(view: &Rc<ConversationView>) -> Vec<RowObject> {
    let items = view.items();
    let mut rows = Vec::new();
    let mut previous: Option<(String, i64, bool)> = None;
    let mut last_day = None;
    let unread_from = view.unread_from();
    let mut line_drawn = false;
    // A poll's card says whether it ended, so its row is made again when the notice of its end comes.
    let ended_polls = ended_polls(&items);
    let mut index = 0;
    while index < items.len() {
        let item = &items[index];
        index += 1;
        match item {
            Item::Message(message) => {
                // "New messages" before the first message someone else wrote since the conversation was last read.
                if !line_drawn && unread_from > 0 && message.id > unread_from && message.actor_id != view.own_user() {
                    line_drawn = true;
                    rows.push(kept(view, "new-messages".into(), 1, || Plan::NewMessages));
                    previous = None;
                }
                let day = util::day_key(message.timestamp);
                if last_day != Some(day) {
                    last_day = Some(day);
                    // Kept like a message's row, so the list keeps it while it says the same ("Today" changes).
                    let text = util::day(message.timestamp);
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    text.hash(&mut hasher);
                    rows.push(kept(view, format!("d{}-{}-{}", day.0, day.1, day.2), hasher.finish(), || Plan::Day(text)));
                    previous = None;
                }
                // A poll is shown as a card even where Talk sends it as a system message.
                let system = message.is_system() && message.poll_id().is_none();
                let grouped = previous.as_ref().is_some_and(|(author, time, was_system)| {
                    !system && !was_system && *author == message.actor_id && message.timestamp - time < GROUP_SECONDS
                });
                previous = Some((message.actor_id.clone(), message.timestamp, system));
                // System messages one after another (a call's joins and leaves, people added) fold into one line.
                if system {
                    let mut events = vec![message.as_ref()];
                    while let Some(Item::Message(next)) = items.get(index) {
                        if !(next.is_system() && next.poll_id().is_none()) || util::day_key(next.timestamp) != day {
                            break;
                        }
                        events.push(next.as_ref());
                        index += 1;
                    }
                    if events.len() >= SYSTEM_RUN {
                        let mut hasher = std::collections::hash_map::DefaultHasher::new();
                        for event in &events {
                            event.id.hash(&mut hasher);
                        }
                        let fingerprint = hasher.finish();
                        let row = kept(view, format!("s{}", message.id), fingerprint, || Plan::SystemRun(events.iter().map(|event| (*event).clone()).collect()));
                        // Each event's message finds the run, for a search hit.
                        for event in &events {
                            view.cache_row(format!("m{}", event.id), fingerprint, &row);
                        }
                        rows.push(row);
                        continue;
                    }
                    // Too few to fold: each on its line, as before.
                    index -= events.len() - 1;
                }
                let own = message.actor_id == view.own_user();
                // Pictures sent one after another, each alone, share one bubble.
                let mut run = vec![message.as_ref()];
                while is_lone_picture(run[0]) {
                    let Some(Item::Message(next)) = items.get(index) else { break };
                    let last = run[run.len() - 1];
                    if !is_lone_picture(next) || next.actor_id != message.actor_id || next.timestamp - last.timestamp >= PICTURE_RUN_SECONDS || util::day_key(next.timestamp) != day {
                        break;
                    }
                    run.push(next.as_ref());
                    index += 1;
                }
                if run.len() > 1 {
                    let last = run[run.len() - 1];
                    previous = Some((last.actor_id.clone(), last.timestamp, false));
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    for member in &run {
                        fingerprint_message(member, grouped).hash(&mut hasher);
                    }
                    let fingerprint = hasher.finish();
                    let row = kept(view, format!("g{}", message.id), fingerprint, || Plan::Pictures { run: run.iter().map(|member| (*member).clone()).collect(), grouped, own });
                    // Each picture's message finds the group, for a search hit or a reply's jump.
                    for member in &run {
                        view.cache_row(format!("m{}", member.id), fingerprint, &row);
                    }
                    rows.push(row);
                    continue;
                }
                let ended = message.poll_id().is_some_and(|poll| ended_polls.contains(&poll));
                let fingerprint = fingerprint_message(message, grouped).wrapping_add(u64::from(ended));
                rows.push(kept(view, format!("m{}", message.id), fingerprint, || {
                    if system {
                        Plan::System(message.clone())
                    } else {
                        Plan::Message { message: message.clone(), grouped, own }
                    }
                }));
            }
            Item::Thread(thread) => {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                (&thread.title, thread.replies, thread.open, thread.not_shown, thread.newest).hash(&mut hasher);
                rows.push(kept(view, format!("t{}", thread.root), hasher.finish(), || Plan::Thread(thread.clone())));
                previous = None;
            }
            Item::ThreadReply(message) => {
                let own = message.actor_id == view.own_user();
                // Its own fingerprint, as the same message is drawn otherwise where its thread is not held.
                let fingerprint = fingerprint_message(message, true).wrapping_add(1);
                rows.push(kept(view, format!("m{}", message.id), fingerprint, || Plan::ThreadReply { message: message.clone(), own }));
                previous = None;
            }
            Item::Gap(gap) => {
                rows.push(kept(view, format!("gap{}-{}", gap.after, gap.before), 0, || Plan::Gap(*gap)));
                previous = None;
                last_day = None;
            }
            Item::Pending(outgoing) | Item::ThreadPending(outgoing) => {
                let in_thread = matches!(item, Item::ThreadPending(_));
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                (format!("{:?}", outgoing.state), in_thread).hash(&mut hasher);
                rows.push(kept(view, format!("p{}", outgoing.reference_id), hasher.finish(), || Plan::Pending { outgoing: outgoing.clone(), in_thread }));
                previous = None;
            }
        }
    }
    // Who is typing has a line of its own at the foot, there while nobody is, so the timeline does not move when
    // someone starts or stops.
    rows.push(kept(view, "typing".into(), 0, || Plan::Typing));
    rows
}

/// The polls whose end the items hold notice of (`poll_closed`).
pub fn ended_polls(items: &[Item]) -> std::collections::HashSet<i64> {
    held_messages(items).filter(|message| message.system_message == "poll_closed").filter_map(Message::poll_id).collect()
}

/// Where a reply under an open thread starts, further in than the thread's first message.
const THREAD_INDENT: i32 = 28;

/// Messages not loaded between two runs: a spinner and a word. Coming into view, it is filled from the side the person
/// scrolls from (conversation.rs, `fill_gaps`).
fn gap_row(view: &Rc<ConversationView>, gap: Gap) -> gtk::Widget {
    let row = gtk::Box::builder().spacing(8).halign(gtk::Align::Center).margin_top(12).margin_bottom(12).css_classes(["timeline-gap"]).build();
    row.append(&adw::Spinner::builder().width_request(16).height_request(16).build());
    // Translators: in the timeline, where older messages are being fetched.
    row.append(&gtk::Label::builder().label(tr("Loading Messages")).css_classes(["dim-label", "caption"]).build());
    view.describe_row(&row, RowInfo { gap: Some(gap), ..RowInfo::text(tr("Messages not loaded yet")) });
    row.upcast()
}

/// A thread under its first message: how many replies and the newest's author and time, a click opening it in place
/// (its replies under it) or closing it, Reply in Thread, and the thread view for replies not shown in place.
fn thread_row(view: &Rc<ConversationView>, thread: &ThreadItem) -> gtk::Widget {
    // On the side of its first message: under the avatar's column for others', at the end for one's own.
    let own = thread.root_actor == view.own_user();
    let row = gtk::Box::builder().spacing(6).margin_top(2).css_classes(["thread-summary"]).build();
    if own {
        row.set_margin_start(INSET);
        row.set_margin_end(OWN_END);
        row.set_halign(gtk::Align::End);
    } else {
        row.set_margin_start(INSET + AVATAR + AVATAR_GAP);
        row.set_margin_end(INSET);
    }
    let count = match thread.replies {
        0 => tr("No replies yet").to_string(),
        count => fill(tr_n("{count} reply", "{count} replies", count as u64), &[("count", &count)]),
    };
    // Translators: under a thread in the timeline: {author} wrote the newest reply, {time} is when (a clock time or a
    // date).
    let last = thread.last.as_ref().map(|(author, time)| fill(tr("Last reply from {author}, {time}"), &[("author", author), ("time", &util::short_time(*time))]));
    let toggle_box = gtk::Box::builder().spacing(6).build();
    toggle_box.append(&gtk::Image::from_icon_name(if thread.open { "pan-down-symbolic" } else { "pan-end-symbolic" }));
    toggle_box.append(&gtk::Label::builder().label(&count).css_classes(["heading"]).build());
    if let Some(last) = &last {
        toggle_box.append(&gtk::Label::builder().label(last).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label", "caption"]).build());
    }
    let toggle = gtk::Button::builder().child(&toggle_box).css_classes(["flat", "thread-toggle"]).sensitive(thread.replies > 0).build();
    // Translators: what a screen reader says for a thread in the timeline; {title} is its title.
    let title = if thread.title.is_empty() { tr("Thread").to_string() } else { fill(tr("Thread “{title}”"), &[("title", &thread.title)]) };
    toggle.set_tooltip_text(Some(if thread.open { tr("Hide Replies") } else { tr("Show Replies") }));
    toggle.update_property(&[gtk::accessible::Property::Label(&format!("{title}, {count}. {}", if thread.open { tr("Hide Replies") } else { tr("Show Replies") }))]);
    let (root, open) = (thread.root, thread.open);
    toggle.connect_clicked(glib::clone!(
        #[weak]
        view,
        move |_| view.send(Command::OpenThread { id: root, open: !open })
    ));
    row.append(&toggle);
    let reply = gtk::Button::builder().label(tr("Reply")).tooltip_text(tr("Reply in Thread")).css_classes(["flat"]).build();
    let thread_title = thread.title.clone();
    reply.connect_clicked(glib::clone!(
        #[weak]
        view,
        move |_| view.start_thread_reply(root, &thread_title)
    ));
    row.append(&reply);
    if thread.not_shown > 0 {
        // Translators: a button under a thread with more replies than the timeline shows.
        let all = gtk::Button::builder().label(fill(tr_n("All {count} Replies", "All {count} Replies", thread.replies as u64), &[("count", &thread.replies)])).tooltip_text(tr("Open the Thread View")).css_classes(["flat"]).build();
        let thread_title = thread.title.clone();
        all.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.open_thread_view(root, &thread_title)
        ));
        row.append(&all);
    }
    let label = [Some(title), Some(count), last].into_iter().flatten().collect::<Vec<_>>().join(", ");
    view.describe_row(&row, RowInfo { newest: thread.newest, ..RowInfo::text(&label) });
    row.upcast()
}

/// The line before the first unread message: "New messages" between two rules, in the accent colour.
fn new_messages_line() -> gtk::Widget {
    let line = gtk::Box::builder().spacing(10).margin_start(INSET).margin_end(INSET).margin_top(10).margin_bottom(4).css_classes(["new-messages"]).build();
    line.append(&gtk::Separator::builder().hexpand(true).valign(gtk::Align::Center).build());
    // Translators: the line above the first unread message in the timeline.
    line.append(&gtk::Label::builder().label(tr("New Messages")).css_classes(["caption-heading"]).build());
    line.append(&gtk::Separator::builder().hexpand(true).valign(gtk::Align::Center).build());
    line.upcast()
}

/// Where the "New messages" line is among the rows, if it is drawn.
pub fn new_messages_position(view: &ConversationView, rows: &[RowObject]) -> Option<usize> {
    let line = view.cached_row("new-messages", 1)?;
    rows.iter().position(|row| *row == line)
}

/// What a row shows of its message: its state mark (sent, read) is not in it, as that changes in place.
fn fingerprint_message(message: &Message, grouped: bool) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    message.id.hash(&mut hasher);
    message.message.hash(&mut hasher);
    message.last_edit_timestamp.hash(&mut hasher);
    format!("{:?}{:?}", message.reactions, message.reactions_self).hash(&mut hasher);
    message.is_deleted().hash(&mut hasher);
    message.pin().map(|pin| (pin.pinned_at, pin.until)).hash(&mut hasher);
    grouped.hash(&mut hasher);
    hasher.finish()
}

/// The timeline's one inset, on both sides of its column: the lines between messages and the jump button keep to it,
/// others' bubbles start after the avatar's column, and one's own end as far from the other side, so the jump button
/// has a lane of its own there and never covers a bubble's time.
pub const INSET: i32 = 12;
/// Where one's own bubbles end, from the column's end: the inset and the avatar's column, as others' start.
const OWN_END: i32 = INSET + AVATAR + AVATAR_GAP;
/// The avatar beside others' messages, and the gap after it.
const AVATAR: i32 = 32;
const AVATAR_GAP: i32 = 8;

fn day_separator(text: &str) -> gtk::Widget {
    gtk::Label::builder().label(text).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label", "day-separator"]).margin_start(INSET).margin_end(INSET).margin_top(16).margin_bottom(8).build().upcast()
}

thread_local! {
    /// The folded runs the person opened, by their first message, so a redrawn timeline keeps them open.
    static OPEN_RUNS: RefCell<std::collections::HashSet<i64>> = RefCell::new(std::collections::HashSet::new());
}

/// System messages one after another as one quiet line: the most telling of them (how a call ended, else the
/// newest), and "N more", which shows the rest in place.
fn system_run_row(events: &[&Message]) -> gtk::Widget {
    let telling = events.iter().rev().find(|event| matches!(event.system_message.as_str(), "call_ended" | "call_ended_everyone" | "call_missed")).unwrap_or(&events[events.len() - 1]);
    let first = events[0].id;
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_start(INSET).margin_end(INSET).margin_top(4).margin_bottom(4).build();
    let line = gtk::Box::builder().spacing(6).build();
    line.append(&gtk::Label::builder().label(format!("{}  ·  {}", system_text(telling), util::clock(telling.timestamp))).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label", "system-message"]).build());
    // Translators: a button beside a folded run of events in the timeline (someone joined, left, the call ended) that
    // shows the others.
    let more = gtk::ToggleButton::builder().label(fill(tr_n("{count} more", "{count} more", (events.len() - 1) as u64), &[("count", &(events.len() - 1))])).css_classes(["flat", "system-more"]).valign(gtk::Align::Center).build();
    line.append(&more);
    column.append(&ShrinkBin::aligned(&line, gtk::Align::Center));
    let all = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    for event in events {
        let row = system_row(event);
        // In the column's inset already.
        row.set_margin_start(0);
        row.set_margin_end(0);
        all.append(&row);
    }
    let revealer = gtk::Revealer::builder().child(&all).transition_type(gtk::RevealerTransitionType::SlideDown).build();
    column.append(&revealer);
    let open = OPEN_RUNS.with(|runs| runs.borrow().contains(&first));
    more.set_active(open);
    revealer.set_reveal_child(open);
    let hidden = events.len() - 1;
    more.update_property(&[gtk::accessible::Property::Label(&fill(tr_n("Show {count} more event", "Show {count} more events", hidden as u64), &[("count", &hidden)]))]);
    more.connect_toggled(move |button| {
        let open = button.is_active();
        revealer.set_reveal_child(open);
        // Translators: the button beside an unfolded run of events, which folds it again.
        button.set_label(&if open { tr("Fewer").to_string() } else { fill(tr_n("{count} more", "{count} more", hidden as u64), &[("count", &hidden)]) });
        OPEN_RUNS.with(|runs| {
            let mut runs = runs.borrow_mut();
            if open {
                runs.insert(first);
            } else {
                runs.remove(&first);
            }
        });
    });
    if open {
        more.set_label(tr("Fewer"));
    }
    column.upcast()
}

/// What a screen reader says for a folded run: the line shown, and how many more there are.
fn system_run_label(events: &[&Message]) -> String {
    let telling = events.iter().rev().find(|event| matches!(event.system_message.as_str(), "call_ended" | "call_ended_everyone" | "call_missed")).unwrap_or(&events[events.len() - 1]);
    // Translators: what a screen reader says for a folded run of events: {text} is the event shown, {clock} its time.
    fill(tr_n("{text}, {clock}, and {count} more event", "{text}, {clock}, and {count} more events", (events.len() - 1) as u64), &[("text", &system_text(telling)), ("clock", &util::clock(telling.timestamp)), ("count", &(events.len() - 1))])
}

/// A system message's text, people by name (without the `@` of a mention).
fn system_text(message: &Message) -> String {
    message
        .segments()
        .into_iter()
        .map(|segment| match segment {
            Segment::Text(text) => text,
            Segment::Mention(mention) => mention.name,
            Segment::File(file) => file.name,
            Segment::Object(object) => object.name,
        })
        .collect()
}

fn system_row(message: &Message) -> gtk::Widget {
    let text = system_text(message);
    gtk::Label::builder()
        .label(format!("{text}  ·  {}", util::clock(message.timestamp)))
        .wrap(true)
        .justify(gtk::Justification::Center)
        .css_classes(["dim-label", "system-message"])
        .margin_start(INSET)
        .margin_end(INSET)
        .margin_top(4)
        .margin_bottom(4)
        .build()
        .upcast()
}

/// The accent colour for text in a bubble, as `#rrggbb` for Pango: the person's accent with its Oklab lightness at
/// most 0.42 in the light style and at least 0.85 in the dark one, so it reads at WCAG AA (4.5:1) on every bubble
/// and on a mention's tint, for each of GNOME's accent colours (libadwaita's own text accent stops at 0.5, which
/// falls just short on a tinted bubble). The CSS gives links the same (style.css). With it, the accent's background
/// colour, for the tint behind a mention of the person.
pub fn text_accent() -> (String, String) {
    let manager = adw::StyleManager::default();
    let accent = manager.accent_color_rgba();
    let hex = |(red, green, blue): (f32, f32, f32)| format!("#{:02x}{:02x}{:02x}", (red * 255.0).round() as u8, (green * 255.0).round() as u8, (blue * 255.0).round() as u8);
    let background = (accent.red(), accent.green(), accent.blue());
    (hex(text_accent_of(background, manager.is_dark())), hex(background))
}

/// [`text_accent`]'s colour from the accent's background colour, channels from 0 to 1.
fn text_accent_of((red, green, blue): (f32, f32, f32), dark: bool) -> (f32, f32, f32) {
    let linear = |channel: f32| if channel <= 0.04045 { channel / 12.92 } else { ((channel + 0.055) / 1.055).powf(2.4) };
    let encoded = |channel: f32| (if channel <= 0.003_130_8 { 12.92 * channel } else { 1.055 * channel.powf(1.0 / 2.4) - 0.055 }).clamp(0.0, 1.0);
    let (red, green, blue) = (linear(red), linear(green), linear(blue));
    let long = (0.412_221_47 * red + 0.536_332_55 * green + 0.051_445_99 * blue).cbrt();
    let medium = (0.211_903_5 * red + 0.680_699_5 * green + 0.107_396_96 * blue).cbrt();
    let short = (0.088_302_46 * red + 0.281_718_85 * green + 0.629_978_7 * blue).cbrt();
    let lightness = 0.210_454_26 * long + 0.793_617_8 * medium - 0.004_072_047 * short;
    let a = 1.977_998_5 * long - 2.428_592_2 * medium + 0.450_593_7 * short;
    let b = 0.025_904_037 * long + 0.782_771_77 * medium - 0.808_675_77 * short;
    let lightness = if dark { lightness.max(0.85) } else { lightness.min(0.42) };
    let long = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let medium = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let short = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    (
        encoded(4.076_741_7 * long - 3.307_711_6 * medium + 0.230_969_94 * short),
        encoded(-1.268_438 * long + 2.609_757_4 * medium - 0.341_319_38 * short),
        encoded(-0.004_196_086_3 * long - 0.703_418_6 * medium + 1.707_614_7 * short),
    )
}

/// Pango markup for a message's text: escaped, links made clickable, mentions as names in the accent colour, one's
/// own on a tint of it.
fn markup(message: &Message, own_user: &str, own_message: bool) -> String {
    let (accent, tint) = text_accent();
    let mut out = String::new();
    for segment in message.segments() {
        match segment {
            Segment::Text(text) => out.push_str(&linkify(&text, message.markdown)),
            Segment::Mention(mention) => {
                let name = glib::markup_escape_text(&mention.name);
                let me = mention.kind == MentionKind::Everyone || (mention.kind == MentionKind::User && mention.id == own_user);
                if me && !own_message {
                    out.push_str(&format!("<span weight=\"bold\" foreground=\"{accent}\" background=\"{tint}\" bgalpha=\"15%\">\u{2009}@{name}\u{2009}</span>"));
                } else {
                    out.push_str(&format!("<span weight=\"bold\" foreground=\"{accent}\">@{name}</span>"));
                }
            }
            // Files show as cards below the text.
            Segment::File(_) => {}
            // A poll shows as its card.
            Segment::Object(object) if object.kind == "talk-poll" => {}
            Segment::Object(object) => out.push_str(&format!("<b>{}</b>", glib::markup_escape_text(&object.name))),
        }
    }
    let out = out.trim().to_string();
    if message.markdown { block_markdown(&out) } else { out }
}

/// The block Markdown Talk's messages use, line by line on markup already made: quotes (`> `), lists (`- `, `* `,
/// `1. `, nested by indent), headings (`# `), fenced code (```) and tables (`| a | b |`, in columns), as text marks
/// rather than layout.
pub fn block_markdown(markup: &str) -> String {
    let mut lines = Vec::new();
    let mut in_code = false;
    let mut table: Vec<Vec<String>> = Vec::new();
    for line in markup.split('\n') {
        let trimmed = line.trim();
        if !in_code && trimmed.len() > 1 && trimmed.starts_with('|') && trimmed.ends_with('|') {
            // A table's divider (`|---|:--:|`) only says where the header ends.
            if !trimmed.chars().all(|character| matches!(character, '|' | '-' | ':' | ' ')) {
                table.push(trimmed.trim_matches('|').split('|').map(|cell| cell.trim().to_string()).collect());
            }
            continue;
        }
        if !table.is_empty() {
            lines.extend(table_lines(&std::mem::take(&mut table)));
        }
        if trimmed.starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            lines.push(format!("{CODE_OPEN}{line}{CODE_CLOSE}"));
            continue;
        }
        let trimmed = line.trim_start();
        let indent = "  ".repeat((line.len() - trimmed.len()) / 2);
        let converted = if let Some(rest) = trimmed.strip_prefix("&gt; ") {
            format!("<span alpha=\"70%\">▎ {rest}</span>")
        } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            format!("{indent}  • {rest}")
        } else if let Some(rest) = trimmed.strip_prefix("### ").or_else(|| trimmed.strip_prefix("## ")).or_else(|| trimmed.strip_prefix("# ")) {
            format!("<span size=\"larger\" weight=\"bold\">{rest}</span>")
        } else if !indent.is_empty() && trimmed.chars().next().is_some_and(|character| character.is_ascii_digit()) {
            format!("{indent}{trimmed}")
        } else {
            line.to_string()
        };
        lines.push(converted);
    }
    if !table.is_empty() {
        lines.extend(table_lines(&table));
    }
    lines.join("\n")
}

/// A Markdown table's rows in monospace columns, the header in bold.
fn table_lines(rows: &[Vec<String>]) -> Vec<String> {
    // How wide a cell shows: its markup's tags take no room, and an entity is one character.
    let shown = |cell: &str| {
        let (mut width, mut in_tag, mut in_entity) = (0, false, false);
        for character in cell.chars() {
            match character {
                '<' => in_tag = true,
                '>' if in_tag => in_tag = false,
                '&' if !in_tag => {
                    in_entity = true;
                    width += 1;
                }
                ';' if in_entity => in_entity = false,
                _ if in_tag || in_entity => {}
                _ => width += 1,
            }
        }
        width
    };
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..columns).map(|column| rows.iter().filter_map(|row| row.get(column)).map(|cell| shown(cell)).max().unwrap_or(0)).collect();
    rows.iter()
        .enumerate()
        .map(|(index, row)| {
            let cells: Vec<String> = (0..columns)
                .map(|column| {
                    let cell = row.get(column).map(String::as_str).unwrap_or("");
                    format!("{cell}{}", " ".repeat(widths[column] - shown(cell)))
                })
                .collect();
            let line = format!("<tt>{}</tt>", cells.join("  ").trim_end());
            if index == 0 && rows.len() > 1 { format!("<b>{line}</b>") } else { line }
        })
        .collect()
}

fn linkify(text: &str, markdown: bool) -> String {
    let plain = |part: &str| {
        let escaped = glib::markup_escape_text(part).to_string();
        if markdown { inline_markdown(&escaped) } else { escaped }
    };
    let links = vox_core::links::links_in(text);
    let mut out = String::new();
    let mut rest = text;
    for link in links {
        if let Some(position) = rest.find(&link) {
            out.push_str(&plain(&rest[..position]));
            let escaped = glib::markup_escape_text(&link);
            out.push_str(&format!("<a href=\"{escaped}\">{escaped}</a>"));
            rest = &rest[position + link.len()..];
        }
    }
    out.push_str(&plain(rest));
    out
}

/// Code, inline or a block: monospace on a faint panel, in either bubble.
const CODE_OPEN: &str = "<span font_family=\"monospace\" bgcolor=\"#808080\" bgalpha=\"20%\">";
const CODE_CLOSE: &str = "</span>";

/// The inline Markdown Talk's messages use, on already escaped text, line by line: `**bold**`, `__bold__`, `*italic*`,
/// `_italic_`, `~~struck~~` and `` `code` ``. A mark never spans lines, a delimiter without its closing partner stays
/// as written, an underscore inside a word (`snake_case`) is no mark, as in Talk's web client, and fenced code (its
/// fences and the lines between them) is left for [`block_markdown`].
pub fn inline_markdown(escaped: &str) -> String {
    let mut in_code = false;
    escaped
        .split('\n')
        .map(|line| {
            if line.trim_start().starts_with("```") {
                in_code = !in_code;
                return line.to_string();
            }
            if in_code { line.to_string() } else { inline_line(line) }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn inline_line(line: &str) -> String {
    // The underscores mark only at a word's edge: the opening one not after a letter or digit, the closing one not
    // before one. That also keeps them off the tags made before them (`font_family`).
    let rules: [(&str, &str, &str, bool); 6] = [
        ("`", CODE_OPEN, CODE_CLOSE, false),
        ("**", "<b>", "</b>", false),
        ("__", "<b>", "</b>", true),
        ("~~", "<s>", "</s>", false),
        ("*", "<i>", "</i>", false),
        ("_", "<i>", "</i>", true),
    ];
    let word = |character: Option<char>| character.is_some_and(char::is_alphanumeric);
    let mut text = line.to_string();
    for (delimiter, open, close, at_word_edge) in rules {
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(start) = rest.find(delimiter) {
            let after = &rest[start + delimiter.len()..];
            let before = out.chars().last().filter(|_| start == 0).or_else(|| rest[..start].chars().last());
            let end = if at_word_edge && word(before) {
                None
            } else {
                after.match_indices(delimiter).map(|(end, _)| end).find(|&end| {
                    end > 0
                        && !after[..end].starts_with(' ')
                        && !after[..end].ends_with(' ')
                        && !(at_word_edge && word(after[end + delimiter.len()..].chars().next()))
                })
            };
            match end {
                Some(end) => {
                    out.push_str(&rest[..start]);
                    out.push_str(open);
                    out.push_str(&after[..end]);
                    out.push_str(close);
                    rest = &after[end + delimiter.len()..];
                }
                None => {
                    out.push_str(&rest[..start + delimiter.len()]);
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        text = out;
    }
    text
}



/// The start of a message's row: the author's avatar (a gap of its width when grouped), then the column the bubble
/// and its reactions sit in, on the author's side.
fn row_start(view: &Rc<ConversationView>, message: &Message, grouped: bool, own: bool) -> (gtk::Box, gtk::Box) {
    let row = gtk::Box::builder().spacing(AVATAR_GAP).margin_start(INSET).margin_end(if own { OWN_END } else { INSET }).margin_top(if grouped { 2 } else { 10 }).css_classes(["message-row"]).build();
    if !own {
        if grouped {
            row.append(&gtk::Box::builder().width_request(AVATAR).build());
        } else {
            let avatar = adw::Avatar::new(AVATAR, Some(&message.actor_display_name), true);
            avatar.set_valign(gtk::Align::Start);
            load_user_avatar(view, &message.actor_type, &message.actor_id, &avatar);
            row.append(&avatar);
        }
    }
    // The column fills the row, and its lines keep to the author's side themselves (`bubble_line`): a box aligned
    // to a side would be laid out at another width than it was measured at (`ShrinkBin::aligned`).
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(3).hexpand(true).build();
    if !own && !grouped && !view.is_one_to_one() {
        column.append(&gtk::Label::builder().label(author_name(message)).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["message-author", "caption-heading"]).margin_start(12).build());
    }
    row.append(&column);
    (row, column)
}

fn author_name(message: &Message) -> String {
    // Translators: the name of a guest who gave none.
    if message.actor_display_name.is_empty() { tr("Guest").to_string() } else { message.actor_display_name.clone() }
}

/// The state mark at a bubble's foot for one's own message, which the server has: sent, or read by everyone. It
/// changes in place ([`set_status`]), so the row is kept.
fn status_mark(view: &ConversationView, foot: &gtk::Box, id: i64) -> glib::WeakRef<gtk::Image> {
    let image = gtk::Image::builder().pixel_size(12).css_classes(["message-time", "message-status"]).build();
    set_status(&image, view.last_common_read().is_some_and(|read| id <= read));
    foot.append(&image);
    image.downgrade()
}

/// The state mark's icon, tooltip and name: one tick once the server has the message, two once everyone read it.
pub fn set_status(image: &gtk::Image, read: bool) {
    // Translators: the mark at the foot of one's own message: the server has it (Sent), or everyone in the
    // conversation read it.
    let (icon, name) = if read { ("vox-read-symbolic", tr("Read by everyone")) } else { ("object-select-symbolic", tr("Sent")) };
    if image.icon_name().as_deref() != Some(icon) {
        image.set_icon_name(Some(icon));
        image.set_tooltip_text(Some(name));
        image.update_property(&[gtk::accessible::Property::Label(name)]);
    }
}

/// What a screen reader says for a message: who and when, the text, what it carries, and its reactions. Its state
/// (sent, read) is added where it is shown (`conversation.rs`).
/// Whether a message's pin holds now.
fn is_pinned(message: &Message) -> bool {
    message.pin().is_some_and(|pin| pin.holds_at(vox_core::now_seconds()))
}

fn message_label(message: &Message, own: bool) -> String {
    // Translators: what a screen reader says first for a message: who wrote it (You for one's own) and when.
    let author = if own { tr("You").to_string() } else { author_name(message) };
    let mut parts = vec![fill(tr("{author}, {clock}"), &[("author", &author), ("clock", &util::clock(message.timestamp))])];
    if message.is_deleted() {
        parts.push(tr("Message deleted").into());
        return parts.join(". ");
    }
    if is_pinned(message) {
        // Translators: a message pinned to the top of its conversation.
        parts.push(tr("Pinned").into());
    }
    if let Some(Parent::Message(parent)) = &message.parent {
        // Translators: what a screen reader says for a reply: {name} wrote the message it answers.
        parts.push(fill(tr("Replying to {name}"), &[("name", &if parent.actor_display_name.is_empty() { tr("Guest") } else { parent.actor_display_name.as_str() })]));
    }
    let text = vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters);
    let text = if message.markdown { vox_core::text::markdown_plain(&text) } else { text };
    let files = message.files();
    let text = text.trim();
    // A file's name is its message's whole text: said once, as the file.
    if !text.is_empty() && !(files.len() == 1 && text == files[0].name) {
        parts.push(text.to_string());
    }
    for file in &files {
        // Translators: what a screen reader says for a file in a message; {name} is the file's name.
        let kind = if file.is_image() { tr("Picture {name}") } else if crate::heif::shows_as_picture(file) { tr("Video {name}") } else { tr("File {name}") };
        parts.push(fill(kind, &[("name", &file.name)]));
    }
    if message.last_edit_timestamp.is_some() {
        // Translators: a message changed after it was sent.
        parts.push(tr("Edited").into());
    }
    if !message.reactions.is_empty() {
        let reactions: Vec<String> = message.reactions.iter().map(|(emoji, count)| reaction_label(emoji, *count, message.reactions_self.contains(emoji))).collect();
        parts.push(fill(tr("Reactions: {reactions}"), &[("reactions", &reactions.join("; "))]));
    }
    parts.join(". ")
}

/// A reaction as words, for a screen reader: "Thumbs up, 2, including you".
fn reaction_label(emoji: &str, count: u32, mine: bool) -> String {
    let name = emoji_name(emoji).map(|name| tr(name).to_string()).unwrap_or_else(|| emoji.to_string());
    // Translators: what a screen reader says for a reaction one gave too: {name} is the emoji's name (Thumbs up),
    // {count} how many gave it.
    if mine { fill(tr("{name}, {count}, including you"), &[("name", &name), ("count", &count)]) } else { format!("{name}, {count}") }
}

/// Names for the usual reactions; others are left to the screen reader's own emoji names.
fn emoji_name(emoji: &str) -> Option<&'static str> {
    Some(match emoji.trim_end_matches('\u{FE0F}') {
        // Translators: names of emoji, which a screen reader says for a reaction. Use the names the language's emoji
        // keyboard has.
        "👍" => to_translate("Thumbs up"),
        "👎" => to_translate("Thumbs down"),
        "❤" => to_translate("Red heart"),
        "😂" => to_translate("Face with tears of joy"),
        "😮" => to_translate("Face with open mouth"),
        "😢" => to_translate("Crying face"),
        "🎉" => to_translate("Party popper"),
        "🙏" => to_translate("Folded hands"),
        "👀" => to_translate("Eyes"),
        "🔥" => to_translate("Fire"),
        "🚀" => to_translate("Rocket"),
        "✅" => to_translate("Check mark"),
        "😊" => to_translate("Smiling face"),
        "😅" => to_translate("Grinning face with sweat"),
        _ => return None,
    })
}

/// A message's row. `in_thread`: shown under its thread's summary, so it needs no word of its thread.
fn message_row(view: &Rc<ConversationView>, message: &Message, grouped: bool, own: bool, in_thread: bool) -> gtk::Widget {
    // Bubbles: one's own on the right in a tint of the accent colour, everyone else's on the left under their avatar.
    let (row, column) = row_start(view, message, grouped, own);
    let bubble = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).css_classes(["bubble", if own { "own" } else { "other" }]).build();
    bubble.set_overflow(gtk::Overflow::Hidden);
    // A reply in a thread whose first message is not loaded says which thread, and goes to it.
    if let (Some(thread), false) = (message.thread().filter(|thread| *thread != message.id), in_thread) {
        bubble.append(&thread_link(view, thread, message.thread_title.as_deref().unwrap_or_default()));
    }
    // In a thread, every message has the thread's first as its parent: no quote of it.
    if let Some(parent) = message.parent.as_ref().filter(|parent| message.thread() != Some(parent.id())) {
        bubble.append(&quote(view, parent));
    }
    let mut text_label = None;
    if message.is_deleted() {
        // Translators: in place of a deleted message's text.
        bubble.append(&gtk::Label::builder().label(tr("Message deleted")).xalign(0.0).css_classes(["dim-label"]).build());
    } else if let Some(emoji) = large_emoji(message) {
        // One to three emoji alone: large, without a bubble, the time and state still under them.
        bubble.set_css_classes(&["bubble", "emoji-only"]);
        let label = gtk::Label::builder().label(&emoji).xalign(if own { 1.0 } else { 0.0 }).selectable(true).css_classes(["emoji-large"]).build();
        bubble.append(&label);
        text_label = Some(label);
    } else {
        let text = markup(message, view.own_user(), own);
        let links = preview_links(&message.message);
        // A message that is only a link becomes its preview card, as other messengers show it; the link stays as
        // text until the preview is ready, and for good when the server has none.
        let link_only = links.len() == 1 && message.parent.is_none() && message.message.trim() == links[0];
        let label = (!text.is_empty()).then(|| {
            gtk::Label::builder().label(&text).use_markup(true).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(60).xalign(0.0).selectable(true).build()
        });
        if let (Some(label), false) = (&label, link_only) {
            bubble.append(label);
        }
        text_label = label.clone();
        let files = message.files();
        let media_only = label.is_none() && files.len() == 1 && crate::heif::shows_as_picture(&files[0]);
        let voice = message.message_type == vox_core::talk_api::chat::MessageType::VoiceMessage;
        for file in files {
            if voice && file.mimetype.starts_with("audio/") {
                bubble.append(&voice_player(view, &file));
            } else {
                bubble.append(&file_card(view, message.id, &file));
            }
        }
        if let Some(poll_id) = message.poll_id() {
            bubble.append(&poll_card(view, message, poll_id));
        }
        if !links.is_empty() {
            let slot = gtk::Box::new(gtk::Orientation::Vertical, 0);
            if link_only {
                slot.add_css_class("link-only");
                if let Some(label) = &label {
                    slot.append(label);
                }
            }
            bubble.append(&slot);
            if let Some(Some(PreviewState::Ready(preview))) = view.preview(message.id) {
                fill_preview(view, &slot, &preview);
            }
            view.want_preview(message.id, &slot);
        }
        if media_only {
            bubble.add_css_class("media");
        }
    }
    // The bubble's foot: edited, a pin while it is pinned, the time, and for one's own the state mark.
    let foot = gtk::Box::builder().spacing(4).halign(gtk::Align::End).css_classes(["bubble-foot"]).build();
    if message.last_edit_timestamp.is_some() && !message.is_deleted() {
        foot.append(&gtk::Label::builder().label("edited").css_classes(["message-time"]).build());
    }
    if is_pinned(message) {
        foot.append(&gtk::Image::builder().icon_name("view-pin-symbolic").pixel_size(12).tooltip_text(tr("Pinned")).css_classes(["message-time"]).build());
    }
    foot.append(&gtk::Label::builder().label(util::clock(message.timestamp)).css_classes(["message-time"]).build());
    let status = own.then(|| (message.id, status_mark(view, &foot, message.id)));
    bubble.append(&foot);
    if !message.is_deleted() {
        drag_message(view, &bubble, message);
    }
    let actions = hover_actions(view, message, own, text_label.as_ref());
    column.append(&bubble_line(&bubble, &actions, own));
    if !message.reactions.is_empty() {
        column.append(&reaction_chips(view, message, own));
    }
    attach_menu(view, &row, &bubble, message, own, text_label.as_ref());
    view.describe_row(&row, RowInfo { label: message_label(message, own), newest: message.id, status, actions: Some(actions.downgrade()), gap: None });
    row.upcast()
}

/// A message's reactions as chips under its bubble, on its side, wrapping onto more lines where they do not fit;
/// one's own highlighted, a click toggling it.
fn reaction_chips(view: &Rc<ConversationView>, message: &Message, own: bool) -> gtk::Widget {
    let reactions = adw::WrapBox::builder().child_spacing(4).line_spacing(4).build();
    if own {
        reactions.set_align(1.0);
    }
    let shared = Rc::new(message.clone());
    for emoji in view.chip_order(message.id, message.reactions.keys()) {
        let count = message.reactions[&emoji];
        let mine = message.reactions_self.contains(&emoji);
        let chip = gtk::ToggleButton::builder().label(format!("{emoji} {count}")).active(mine).css_classes(["reaction-chip"]).build();
        let name = reaction_label(&emoji, count, mine);
        chip.update_property(&[gtk::accessible::Property::Label(&name)]);
        who_reacted_on(view, &chip, &shared, &emoji, name);
        let id = message.id;
        chip.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |_| view.send(Command::React { id, emoji: emoji.clone() })
        ));
        reactions.append(&chip);
    }
    ShrinkBin::aligned(&reactions, if own { gtk::Align::End } else { gtk::Align::Start }).upcast()
}

/// Who reacted with `emoji`, on a reaction chip: its tooltip names them ("Bob and Carol reacted with 👍"), and a long
/// press (on a touch screen, where there are no tooltips; a click takes the reaction or gives it) shows the same in
/// a popover. The names are asked of the server the first time and kept until the message's reactions change
/// (`vox_core::reactions`); until they come the tooltip says the count.
fn who_reacted_on(view: &Rc<ConversationView>, chip: &gtk::ToggleButton, message: &Rc<Message>, emoji: &str, count_line: String) {
    chip.set_has_tooltip(true);
    chip.connect_query_tooltip(glib::clone!(
        #[weak]
        view,
        #[strong]
        message,
        #[to_owned]
        emoji,
        #[upgrade_or]
        false,
        move |chip, _, _, _, tooltip| {
            let line = who_reacted_line(&view, &message, &emoji, chip.upcast_ref());
            tooltip.set_text(Some(line.as_deref().unwrap_or(&count_line)));
            true
        }
    ));
    let press = gtk::GestureLongPress::new();
    press.connect_pressed(glib::clone!(
        #[weak]
        view,
        #[weak]
        chip,
        #[strong]
        message,
        #[to_owned]
        emoji,
        move |gesture, _, _| {
            // Claimed, so the press does not also take the reaction or give it.
            gesture.set_state(gtk::EventSequenceState::Claimed);
            let label = gtk::Label::builder().wrap(true).max_width_chars(40).xalign(0.0).margin_start(6).margin_end(6).margin_top(6).margin_bottom(6).build();
            let popover = gtk::Popover::builder().child(&label).build();
            popover.set_parent(&chip);
            popover.connect_closed(|popover| {
                let popover = popover.clone();
                glib::idle_add_local_once(move || popover.unparent());
            });
            let line = who_reacted_line(&view, &message, &emoji, label.upcast_ref());
            // Translators: while the names of those who gave a reaction are fetched.
            label.set_label(line.as_deref().unwrap_or(tr("Loading…")));
            popover.popup();
        }
    ));
    chip.add_controller(press);
}

/// "Bob and Carol reacted with 👍", or `None` while the names are asked for: then `waiting` (a chip showing its
/// tooltip, or a popover's label) is updated once they come.
fn who_reacted_line(view: &Rc<ConversationView>, message: &Rc<Message>, emoji: &str, waiting: &gtk::Widget) -> Option<String> {
    let own_user = view.session.account.user_id.clone();
    if let Some(reactions) = view.who_reacted.borrow().get(message) {
        let reactors = reactions.0.get(emoji).map(Vec::as_slice).unwrap_or_default();
        if reactors.is_empty() {
            return None;
        }
        let names = vox_core::reactions::names(reactors, &own_user);
        // Translators: {names} is a list (Bob, Carol and you), {emoji} the reaction.
        return Some(fill(tr("{names} reacted with {emoji}"), &[("names", &names), ("emoji", &emoji)]));
    }
    if view.who_reacted_asking.borrow_mut().insert(message.id) {
        let (client, token, id) = (view.session.client.clone(), view.token.clone(), message.id);
        let waiting = waiting.downgrade();
        tasks::run(async move { client.reactions(&token, id, None).await }, glib::clone!(
            #[weak]
            view,
            #[strong]
            message,
            #[to_owned]
            emoji,
            move |answer| {
                view.who_reacted_asking.borrow_mut().remove(&message.id);
                let Ok(reactions) = answer else { return };
                view.who_reacted.borrow_mut().insert(&message, reactions);
                match waiting.upgrade() {
                    Some(label) if label.is::<gtk::Label>() => {
                        if let Some(line) = who_reacted_line(&view, &message, &emoji, &label) {
                            label.downcast_ref::<gtk::Label>().expect("a label").set_label(&line);
                        }
                    }
                    Some(chip) => chip.trigger_tooltip_query(),
                    None => {}
                }
            }
        ));
    }
    None
}

/// A message of one to three emoji and nothing else (no reply, file or poll): its text, to show large.
fn large_emoji(message: &Message) -> Option<String> {
    if message.parent.is_some() || !message.files().is_empty() || message.poll_id().is_some() || !message.message_parameters.is_empty() {
        return None;
    }
    let text = message.message.trim();
    matches!(vox_core::text::emoji_count(text), Some(1..=3)).then(|| text.to_string())
}

/// A message that is one picture or video and nothing else: no text, no reply, no reactions.
fn is_lone_picture(message: &Message) -> bool {
    if message.is_system() || message.is_deleted() || message.parent.is_some() || !message.reactions.is_empty() {
        return false;
    }
    let files = message.files();
    files.len() == 1 && crate::heif::shows_as_picture(&files[0]) && markup(message, "", false).is_empty()
}

/// Pictures sent one after another, as tiles in one bubble; its menu is the last one's.
fn picture_group_row(view: &Rc<ConversationView>, run: &[&Message], grouped: bool, own: bool) -> gtk::Widget {
    let first = run[0];
    let last = run[run.len() - 1];
    let (row, column) = row_start(view, first, grouped, own);
    let bubble = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).css_classes(["bubble", if own { "own" } else { "other" }, "media"]).build();
    bubble.set_overflow(gtk::Overflow::Hidden);
    // Tiles share the bubble's width, so a narrow window makes them smaller rather than cut them off.
    let grid = gtk::Grid::builder().row_spacing(2).column_spacing(2).column_homogeneous(true).build();
    // Two to a row; three for three, and when there are many.
    let across = if run.len() == 3 || run.len() > 4 { 3 } else { 2 };
    let size = if across == 3 { 118 } else { 178 };
    for (position, message) in run.iter().enumerate() {
        if let Some(file) = message.files().into_iter().next() {
            grid.attach(&picture_tile(view, message.id, &file, size), (position % across) as i32, (position / across) as i32, 1, 1);
        }
    }
    bubble.append(&grid);
    let foot = gtk::Box::builder().spacing(4).halign(gtk::Align::End).css_classes(["bubble-foot"]).build();
    // Translators: at the foot of pictures sent together, shown as one grid; {clock} is when.
    foot.append(&gtk::Label::builder().label(fill(tr_n("{count} picture · {clock}", "{count} pictures · {clock}", run.len() as u64), &[("count", &run.len()), ("clock", &util::clock(last.timestamp))])).css_classes(["message-time"]).build());
    let status = own.then(|| (last.id, status_mark(view, &foot, last.id)));
    bubble.append(&foot);
    let actions = hover_actions(view, last, own, None);
    column.append(&bubble_line(&bubble, &actions, own));
    attach_menu(view, &row, &bubble, last, own, None);
    let author = if own { tr("You").to_string() } else { author_name(first) };
    let names: Vec<String> = run.iter().filter_map(|message| message.files().into_iter().next().map(|file| file.name)).collect();
    // Translators: what a screen reader says for pictures sent together: {names} are the files' names.
    let label = fill(tr_n("{author}, {clock}. {count} picture: {names}", "{author}, {clock}. {count} pictures: {names}", run.len() as u64), &[("author", &author), ("clock", &util::clock(last.timestamp)), ("count", &run.len()), ("names", &names.join(", "))]);
    view.describe_row(&row, RowInfo { label, newest: last.id, status, actions: Some(actions.downgrade()), gap: None });
    row.upcast()
}

/// A picture shown at `width` by `height` where there is room, smaller (in the same shape) where there is not: a
/// picture asks for its image's whole size, which would stretch the bubble.
fn sized(picture: &gtk::Picture, width: i32, height: i32) -> ShrinkBin {
    picture.set_can_shrink(true);
    ShrinkBin::new(picture, width, height as f64 / width.max(1) as f64)
}

/// A square tile of a picture or video, opening it on a click.
fn picture_tile(view: &Rc<ConversationView>, message_id: i64, file: &FileRef, size: i32) -> gtk::Widget {
    let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).tooltip_text(&file.name).build();
    crate::heif::load(view, file, (size * 2) as u32, (size * 2) as u32, glib::clone!(
        #[weak]
        picture,
        move |texture: Option<gdk::Texture>| {
            if let Some(texture) = texture {
                picture.set_paintable(Some(&texture));
            }
        }
    ));
    let (link, shown, image) = (file.link.clone(), file.clone(), file.is_image());
    let click = gtk::GestureClick::new();
    click.connect_released(glib::clone!(
        #[weak]
        view,
        move |_, _, _, _| {
            if image {
                crate::viewer::show(&view, message_id, &shown);
            } else if let Some(link) = &link {
                util::open_uri(link);
            }
        }
    ));
    picture.add_controller(click);
    drag_file(view, &picture, file);
    picture.set_cursor_from_name(Some("pointer"));
    sized(&picture, size, size).upcast()
}

fn poll_card(view: &Rc<ConversationView>, message: &Message, poll_id: i64) -> gtk::Widget {
    let name = message.message_parameters.values().find(|parameter| parameter.kind == "talk-poll").map(|parameter| parameter.name.clone()).unwrap_or_default();
    let card = gtk::Box::builder().spacing(10).css_classes(["file-card"]).build();
    card.append(&gtk::Label::new(Some("📊")));
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.append(&gtk::Label::builder().label(&name).xalign(0.0).wrap(true).css_classes(["heading"]).build());
    // Ended once the timeline holds its `poll_closed` notice (which shows as a card of its own).
    let ended = view.poll_ended(poll_id);
    // Translators: under a poll's question in the timeline; a click opens the poll.
    let state = if ended { tr("Poll · ended, see the results") } else { tr("Poll · open to vote or see the results") };
    text.append(&gtk::Label::builder().label(state).xalign(0.0).wrap(true).css_classes(["dim-label", "caption"]).build());
    card.append(&text);
    let click = gtk::GestureClick::new();
    click.connect_released(glib::clone!(
        #[weak]
        view,
        move |_, _, _, _| view.open_poll(poll_id)
    ));
    card.add_controller(click);
    card.set_cursor_from_name(Some("pointer"));
    ShrinkBin::aligned(&card, gtk::Align::Start).upcast()
}

/// A message's text to edit: mentions as `@id` (quoted when they hold a space or slash), files and objects by name,
/// as the person would type them; never the raw `{placeholders}`.
pub fn editable_text(message: &Message) -> String {
    message
        .segments()
        .into_iter()
        .map(|segment| match segment {
            Segment::Text(text) => text,
            Segment::Mention(mention) => {
                let id = if mention.kind == MentionKind::Everyone { "all".to_string() } else { mention.id };
                if id.contains(' ') || id.contains('/') { format!("@\"{id}\"") } else { format!("@{id}") }
            }
            Segment::File(file) => file.name,
            Segment::Object(object) => object.name,
        })
        .collect()
}

/// The message a reply quotes: its author on a line of their own, then its text as plain text (no Markdown marks)
/// in at most two lines, an accent bar along both; a click goes to the message where it is loaded.
fn quote(view: &Rc<ConversationView>, parent: &Parent) -> gtk::Widget {
    let quote = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(1).css_classes(["quote"]).build();
    match parent {
        Parent::Message(parent) => {
            let author = if parent.actor_display_name.is_empty() { tr("Guest") } else { parent.actor_display_name.as_str() };
            quote.append(&gtk::Label::builder().label(author).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(1).css_classes(["caption-heading"]).build());
            let text = vox_core::talk_api::rich::plain_text(&parent.message, &parent.message_parameters);
            let text = if parent.markdown { vox_core::text::markdown_plain(&text) } else { text };
            let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
            quote.append(
                &gtk::Label::builder()
                    .label(text)
                    .xalign(0.0)
                    .wrap(true)
                    .wrap_mode(gtk::pango::WrapMode::WordChar)
                    .lines(2)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .max_width_chars(60)
                    .css_classes(["quote-text"])
                    .build(),
            );
        }
        Parent::Deleted { .. } => quote.append(&gtk::Label::builder().label(tr("Message deleted")).xalign(0.0).css_classes(["quote-text"]).build()),
    }
    let id = parent.id();
    let click = gtk::GestureClick::new();
    click.connect_released(glib::clone!(
        #[weak]
        view,
        move |_, _, _, _| {
            if !view.reveal_message(id, None) {
                view.toast(tr("The quoted message is older than those loaded"));
            }
        }
    ));
    quote.add_controller(click);
    quote.set_cursor_from_name(Some("pointer"));
    quote.set_tooltip_text(Some(tr("Go to the Quoted Message")));
    quote.upcast()
}

/// "In thread “Title”" over a reply whose thread's first message is not loaded: a click loads around that message and
/// opens the thread under it.
fn thread_link(view: &Rc<ConversationView>, thread: i64, title: &str) -> gtk::Widget {
    // Translators: above a message that is a reply in a thread; {title} is the thread's title.
    let text = if title.is_empty() { tr("In a thread").to_string() } else { fill(tr("In thread “{title}”"), &[("title", &title)]) };
    let link = gtk::Box::builder().spacing(4).css_classes(["thread-link"]).build();
    link.append(&gtk::Image::from_icon_name("mail-reply-all-symbolic"));
    link.append(&gtk::Label::builder().label(&text).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["caption-heading"]).build());
    let click = gtk::GestureClick::new();
    click.connect_released(glib::clone!(
        #[weak]
        view,
        move |_, _, _, _| view.open_thread_at(thread)
    ));
    link.add_controller(click);
    link.set_cursor_from_name(Some("pointer"));
    link.set_tooltip_text(Some(tr("Go to the Thread")));
    link.upcast()
}

fn file_card(view: &Rc<ConversationView>, message_id: i64, file: &FileRef) -> gtk::Widget {
    let link = file.link.clone();
    if crate::heif::shows_as_picture(file) {
        let (width, height) = match (file.width, file.height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => {
                let scale = (360.0 / width as f32).min(270.0 / height as f32).min(1.0);
                ((width as f32 * scale) as i32, (height as f32 * scale) as i32)
            }
            _ => (320, 240),
        };
        // A tiny picture still makes a bubble wide enough for its time.
        let (width, height) = (width.max(120), height.max(80));
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).css_classes(["card"]).tooltip_text(&file.name).build();
        picture.set_overflow(gtk::Overflow::Hidden);
        crate::heif::load(view, file, (width * 2) as u32, (height * 2) as u32, glib::clone!(
            #[weak]
            picture,
            move |texture: Option<gdk::Texture>| {
                if let Some(texture) = texture {
                    picture.set_paintable(Some(&texture));
                }
            }
        ));
        // Opened large, among the conversation's other pictures; a video opens in the browser.
        let click = gtk::GestureClick::new();
        let (shown, image) = (file.clone(), file.is_image());
        click.connect_released(glib::clone!(
            #[weak]
            view,
            move |_, _, _, _| {
                if image {
                    crate::viewer::show(&view, message_id, &shown);
                } else if let Some(link) = &link {
                    util::open_uri(link);
                }
            }
        ));
        picture.add_controller(click);
        drag_file(view, &picture, file);
        picture.set_cursor_from_name(Some("pointer"));
        let held = sized(&picture, width, height);
        held.set_halign(gtk::Align::Start);
        return held.upcast();
    }
    let card = gtk::Box::builder().spacing(10).css_classes(["file-card"]).halign(gtk::Align::Start).build();
    let icon = gtk::Image::from_gicon(&gtk::gio::content_type_get_icon(&gtk::gio::content_type_from_mime_type(&file.mimetype).unwrap_or_default()));
    icon.set_pixel_size(32);
    card.append(&icon);
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.append(&gtk::Label::builder().label(&file.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::Middle).css_classes(["heading"]).build());
    if let Some(size) = file.size {
        text.append(&gtk::Label::builder().label(util::file_size(size)).xalign(0.0).css_classes(["dim-label", "caption"]).build());
    }
    card.append(&text);
    let click = gtk::GestureClick::new();
    click.connect_released(move |_, _, _, _| {
        if let Some(link) = &link {
            util::open_uri(link);
        }
    });
    card.add_controller(click);
    drag_file(view, &card, file);
    card.set_cursor_from_name(Some("pointer"));
    card.upcast()
}

/// The voice message playing or paused in a conversation (one at a time), with the row's controls it moves.
pub struct VoicePlaying {
    file_id: String,
    playback: vox_linux::playback::Playback,
    button: glib::WeakRef<gtk::Button>,
    bar: glib::WeakRef<gtk::ProgressBar>,
    time: glib::WeakRef<gtk::Label>,
    ticking: Option<glib::SourceId>,
}

impl Drop for VoicePlaying {
    fn drop(&mut self) {
        if let Some(ticking) = self.ticking.take() {
            ticking.remove();
        }
        // Its row shows it stopped, where the row is still there.
        if let (Some(button), Some(bar)) = (self.button.upgrade(), self.bar.upgrade()) {
            show_voice_paused(&button, false);
            bar.set_fraction(0.0);
        }
    }
}

/// "0:07", "1:02:03".
fn clock(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds >= 3600 { format!("{}:{:02}:{:02}", seconds / 3600, seconds / 60 % 60, seconds % 60) } else { format!("{}:{:02}", seconds / 60, seconds % 60) }
}

fn show_voice_paused(button: &gtk::Button, playing: bool) {
    button.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
    // Translators: the button of a voice message's player.
    let name = if playing { tr("Pause") } else { tr("Play") };
    button.set_tooltip_text(Some(name));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
}

/// A voice message as a player (DESIGN.md, "The timeline"): Play and Pause, a progress bar (a click goes there), and
/// its length, then where it is while it plays. The recording is fetched when its row first shows, for its length,
/// and played from the cache; one plays at a time in a conversation.
fn voice_player(view: &Rc<ConversationView>, file: &FileRef) -> gtk::Widget {
    let player = gtk::Box::builder().spacing(10).css_classes(["voice-player"]).halign(gtk::Align::Start).build();
    let button = gtk::Button::builder().css_classes(["circular", "suggested-action"]).valign(gtk::Align::Center).build();
    show_voice_paused(&button, false);
    let bar = gtk::ProgressBar::builder().hexpand(true).valign(gtk::Align::Center).width_request(160).build();
    let time = gtk::Label::builder().css_classes(["numeric", "dim-label", "caption"]).width_chars(4).xalign(1.0).build();
    player.append(&button);
    player.append(&bar);
    player.append(&time);
    player.update_property(&[gtk::accessible::Property::Label(tr("Voice message"))]);
    drag_file(view, &player, file);
    let id = file.id.clone();
    // Playing or paused here before the row was made again (a reaction): it takes over the new row's controls.
    if let Some(now) = view.voice_playing.borrow_mut().as_mut().filter(|now| now.file_id == id) {
        let progress = now.playback.progress();
        show_voice_paused(&button, now.ticking.is_some());
        show_voice_progress(&bar, &time, progress.position, progress.duration);
        now.button = button.downgrade();
        now.bar = bar.downgrade();
        now.time = time.downgrade();
    } else if let Some(length) = view.voice_lengths.borrow().get(&id) {
        time.set_label(&clock(*length));
    } else {
        // Its length: the recording fetched now, as its row shows.
        let (client, user, folder, file) = (view.session.client.clone(), view.own_user().to_string(), view.store.dragged_folder(), file.clone());
        tasks::run(
            async move {
                let path = fetch_to_cache(client, user, file, folder).await.ok()?;
                tokio::task::spawn_blocking(move || vox_linux::playback::Playback::duration_of(&path)).await.ok().flatten()
            },
            glib::clone!(
                #[weak]
                view,
                #[weak]
                time,
                #[to_owned]
                id,
                move |length: Option<Duration>| {
                    if let Some(length) = length {
                        view.voice_lengths.borrow_mut().insert(id, length);
                        if time.label().is_empty() {
                            time.set_label(&clock(length));
                        }
                    }
                }
            ),
        );
    }
    let shown = file.clone();
    button.connect_clicked(glib::clone!(
        #[weak]
        view,
        #[weak]
        bar,
        #[weak]
        time,
        move |button| toggle_voice(&view, &shown, button, &bar, &time)
    ));
    let seek = gtk::GestureClick::new();
    seek.connect_released(glib::clone!(
        #[weak]
        view,
        #[to_owned]
        id,
        move |gesture, _, x, _| {
            let Some(bar) = gesture.widget() else { return };
            let playing = view.voice_playing.borrow();
            let Some(now) = playing.as_ref().filter(|now| now.file_id == id) else { return };
            if let Some(duration) = now.playback.progress().duration {
                let share = (x / f64::from(bar.width().max(1))).clamp(0.0, 1.0);
                let target = duration.mul_f64(share);
                // Shown at once, also while paused, when nothing ticks.
                if now.playback.seek(target).is_ok() {
                    if let (Some(bar), Some(time)) = (now.bar.upgrade(), now.time.upgrade()) {
                        show_voice_progress(&bar, &time, target, Some(duration));
                    }
                }
            }
        }
    ));
    bar.add_controller(seek);
    player.upcast()
}

fn show_voice_progress(bar: &gtk::ProgressBar, time: &gtk::Label, position: Duration, duration: Option<Duration>) {
    match duration {
        Some(duration) if !duration.is_zero() => {
            bar.set_fraction((position.as_secs_f64() / duration.as_secs_f64()).clamp(0.0, 1.0));
            time.set_label(&format!("{} / {}", clock(position), clock(duration)));
        }
        _ => time.set_label(&clock(position)),
    }
}

/// Play or Pause on a voice message: the one playing pauses; another one stops it and starts, once fetched.
fn toggle_voice(view: &Rc<ConversationView>, file: &FileRef, button: &gtk::Button, bar: &gtk::ProgressBar, time: &gtk::Label) {
    let mut playing = view.voice_playing.borrow_mut();
    if let Some(now) = playing.as_mut().filter(|now| now.file_id == file.id) {
        if let Some(ticking) = now.ticking.take() {
            ticking.remove();
            let _ = now.playback.pause();
            show_voice_paused(button, false);
        } else if now.playback.play().is_ok() {
            show_voice_paused(button, true);
            now.ticking = Some(tick_voice(view));
        }
        return;
    }
    // Another one stops.
    playing.take();
    drop(playing);
    button.set_sensitive(false);
    let (client, user, folder) = (view.session.client.clone(), view.own_user().to_string(), view.store.dragged_folder());
    let id = file.id.clone();
    tasks::run(fetch_to_cache(client, user, file.clone(), folder), glib::clone!(
        #[weak]
        view,
        #[weak]
        button,
        #[weak]
        bar,
        #[weak]
        time,
        move |fetched| {
            button.set_sensitive(true);
            let sink = std::env::var("VOX_NUBIS_SPEAKER").ok();
            let opened = fetched.and_then(|path| vox_linux::playback::Playback::open(&path, sink.as_deref()).map_err(|error| error.to_string()));
            let playback = match opened {
                Ok(playback) => playback,
                // Translators: {error} is a technical reason, in English.
                Err(error) => return view.toast(&fill(tr("Cannot play the voice message: {error}"), &[("error", &error)])),
            };
            if let Err(error) = playback.play() {
                return view.toast(&fill(tr("Cannot play the voice message: {error}"), &[("error", &error)]));
            }
            show_voice_paused(&button, true);
            *view.voice_playing.borrow_mut() = Some(VoicePlaying { file_id: id, playback, button: button.downgrade(), bar: bar.downgrade(), time: time.downgrade(), ticking: Some(tick_voice(&view)) });
        }
    ));
}

/// While a voice message plays: its bar and time follow, and at its end it is ready to play again.
fn tick_voice(view: &Rc<ConversationView>) -> glib::SourceId {
    glib::timeout_add_local(Duration::from_millis(100), glib::clone!(
        #[weak]
        view,
        #[upgrade_or]
        glib::ControlFlow::Break,
        move || {
            let mut playing = view.voice_playing.borrow_mut();
            let Some(now) = playing.as_mut() else { return glib::ControlFlow::Break };
            let progress = now.playback.progress();
            let (Some(button), Some(bar), Some(time)) = (now.button.upgrade(), now.bar.upgrade(), now.time.upgrade()) else {
                // Its row is gone: it stops.
                now.ticking = None;
                playing.take();
                return glib::ControlFlow::Break;
            };
            if progress.ended {
                now.ticking = None;
                show_voice_paused(&button, false);
                bar.set_fraction(0.0);
                if let Some(duration) = progress.duration {
                    time.set_label(&clock(duration));
                }
                return glib::ControlFlow::Break;
            }
            show_voice_progress(&bar, &time, progress.position, progress.duration);
            glib::ControlFlow::Continue
        }
    ))
}

/// A link card's width where there is room (narrower where there is not): its picture's, and its text wraps within
/// it.
const LINK_CARD_WIDTH: i32 = 300;
/// A link card's picture is as high as its proportions make it at the card's width, within these.
const LINK_PICTURE_HEIGHTS: (i32, i32) = (100, 200);

/// A link's preview card, filled in when the server has resolved it: the page's image across the top, its title and
/// its site under it, as other messengers show links. The card is the picture's width, and a long title wraps rather
/// than widen it.
pub fn fill_preview(view: &Rc<ConversationView>, slot: &gtk::Box, preview: &LinkPreview) {
    while let Some(child) = slot.first_child() {
        slot.remove(&child);
    }
    let card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["link-card"]).build();
    card.set_overflow(gtk::Overflow::Hidden);
    let held_card = ShrinkBin::new(&card, LINK_CARD_WIDTH, 0.0);
    held_card.set_halign(gtk::Align::Start);
    if let Some(image) = &preview.image_url {
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).build();
        // Until the picture is in, a 1.91:1 space (OpenGraph's usual shape).
        let held = sized(&picture, LINK_CARD_WIDTH, LINK_CARD_WIDTH * 100 / 191);
        card.append(&held);
        let client = view.session.client.clone();
        let image = image.clone();
        // On the server, with the account; elsewhere only where the person lets this computer visit links.
        let elsewhere = client.preview_picture_url(&image).is_none() && view.store.settings().local_link_previews;
        tasks::run(async move { if elsewhere { vox_core::talk_api::pages::picture(&image).await.ok() } else { client.preview_picture(&image).await.ok() } }, glib::clone!(
            #[weak]
            picture,
            #[weak]
            held,
            move |bytes: Option<Vec<u8>>| match bytes.and_then(|bytes| util::texture(&bytes)) {
                Some(texture) => {
                    // Its own proportions at the card's width, within bounds; Cover crops what is beyond them. A
                    // narrower card keeps the shape.
                    let (width, height) = (texture.width().max(1), texture.height().max(1));
                    let shown = (LINK_CARD_WIDTH * height / width).clamp(LINK_PICTURE_HEIGHTS.0, LINK_PICTURE_HEIGHTS.1);
                    held.set_shape(LINK_CARD_WIDTH, shown as f64 / LINK_CARD_WIDTH as f64);
                    picture.set_paintable(Some(&texture));
                }
                // No image after all: no empty space for it.
                None => held.set_visible(false),
            }
        ));
    }
    let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).css_classes(["link-card-text"]).build();
    // Inscriptions, whose size does not follow their text: they take the card's width and never set it. The title
    // has two lines when it is long enough to need them.
    let title_lines = if preview.title.chars().count() > 34 { 2 } else { 1 };
    let title = gtk::Inscription::builder().text(&preview.title).wrap_mode(gtk::pango::WrapMode::WordChar).min_lines(title_lines).nat_lines(title_lines).text_overflow(gtk::InscriptionOverflow::EllipsizeEnd).css_classes(["heading"]).build();
    text.append(&title);
    let site = url::Url::parse(&preview.url).ok().and_then(|url| url.host_str().map(|host| host.trim_start_matches("www.").to_string())).unwrap_or_else(|| preview.url.clone());
    text.append(&gtk::Inscription::builder().text(&site).text_overflow(gtk::InscriptionOverflow::EllipsizeEnd).css_classes(["dim-label", "caption"]).build());
    card.append(&text);
    card.set_tooltip_text(Some(&preview.url));
    let url = preview.url.clone();
    let click = gtk::GestureClick::new();
    click.connect_released(move |_, _, _, _| util::open_uri(&url));
    card.add_controller(click);
    drag_link(&card, &preview.url);
    card.set_cursor_from_name(Some("pointer"));
    slot.append(&held_card);
    // The card is the whole message: it fills the bubble.
    if slot.has_css_class("link-only") {
        if let Some(bubble) = slot.parent() {
            bubble.add_css_class("media");
        }
    }
}

fn pending_row(view: &Rc<ConversationView>, outgoing: &Outgoing) -> gtk::Widget {
    // One's own bubble on the right, faded until the server has it; its state and actions to its left.
    let row = gtk::Box::builder().spacing(6).margin_start(INSET).margin_end(OWN_END).margin_top(2).halign(gtk::Align::End).build();
    let text = match &outgoing.content {
        OutgoingContent::Text(text) => text.clone(),
        OutgoingContent::File { name, .. } => format!("📎 {name}"),
    };
    let label = gtk::Label::builder().label(&text).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).max_width_chars(60).xalign(0.0).build();
    let bubble = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).css_classes(["bubble", "own", "message-pending"]).build();
    bubble.append(&label);
    if matches!(outgoing.content, OutgoingContent::File { .. }) && outgoing.state == OutgoingState::Sending {
        // A file being sent shows how far it got.
        let bar = gtk::ProgressBar::builder().visible(false).build();
        bubble.append(&bar);
        view.register_progress(&outgoing.reference_id, &bar);
    }
    match &outgoing.state {
        OutgoingState::Failed { reason } => {
            bubble.remove_css_class("message-pending");
            row.append(&gtk::Image::builder().icon_name("dialog-error-symbolic").tooltip_text(reason).css_classes(["message-failed"]).build());
            // Translators: beside a message that could not be sent.
            let retry = gtk::Button::builder().label(tr("Retry")).css_classes(["flat"]).build();
            let discard = gtk::Button::builder().label(tr("Discard")).css_classes(["flat"]).build();
            let reference = outgoing.reference_id.clone();
            retry.connect_clicked(glib::clone!(
                #[weak]
                view,
                #[strong]
                reference,
                move |_| view.send(Command::Retry { reference_id: reference.clone() })
            ));
            discard.connect_clicked(glib::clone!(
                #[weak]
                view,
                move |_| view.send(Command::Discard { reference_id: reference.clone() })
            ));
            row.append(&retry);
            row.append(&discard);
        }
        state => {
            let tooltip = match state {
                // Translators: the state of one's own message that the server does not have yet. Waiting to send:
                // offline, it goes once the connection is back.
                OutgoingState::Unconfirmed => tr("Not confirmed by the server yet"),
                OutgoingState::Sending => tr("Sending"),
                _ => tr("Waiting to send"),
            };
            row.append(&gtk::Image::builder().icon_name("document-open-recent-symbolic").tooltip_text(tooltip).css_classes(["dim-label"]).build());
            // An unconfirmed message can be dropped too, rather than wait on an echo that may not come.
            if *state == OutgoingState::Unconfirmed {
                let discard = gtk::Button::builder().label(tr("Discard")).css_classes(["flat"]).build();
                let reference = outgoing.reference_id.clone();
                discard.connect_clicked(glib::clone!(
                    #[weak]
                    view,
                    move |_| view.send(Command::Discard { reference_id: reference.clone() })
                ));
                row.append(&discard);
            }
        }
    }
    row.append(&ShrinkBin::aligned(&bubble, gtk::Align::Fill));
    let (weak, row_weak, bubble_weak, pending) = (Rc::downgrade(view), row.downgrade(), bubble.downgrade(), outgoing.clone());
    menus::attach(&row, true, move |at| {
        let (Some(view), Some(row), Some(bubble)) = (weak.upgrade(), row_weak.upgrade(), bubble_weak.upgrade()) else { return };
        let anchor: gtk::Widget = if at.is_some() { row.upcast() } else { bubble.upcast() };
        pending_menu(&view, &anchor, &pending, at);
    });
    let state = match &outgoing.state {
        OutgoingState::Failed { reason } => fill(tr("Not sent: {reason}"), &[("reason", reason)]),
        OutgoingState::Unconfirmed => tr("Not confirmed by the server yet").into(),
        OutgoingState::Sending => tr("Sending").into(),
        OutgoingState::Queued => tr("Waiting to send").into(),
    };
    // Translators: what a screen reader says for one's own message the server does not have yet: {state} is Sending,
    // Waiting to send and so on.
    view.describe_row(&row, RowInfo::text(&fill(tr("You: {text}. {state}"), &[("text", &text), ("state", &state)])));
    row.upcast()
}

/// A pending or failed message's menu (DESIGN.md, "Menus"): Retry (failed), Edit (text that has not left: back into
/// the composer, to send again), Copy Text, and Discard last.
fn pending_menu(view: &Rc<ConversationView>, anchor: &gtk::Widget, outgoing: &Outgoing, at: Option<(f64, f64)>) {
    let actions = gio::SimpleActionGroup::new();
    let menu = gio::Menu::new();
    let reference = outgoing.reference_id.clone();
    let add = |name: &str, command: fn(String) -> Command| {
        let action = gio::SimpleAction::new(name, None);
        let (weak, reference) = (Rc::downgrade(view), reference.clone());
        action.connect_activate(move |_, _| {
            if let Some(view) = weak.upgrade() {
                view.send(command(reference.clone()));
            }
        });
        actions.add_action(&action);
        action
    };
    let failed = matches!(outgoing.state, OutgoingState::Failed { .. });
    let first = gio::Menu::new();
    if failed {
        first.append(Some(tr("Retry")), Some("pending.retry"));
        add("retry", |reference_id| Command::Retry { reference_id });
    }
    if outgoing.can_take_back() {
        first.append(Some(tr("Edit")), Some("pending.edit"));
        // Not over something being written: the composer must be free for it.
        add("edit", |reference_id| Command::TakeBack { reference_id }).set_enabled(view.composer_is_free());
    }
    if first.n_items() > 0 {
        menu.append_section(None, &first);
    }
    if let OutgoingContent::Text(text) = &outgoing.content {
        let copy = gio::Menu::new();
        copy.append(Some(tr("Copy Text")), Some("pending.copy"));
        menu.append_section(None, &copy);
        let action = gio::SimpleAction::new("copy", None);
        let (clipboard, text) = (anchor.clipboard(), text.clone());
        action.connect_activate(move |_, _| clipboard.set_text(&text));
        actions.add_action(&action);
    }
    // While it is on its way, its outcome is not known yet: nothing to discard.
    if outgoing.state != OutgoingState::Sending {
        let last = gio::Menu::new();
        last.append(Some(tr("Discard")), Some("pending.discard"));
        menu.append_section(None, &last);
        add("discard", |reference_id| Command::Discard { reference_id });
    }
    if menu.n_items() == 0 {
        return;
    }
    let popover = menus::popover(anchor, &menu, "pending", &actions);
    if at.is_none() {
        menus::point_at_visible(&popover);
    }
    menus::show(&popover, at);
}

fn load_user_avatar(view: &Rc<ConversationView>, actor_type: &vox_core::talk_api::chat::ActorType, actor_id: &str, avatar: &adw::Avatar) {
    if *actor_type != vox_core::talk_api::chat::ActorType::Users {
        return;
    }
    let client = view.session.client.clone();
    let user = actor_id.to_string();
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

/// The emoji to offer first in a message's menu: those the person used most in this conversation, then Talk's usual
/// ones.
fn quick_reactions(view: &ConversationView) -> Vec<String> {
    view.quick_reactions
        .get_or_init(|| {
            let items = view.items();
            vox_core::timeline::quick_reactions(held_messages(&items), &vox_core::timeline::DEFAULT_REACTIONS, 6)
        })
        .clone()
}

/// The quick reactions as a row of emoji, those already given marked (choosing one again takes it back).
fn reaction_row(view: &Rc<ConversationView>, message: &Message) -> gtk::Widget {
    let row = gtk::Box::builder().spacing(2).halign(gtk::Align::Center).css_classes(["quick-reactions"]).build();
    for emoji in quick_reactions(view) {
        let mine = message.reactions_self.contains(&emoji);
        // Translators: the quick reactions above a message's menu: one already given is taken back.
        let name = if mine { fill(tr("Take Back {emoji}"), &[("emoji", &emoji)]) } else { fill(tr("React with {emoji}"), &[("emoji", &emoji)]) };
        let button = gtk::Button::builder().label(&emoji).css_classes(["flat", "circular", "quick-reaction"]).tooltip_text(&name).build();
        button.update_property(&[gtk::accessible::Property::Label(&name)]);
        if mine {
            button.add_css_class("mine");
        }
        let id = message.id;
        button.connect_clicked(glib::clone!(
            #[weak]
            view,
            move |button| {
                view.send(Command::React { id, emoji: emoji.clone() });
                if let Some(popover) = button.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
                    popover.popdown();
                }
            }
        ));
        row.append(&button);
    }
    // Any other reaction, from GTK's emoji chooser.
    let more = gtk::Button::builder().icon_name("list-add-symbolic").css_classes(["flat", "circular", "quick-reaction"]).tooltip_text(tr("More Reactions")).build();
    more.update_property(&[gtk::accessible::Property::Label(tr("More Reactions"))]);
    more.connect_clicked(|button| {
        let _ = button.activate_action("message.more-reactions", None);
        if let Some(popover) = button.ancestor(gtk::Popover::static_type()).and_downcast::<gtk::Popover>() {
            popover.popdown();
        }
    });
    row.append(&more);
    row.upcast()
}

/// GTK's emoji chooser, for any reaction, at the place a menu was opened.
fn more_reactions(view: &Rc<ConversationView>, anchor: &gtk::Widget, id: i64, at: Option<(f64, f64)>) {
    let chooser = gtk::EmojiChooser::new();
    chooser.set_parent(anchor);
    if let Some((x, y)) = at {
        chooser.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    }
    chooser.connect_emoji_picked(glib::clone!(
        #[weak]
        view,
        move |_, emoji| view.send(Command::React { id, emoji: emoji.to_string() })
    ));
    chooser.connect_closed(|chooser| {
        let chooser = chooser.clone();
        glib::idle_add_local_once(move || chooser.unparent());
    });
    chooser.popup();
}

/// The text selected in a bubble's label, if any.
fn selected_text(label: Option<&gtk::Label>) -> Option<String> {
    let label = label?;
    let (start, end) = label.selection_bounds()?;
    let (start, end) = (start.min(end) as usize, start.max(end) as usize);
    let text: String = label.text().chars().skip(start).take(end - start).collect();
    (!text.is_empty()).then_some(text)
}

/// What a menu item does, given its target.
type ActionRun = Box<dyn Fn(Option<&glib::Variant>)>;

/// A message's menu (DESIGN.md, "Menus"): the quick reactions and More Reactions; Reply; Copy and Open in Browser;
/// Save; Edit and Pin; Mark Unread from Here and Remind Me; Delete last. With `reactions_only`, the first section
/// alone, for the hover button.
fn open_menu(view: &Rc<ConversationView>, anchor: &gtk::Widget, message: &Message, own: bool, label: Option<&gtk::Label>, at: Option<(f64, f64)>, reactions_only: bool) -> gtk::PopoverMenu {
    let actions = gio::SimpleActionGroup::new();
    let add = |name: &str, run: ActionRun, target: Option<&glib::VariantTy>| {
        let action = gio::SimpleAction::new(name, target);
        action.connect_activate(move |_, parameter| run(parameter));
        actions.add_action(&action);
    };
    let menu = gio::Menu::new();
    let deleted = message.is_deleted();
    let id = message.id;
    let weak = Rc::downgrade(view);
    if !deleted {
        let react = gio::Menu::new();
        react.append_item(&menus::custom("reactions"));
        menu.append_section(None, &react);
        let (weak, anchor) = (weak.clone(), anchor.downgrade());
        add("more-reactions", Box::new(move |_| {
            let (Some(view), Some(anchor)) = (weak.upgrade(), anchor.upgrade()) else { return };
            // Once the menu has gone, so the chooser is not a menu's child.
            glib::idle_add_local_once(move || more_reactions(&view, &anchor, id, at));
        }), None);
    }
    if !reactions_only {
        let respond = gio::Menu::new();
        if message.is_replyable && !deleted {
            // Translators: a message's menu.
            respond.append(Some(tr("Reply")), Some("message.reply"));
            let (weak, message) = (weak.clone(), message.clone());
            add("reply", Box::new(move |_| {
                if let Some(view) = weak.upgrade() {
                    view.start_reply(&message);
                }
            }), None);
        }
        // Into the thread the message is in, from the composer (where the server has threads).
        if let (Some(thread_id), false) = (message.thread(), deleted) {
            if view.session.talk().has("threads") && view.can_chat() {
                respond.append(Some(tr("Reply in Thread")), Some("message.reply-in-thread"));
                let (weak, title) = (weak.clone(), message.thread_title.clone());
                add("reply-in-thread", Box::new(move |_| {
                    if let Some(view) = weak.upgrade() {
                        view.reply_in_thread(thread_id, title.as_deref());
                    }
                }), None);
            }
        }
        // To another conversation: its files shared there, its text quoted as forwarded.
        let forwarded = vox_core::forward::Forwarded::of(message);
        if !deleted && !message.is_system() && !forwarded.is_empty() {
            respond.append(Some(tr("Forward…")), Some("message.forward"));
            let (weak, author) = (weak.clone(), message.actor_display_name.clone());
            add("forward", Box::new(move |_| {
                if let Some(view) = weak.upgrade() {
                    crate::forward_dialog::show(&view, &author, forwarded.clone());
                }
            }), None);
        }
        if respond.n_items() > 0 {
            menu.append_section(None, &respond);
        }
        let copy = gio::Menu::new();
        let clipboard = anchor.clipboard();
        // The selection if there is one, else the whole message.
        let text = selected_text(label).unwrap_or_else(|| vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters));
        if !deleted && !text.trim().is_empty() {
            copy.append(Some(tr("Copy Text")), Some("message.copy"));
            let clipboard = clipboard.clone();
            add("copy", Box::new(move |_| clipboard.set_text(&text)), None);
        }
        let link = format!("{}#message_{id}", view.session.client.conversation_link(&view.token));
        copy.append(Some(tr("Copy Link to Message")), Some("message.copy-link"));
        let copied = link.clone();
        add("copy-link", Box::new(move |_| clipboard.set_text(&copied)), None);
        copy.append(Some(tr("Open in Browser")), Some("message.open"));
        add("open", Box::new(move |_| util::open_uri(&link)), None);
        if copy.n_items() > 0 {
            menu.append_section(None, &copy);
        }
        let files_section = gio::Menu::new();
        // Its files saved to this computer, each where the person picks, or opened in an app the person picks.
        if !deleted {
            let files = message.files();
            let several = files.len() > 1;
            for (index, file) in files.iter().enumerate() {
                // Translators: a message's menu, for each of its files when it has several; {name} is the file's
                // name.
                let (save, open) = if several { (fill(tr("Save {name}…"), &[("name", &file.name)]), fill(tr("Open {name} With…"), &[("name", &file.name)])) } else { (tr("Save As…").to_string(), tr("Open With…").to_string()) };
                files_section.append_item(&menus::item(&save, "message.save", Some(&(index as u32).to_variant())));
                files_section.append_item(&menus::item(&open, "message.open-with", Some(&(index as u32).to_variant())));
            }
            let (saving, saved) = (weak.clone(), files.clone());
            add("save", Box::new(move |parameter| {
                let (Some(view), Some(index)) = (saving.upgrade(), parameter.and_then(|parameter| parameter.get::<u32>())) else { return };
                if let Some(file) = saved.get(index as usize) {
                    crate::viewer::save_as(&view, file);
                }
            }), Some(glib::VariantTy::UINT32));
            let weak = weak.clone();
            add("open-with", Box::new(move |parameter| {
                let (Some(view), Some(index)) = (weak.upgrade(), parameter.and_then(|parameter| parameter.get::<u32>())) else { return };
                if let Some(file) = files.get(index as usize) {
                    open_with(&view, file);
                }
            }), Some(glib::VariantTy::UINT32));
        }
        if files_section.n_items() > 0 {
            menu.append_section(None, &files_section);
        }

        let manage = gio::Menu::new();
        if own && !deleted {
            manage.append(Some(tr("Edit")), Some("message.edit"));
            let (weak, original) = (weak.clone(), editable_text(message));
            add("edit", Box::new(move |_| {
                if let Some(view) = weak.upgrade() {
                    view.start_edit(id, &original);
                }
            }), None);
        }
        // Pinning is for moderators, and both people in a one-to-one, who own it (Talk refuses the others).
        if view.is_moderator() && !deleted && view.session.talk().has("pinned-messages") {
            let pinned = is_pinned(message);
            // Translators: pins the message to the top of its conversation.
            manage.append(Some(if pinned { tr("Unpin") } else { tr_in("verb", "Pin") }), Some("message.pin"));
            let weak = weak.clone();
            add("pin", Box::new(move |_| {
                if let Some(view) = weak.upgrade() {
                    view.send(Command::Pin { id, pinned: !pinned });
                }
            }), None);
        }
        if manage.n_items() > 0 {
            menu.append_section(None, &manage);
        }

        // For the person alone: coming back to the message later.
        let later = gio::Menu::new();
        if vox_core::timeline::offers_unread_from_here(message, view.own_user()) && view.session.talk().has("chat-read-marker") {
            later.append(Some(tr("Mark Unread from Here")), Some("message.unread-from-here"));
            let weak = weak.clone();
            add("unread-from-here", Box::new(move |_| {
                if let Some(view) = weak.upgrade() {
                    view.mark_unread_from(id);
                }
            }), None);
        }
        // Reminders: Talk notifies the account about the message at the time chosen.
        if !deleted {
            let remind = gio::Menu::new();
            // Translators: a message's menu, Remind Me: when a notification brings the message back.
            remind.append_item(&menus::item(tr("In an Hour"), "message.remind", Some(&"hour".to_variant())));
            remind.append_item(&menus::item(tr("Tomorrow at 9:00"), "message.remind", Some(&"tomorrow".to_variant())));
            remind.append_item(&menus::item(tr("Next Week"), "message.remind", Some(&"week".to_variant())));
            later.append_submenu(Some(tr("Remind Me")), &remind);
            let weak = weak.clone();
            add("remind", Box::new(move |parameter| {
                let Some(view) = weak.upgrade() else { return };
                let now = vox_core::now_seconds();
                // 9:00 on a day to come: tomorrow, or next week's Monday.
                let nine_on = |days: i32| {
                    glib::DateTime::now_local()
                        .ok()
                        .and_then(|time| time.add_days(days).ok())
                        .and_then(|time| glib::DateTime::from_local(time.year(), time.month(), time.day_of_month(), 9, 0, 0.0).ok())
                        .map(|time| time.to_unix())
                        .unwrap_or(now + i64::from(days) * 86_400)
                };
                let at = match parameter.and_then(|parameter| parameter.get::<String>()).as_deref() {
                    Some("tomorrow") => nine_on(1),
                    Some("week") => nine_on(8 - glib::DateTime::now_local().map(|time| time.day_of_week()).unwrap_or(1)),
                    _ => now + 3600,
                };
                let (client, token) = (view.session.client.clone(), view.token.clone());
                tasks::run(async move { client.set_reminder(&token, id, at).await.map(|_| ()) }, glib::clone!(
                    #[weak]
                    view,
                    move |result| match result {
                        Ok(()) => view.toast(tr("Reminder set")),
                        Err(error) => view.toast(&error.to_string()),
                    }
                ));
            }), Some(glib::VariantTy::STRING));
        }
        if later.n_items() > 0 {
            menu.append_section(None, &later);
        }

        if own && !deleted {
            let danger = gio::Menu::new();
            danger.append(Some(tr("Delete…")), Some("message.delete"));
            menu.append_section(None, &danger);
            let (weak, anchor) = (weak.clone(), anchor.downgrade());
            add("delete", Box::new(move |_| {
                let Some(view) = weak.upgrade() else { return };
                let dialog = adw::AlertDialog::new(Some(tr("Delete Message?")), Some(tr("It is deleted for everyone in the conversation.")));
                dialog.add_responses(&[("cancel", tr("Cancel")), ("delete", tr("Delete"))]);
                dialog.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
                dialog.set_default_response(Some("cancel"));
                dialog.connect_response(Some("delete"), move |_, _| view.send(Command::Delete { id }));
                dialog.present(anchor.upgrade().as_ref());
            }), None);
        }
    }
    let popover = menus::popover(anchor, &menu, "message", &actions);
    if !deleted {
        popover.add_child(&reaction_row(view, message), "reactions");
    }
    // Closed, the menu gives the focus back to the row, which hands it to its text; a selectable label selects all of
    // itself as it takes the focus, so the whole message showed selected after using its menu. Its selection is put
    // back as it was.
    if let Some(label) = label {
        let (selection, label) = (label.selection_bounds(), label.downgrade());
        popover.connect_closed(move |_| {
            let label = label.clone();
            glib::idle_add_local_once(move || {
                if let Some(label) = label.upgrade().filter(|label| label.has_focus()) {
                    let (start, end) = selection.unwrap_or((0, 0));
                    label.select_region(start, end);
                }
            });
        });
    }
    // From the keyboard, at the bubble: at what shows of it (a hover button keeps its own place).
    if at.is_none() && !anchor.is::<gtk::Button>() {
        menus::point_at_visible(&popover);
    }
    menus::show(&popover, at);
    popover
}

/// Fetches a file into the cache (where a drag out fetches it too), unless it is there already: its path there.
async fn fetch_to_cache(client: vox_core::talk_api::Client, user: String, file: FileRef, folder: std::path::PathBuf) -> Result<std::path::PathBuf, String> {
    let target = folder.join(&file.id).join(&file.name);
    if target.exists() {
        return Ok(target);
    }
    let parent = target.parent().map(|parent| parent.to_path_buf()).unwrap_or(folder);
    tokio::fs::create_dir_all(&parent).await.map_err(|error| error.to_string())?;
    let partial = target.with_extension("partial");
    let mut writer = tokio::fs::File::create(&partial).await.map_err(|error| error.to_string())?;
    client.download_to(&user, &file.path, &mut writer, |_| {}).await.map_err(|error| error.to_string())?;
    tokio::io::AsyncWriteExt::flush(&mut writer).await.map_err(|error| error.to_string())?;
    tokio::fs::rename(&partial, &target).await.map_err(|error| error.to_string())?;
    Ok(target)
}

/// Open With…: the file fetched into the cache, then handed to the app the person picks (GTK's file launcher asks,
/// through the OpenURI portal). Where the portal does not answer (a desktop without `xdg-desktop-portal` running), GTK
/// has no chooser to show and nothing would happen: the file opens in the default app for its type instead, and a
/// toast says why it did not ask.
fn open_with(view: &Rc<ConversationView>, file: &FileRef) {
    let (client, user, folder) = (view.session.client.clone(), view.own_user().to_string(), view.store.dragged_folder());
    let name = file.name.clone();
    // Dismissed once the file is here, so what comes next does not wait behind it in the toasts' queue.
    // Translators: a toast while a file is fetched to open it; {name} is the file's name.
    let opening = adw::Toast::new(&fill(tr("Opening {name}…"), &[("name", &name)]));
    view.add_toast(opening.clone());
    tasks::run(fetch_to_cache(client, user, file.clone(), folder), glib::clone!(
        #[weak]
        view,
        move |result| match result {
            Ok(path) => {
                opening.dismiss();
                let (view, name) = (view.clone(), name.clone());
                glib::spawn_future_local(async move {
                    if open_uri_portal_runs().await {
                        choose_app(&view, &path, name);
                    } else {
                        open_in_default_app(&view, &path, &name);
                    }
                });
            }
            Err(error) => {
                opening.dismiss();
                // Translators: {name} is a file's name, {error} a technical reason, in English.
                view.toast(&fill(tr("Cannot open {name}: {error}"), &[("name", &name), ("error", &error)]));
            }
        }
    ));
}

/// Whether the desktop portal's OpenURI answers on the session bus, within a few seconds.
async fn open_uri_portal_runs() -> bool {
    let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else { return false };
    let answer = bus
        .call_future(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.DBus.Properties",
            "Get",
            Some(&("org.freedesktop.portal.OpenURI", "version").to_variant()),
            None,
            gio::DBusCallFlags::NONE,
            3000,
        )
        .await;
    answer.is_ok()
}

/// GTK's file launcher, which asks for the app through the portal.
fn choose_app(view: &Rc<ConversationView>, path: &std::path::Path, name: String) {
    let launcher = gtk::FileLauncher::new(Some(&gio::File::for_path(path)));
    launcher.set_always_ask(true);
    let parent = view.widget().root().and_downcast::<gtk::Window>();
    launcher.launch(parent.as_ref(), gio::Cancellable::NONE, glib::clone!(
        #[weak]
        view,
        move |launched| {
            // Dismissing the app chooser is no error worth a toast.
            if let Err(error) = launched {
                if !error.matches(gtk::DialogError::Dismissed) && !error.matches(gtk::DialogError::Cancelled) {
                    view.toast(&fill(tr("Cannot open {name}: {error}"), &[("name", &name), ("error", &error.message())]));
                }
            }
        }
    ));
}

/// Without the portal: the default app for the file's type opens it, and a toast says so, and why.
fn open_in_default_app(view: &Rc<ConversationView>, path: &std::path::Path, name: &str) {
    let file = gio::File::for_path(path);
    let (content_type, _) = gio::content_type_guess(Some(path), None);
    let Some(app) = gio::AppInfo::default_for_type(&content_type, false) else {
        // Translators: the desktop portal is the part of the desktop that lets a person pick an app.
        view.toast(&fill(tr("No app here opens {name}, and choosing one needs the desktop portal, which is not running"), &[("name", &name)]));
        return;
    };
    match app.launch(&[file], None::<&gio::AppLaunchContext>) {
        Ok(()) => view.toast(&fill(tr("Opened in {app}: choosing another app needs the desktop portal, which is not running"), &[("app", &app.display_name())])),
        Err(error) => view.toast(&fill(tr("Cannot open {name}: {error}"), &[("name", &name), ("error", &error.message())])),
    }
}

/// A message's context menu on its row: a right click anywhere on it (before the text, so a selectable label's own
/// menu does not take the click) or a long press opens it at the pointer; the Menu key, pointing at the bubble.
fn attach_menu(view: &Rc<ConversationView>, row: &gtk::Box, bubble: &gtk::Box, message: &Message, own: bool, label: Option<&gtk::Label>) {
    let (weak, row_weak, bubble_weak, label) = (Rc::downgrade(view), row.downgrade(), bubble.downgrade(), label.map(|label| label.downgrade()));
    let message = message.clone();
    menus::attach(row, true, move |at| {
        let (Some(view), Some(row), Some(bubble)) = (weak.upgrade(), row_weak.upgrade(), bubble_weak.upgrade()) else { return };
        let label = label.as_ref().and_then(|label| label.upgrade());
        let anchor: gtk::Widget = if at.is_some() { row.upcast() } else { bubble.upcast() };
        open_menu(&view, &anchor, &message, own, label.as_ref(), at, false);
    });
}

/// The small toolbar beside a bubble, shown under the pointer and while the message has the keyboard's focus, as
/// GNOME's chat apps have it: React (the quick reactions), Reply, and More (the whole menu).
fn hover_actions(view: &Rc<ConversationView>, message: &Message, own: bool, label: Option<&gtk::Label>) -> gtk::Box {
    // Hidden in a narrow timeline, where its room is the bubble's: the menu is a long press or a right click away.
    let actions = gtk::Box::builder().spacing(2).valign(gtk::Align::Start).visible(!view.is_narrow()).css_classes(["message-actions"]).build();
    let button = |icon: &str, name: &str| {
        let button = gtk::Button::builder().icon_name(icon).tooltip_text(name).css_classes(["flat", "circular", "message-action"]).build();
        button.update_property(&[gtk::accessible::Property::Label(name)]);
        button
    };
    // Translators: the small toolbar beside a message under the pointer; More opens the message's menu.
    let react = button("face-smile-symbolic", tr("Add Reaction"));
    let reply = button("mail-reply-sender-symbolic", tr("Reply"));
    let more = button("view-more-symbolic", tr("More"));
    for (button, reactions_only) in [(&react, true), (&more, false)] {
        let (weak, message, label, holder) = (Rc::downgrade(view), message.clone(), label.map(|label| label.downgrade()), actions.downgrade());
        button.connect_clicked(move |button| {
            let Some(view) = weak.upgrade() else { return };
            let label = label.as_ref().and_then(|label| label.upgrade());
            // The toolbar stays while its menu is open, though the pointer has left the row.
            if let Some(holder) = holder.upgrade() {
                holder.add_css_class("open");
            }
            let popover = open_menu(&view, button.upcast_ref(), &message, own, label.as_ref(), None, reactions_only);
            let holder = holder.clone();
            popover.connect_closed(move |_| {
                if let Some(holder) = holder.upgrade() {
                    holder.remove_css_class("open");
                }
            });
        });
    }
    let (weak, replied) = (Rc::downgrade(view), message.clone());
    reply.connect_clicked(move |_| {
        if let Some(view) = weak.upgrade() {
            view.start_reply(&replied);
        }
    });
    let deleted = message.is_deleted();
    react.set_visible(!deleted);
    reply.set_visible(!deleted && message.is_replyable);
    actions.append(&react);
    actions.append(&reply);
    actions.append(&more);
    actions
}

/// A bubble with its hover actions on its inner side: after it for others' messages, before it for one's own.
fn bubble_line(bubble: &gtk::Box, actions: &gtk::Box, own: bool) -> gtk::Box {
    let side = if own { gtk::Align::End } else { gtk::Align::Start };
    let line = gtk::Box::builder().spacing(4).halign(side).build();
    // Held so the line asks the bubble its width without a height (`ShrinkBin`): its text then wraps to the room
    // there is, beside a card or a picture too, and the bubble is laid out at the width it was measured at.
    let held = ShrinkBin::aligned(bubble, side);
    if own {
        line.append(actions);
        line.append(&held);
    } else {
        line.append(&held);
        line.append(actions);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::{inline_markdown, text_accent_of, CODE_CLOSE, CODE_OPEN};

    #[test]
    fn the_text_accent_is_darker_in_light_and_lighter_in_dark() {
        let hex = |(red, green, blue): (f32, f32, f32)| format!("#{:02x}{:02x}{:02x}", (red * 255.0).round() as u8, (green * 255.0).round() as u8, (blue * 255.0).round() as u8);
        // GNOME's blue and yellow accents, as libadwaita gives them.
        let blue = (0x35 as f32 / 255.0, 0x84 as f32 / 255.0, 0xe4 as f32 / 255.0);
        let yellow = (0xc8 as f32 / 255.0, 0x88 as f32 / 255.0, 0.0);
        assert_eq!(hex(text_accent_of(blue, false)), "#0048a3");
        assert_eq!(hex(text_accent_of(blue, true)), "#81d0ff");
        assert_eq!(hex(text_accent_of(yellow, false)), "#773c00");
        assert_eq!(hex(text_accent_of(yellow, true)), "#ffc057");
    }

    #[test]
    fn block_markdown_marks_lines() {
        use super::block_markdown;
        assert_eq!(block_markdown("&gt; quoted\n- one\n* two\n# Title"), "<span alpha=\"70%\">▎ quoted</span>\n  • one\n  • two\n<span size=\"larger\" weight=\"bold\">Title</span>");
        assert_eq!(block_markdown("```\nlet x = 1;\n```\nafter"), format!("{CODE_OPEN}let x = 1;{CODE_CLOSE}\nafter"));
        assert_eq!(block_markdown("plain line"), "plain line");
        assert_eq!(block_markdown("1. one\n   - nested"), "1. one\n    • nested");
        assert_eq!(block_markdown("| Name | Count |\n|---|---|\n| <b>apples</b> | 3 |\nafter"), "<b><tt>Name    Count</tt></b>\n<tt><b>apples</b>  3</tt>\nafter");
    }

    #[test]
    fn inline_markdown_marks_pairs_only() {
        assert_eq!(inline_markdown("a **b** c"), "a <b>b</b> c");
        assert_eq!(inline_markdown("*it* and `code`"), format!("<i>it</i> and {CODE_OPEN}code{CODE_CLOSE}"));
        // Fences and the code between them are left whole, and no mark spans lines.
        assert_eq!(inline_markdown("```\nlet *x* = 1;\n```\n*a\nb*"), "```\nlet *x* = 1;\n```\n*a\nb*");
        assert_eq!(inline_markdown("2 * 3 * 4"), "2 * 3 * 4");
        assert_eq!(inline_markdown("~~gone~~ **open"), "<s>gone</s> **open");
    }

    #[test]
    fn inline_markdown_takes_underscores_at_word_edges() {
        // Talk's web client sends and shows these as Markdown too (a message from Talk Desktop 2.3.7).
        assert_eq!(inline_markdown("Some _italic_ and __bold__ text."), "Some <i>italic</i> and <b>bold</b> text.");
        // Not inside a word, nor around a space, nor without its partner.
        assert_eq!(inline_markdown("snake_case_name and file_1.txt"), "snake_case_name and file_1.txt");
        assert_eq!(inline_markdown("a _ b _ c and _open"), "a _ b _ c and _open");
        // Beside code, whose span's tag has an underscore of its own, and inside it.
        assert_eq!(inline_markdown("_it_ `snake_case`"), format!("<i>it</i> {CODE_OPEN}snake_case{CODE_CLOSE}"));
        assert_eq!(inline_markdown("_a `b` c_"), format!("<i>a {CODE_OPEN}b{CODE_CLOSE} c</i>"));
    }
}
