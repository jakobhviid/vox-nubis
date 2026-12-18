//! A message in the timeline (DESIGN.md, "The timeline"): grouped under its author, its rich text, files, link
//! preview, the message it replies to, reactions, and its state; system messages as one quiet line; days apart.

use crate::conversation::{Command, ConversationView};
use crate::tasks;
use crate::util;
use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use vox_core::links::{preview_links, PreviewState};
use vox_core::talk_api::chat::{Message, Parent};
use vox_core::talk_api::references::LinkPreview;
use vox_core::talk_api::rich::{FileRef, MentionKind, Segment};
use vox_core::timeline::{Outgoing, OutgoingContent, OutgoingState};

/// What the timeline shows.
#[derive(Clone, Debug)]
pub enum Item {
    Message(Box<Message>),
    Pending(Outgoing),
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
const QUICK_REACTIONS: [&str; 6] = ["👍", "❤️", "😂", "😮", "😢", "🎉"];

/// The rows for the view's items, reusing those whose message did not change.
pub fn layout(view: &Rc<ConversationView>) -> Vec<gtk::Widget> {
    let items = view.items();
    let read = view.last_common_read();
    let mut rows = Vec::new();
    let mut previous: Option<(String, i64, bool)> = None;
    let mut last_day = None;
    let unread_from = view.unread_from();
    let mut line_drawn = false;
    let mut index = 0;
    while index < items.len() {
        let item = &items[index];
        index += 1;
        match item {
            Item::Message(message) => {
                // "New messages" before the first message someone else wrote since the conversation was last read.
                if !line_drawn && unread_from > 0 && message.id > unread_from && message.actor_id != view.own_user() {
                    line_drawn = true;
                    let widget = view.cached_row("new-messages", 1).unwrap_or_else(|| {
                        let widget = new_messages_line();
                        view.cache_row("new-messages".into(), 1, &widget);
                        widget
                    });
                    rows.push(widget);
                    previous = None;
                }
                let day = util::day_key(message.timestamp);
                if last_day != Some(day) {
                    last_day = Some(day);
                    rows.push(day_separator(message.timestamp));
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
                        let key = format!("s{}", message.id);
                        let widget = match view.cached_row(&key, fingerprint) {
                            Some(widget) => widget,
                            None => {
                                let widget = system_run_row(&events);
                                view.cache_row(key, fingerprint, &widget);
                                for event in &events {
                                    view.cache_row(format!("m{}", event.id), fingerprint, &widget);
                                }
                                widget
                            }
                        };
                        rows.push(widget);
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
                    let read_by_all = own && read.is_some_and(|read| last.id <= read);
                    let mut hasher = std::collections::hash_map::DefaultHasher::new();
                    for member in &run {
                        fingerprint_message(member, grouped, read_by_all).hash(&mut hasher);
                    }
                    let fingerprint = hasher.finish();
                    let key = format!("g{}", message.id);
                    let widget = match view.cached_row(&key, fingerprint) {
                        Some(widget) => widget,
                        None => {
                            let widget = picture_group_row(view, &run, grouped, own, read_by_all);
                            view.cache_row(key, fingerprint, &widget);
                            // Each picture's message finds the group, for a search hit or a reply's jump.
                            for member in &run {
                                view.cache_row(format!("m{}", member.id), fingerprint, &widget);
                            }
                            widget
                        }
                    };
                    rows.push(widget);
                    continue;
                }
                let read_by_all = own && read.is_some_and(|read| message.id <= read);
                let fingerprint = fingerprint_message(message, grouped, read_by_all);
                let key = format!("m{}", message.id);
                let widget = match view.cached_row(&key, fingerprint) {
                    Some(widget) => widget,
                    None => {
                        let widget = if system { system_row(message) } else { message_row(view, message, grouped, own, read_by_all) };
                        view.cache_row(key, fingerprint, &widget);
                        widget
                    }
                };
                rows.push(widget);
            }
            Item::Pending(outgoing) => {
                let mut hasher = std::collections::hash_map::DefaultHasher::new();
                format!("{:?}", outgoing.state).hash(&mut hasher);
                let key = format!("p{}", outgoing.reference_id);
                let fingerprint = hasher.finish();
                let widget = match view.cached_row(&key, fingerprint) {
                    Some(widget) => widget,
                    None => {
                        let widget = pending_row(view, outgoing);
                        view.cache_row(key, fingerprint, &widget);
                        widget
                    }
                };
                rows.push(widget);
                previous = None;
            }
        }
    }
    // The list view's items move each widget into their own box when they show it (conversation.rs).
    rows
}

/// The line before the first unread message: "New messages" between two rules, in the accent colour.
fn new_messages_line() -> gtk::Widget {
    let line = gtk::Box::builder().spacing(10).margin_start(16).margin_end(16).margin_top(10).margin_bottom(4).css_classes(["new-messages"]).build();
    line.append(&gtk::Separator::builder().hexpand(true).valign(gtk::Align::Center).build());
    line.append(&gtk::Label::builder().label("New Messages").css_classes(["caption-heading"]).build());
    line.append(&gtk::Separator::builder().hexpand(true).valign(gtk::Align::Center).build());
    line.upcast()
}

/// Where the "New messages" line is among the rows, if it is drawn.
pub fn new_messages_position(view: &ConversationView, rows: &[gtk::Widget]) -> Option<usize> {
    let line = view.cached_row("new-messages", 1)?;
    rows.iter().position(|row| *row == line)
}

fn fingerprint_message(message: &Message, grouped: bool, read: bool) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    message.id.hash(&mut hasher);
    message.message.hash(&mut hasher);
    message.last_edit_timestamp.hash(&mut hasher);
    format!("{:?}{:?}", message.reactions, message.reactions_self).hash(&mut hasher);
    message.is_deleted().hash(&mut hasher);
    grouped.hash(&mut hasher);
    read.hash(&mut hasher);
    hasher.finish()
}

fn day_separator(timestamp: i64) -> gtk::Widget {
    gtk::Label::builder().label(util::day(timestamp)).css_classes(["dim-label", "day-separator"]).margin_top(16).margin_bottom(8).build().upcast()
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
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(4).margin_bottom(4).build();
    let line = gtk::Box::builder().spacing(6).halign(gtk::Align::Center).build();
    line.append(&gtk::Label::builder().label(format!("{}  ·  {}", system_text(telling), util::clock(telling.timestamp))).wrap(true).justify(gtk::Justification::Center).css_classes(["dim-label", "system-message"]).build());
    let more = gtk::ToggleButton::builder().label(format!("{} more", events.len() - 1)).css_classes(["flat", "system-more"]).valign(gtk::Align::Center).build();
    line.append(&more);
    column.append(&line);
    let all = gtk::Box::builder().orientation(gtk::Orientation::Vertical).build();
    for event in events {
        all.append(&system_row(event));
    }
    let revealer = gtk::Revealer::builder().child(&all).transition_type(gtk::RevealerTransitionType::SlideDown).build();
    column.append(&revealer);
    let open = OPEN_RUNS.with(|runs| runs.borrow().contains(&first));
    more.set_active(open);
    revealer.set_reveal_child(open);
    let hidden = events.len() - 1;
    more.connect_toggled(move |button| {
        let open = button.is_active();
        revealer.set_reveal_child(open);
        button.set_label(&if open { "Fewer".to_string() } else { format!("{hidden} more") });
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
        more.set_label("Fewer");
    }
    column.upcast()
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
        .margin_top(4)
        .margin_bottom(4)
        .build()
        .upcast()
}

/// Pango markup for a message's text: escaped, links made clickable, mentions as accented names.
fn markup(message: &Message, own_user: &str, own_message: bool) -> String {
    let mut out = String::new();
    for segment in message.segments() {
        match segment {
            Segment::Text(text) => out.push_str(&linkify(&text, message.markdown)),
            Segment::Mention(mention) => {
                let name = glib::markup_escape_text(&mention.name);
                let me = mention.kind == MentionKind::Everyone || (mention.kind == MentionKind::User && mention.id == own_user);
                if own_message {
                    out.push_str(&format!("<b>@{name}</b>"));
                } else if me {
                    out.push_str(&format!("<span weight=\"bold\" background=\"#3584e4\" foreground=\"white\"> @{name} </span>"));
                } else {
                    out.push_str(&format!("<span weight=\"bold\" foreground=\"#3584e4\">@{name}</span>"));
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
/// `1. `), headings (`# `) and fenced code (```), as text marks rather than layout.
pub fn block_markdown(markup: &str) -> String {
    let mut lines = Vec::new();
    let mut in_code = false;
    for line in markup.split('\n') {
        if line.trim_start().starts_with("```") {
            in_code = !in_code;
            continue;
        }
        if in_code {
            lines.push(format!("<tt>{line}</tt>"));
            continue;
        }
        let trimmed = line.trim_start();
        let converted = if let Some(rest) = trimmed.strip_prefix("&gt; ") {
            format!("<span alpha=\"70%\">▎ {rest}</span>")
        } else if let Some(rest) = trimmed.strip_prefix("- ").or_else(|| trimmed.strip_prefix("* ")) {
            format!("  • {rest}")
        } else if let Some(rest) = trimmed.strip_prefix("### ").or_else(|| trimmed.strip_prefix("## ")).or_else(|| trimmed.strip_prefix("# ")) {
            format!("<b>{rest}</b>")
        } else {
            line.to_string()
        };
        lines.push(converted);
    }
    lines.join("\n")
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

/// The inline Markdown Talk's messages use, on already escaped text: `**bold**`, `*italic*`, `~~struck~~` and
/// `` `code` ``. A delimiter without its closing partner stays as written.
pub fn inline_markdown(escaped: &str) -> String {
    let rules: [(&str, &str, &str); 4] = [("`", "<tt>", "</tt>"), ("**", "<b>", "</b>"), ("~~", "<s>", "</s>"), ("*", "<i>", "</i>")];
    let mut text = escaped.to_string();
    for (delimiter, open, close) in rules {
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(start) = rest.find(delimiter) {
            let after = &rest[start + delimiter.len()..];
            match after.find(delimiter) {
                Some(end) if end > 0 && !after[..end].starts_with(' ') && !after[..end].ends_with(' ') => {
                    out.push_str(&rest[..start]);
                    out.push_str(open);
                    out.push_str(&after[..end]);
                    out.push_str(close);
                    rest = &after[end + delimiter.len()..];
                }
                _ => {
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


fn message_row(view: &Rc<ConversationView>, message: &Message, grouped: bool, own: bool, read_by_all: bool) -> gtk::Widget {
    // Bubbles: one's own on the right in the accent colour, everyone else's on the left under their avatar.
    let row = gtk::Box::builder().spacing(8).margin_start(12).margin_end(12).margin_top(if grouped { 2 } else { 10 }).build();
    if !own {
        if grouped {
            row.append(&gtk::Box::builder().width_request(32).build());
        } else {
            let avatar = adw::Avatar::new(32, Some(&message.actor_display_name), true);
            avatar.set_valign(gtk::Align::Start);
            load_user_avatar(view, &message.actor_type, &message.actor_id, &avatar);
            row.append(&avatar);
        }
    }
    let side = if own { gtk::Align::End } else { gtk::Align::Start };
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(3).hexpand(true).halign(side).build();
    if !own && !grouped && !view.is_one_to_one() {
        let name = if message.actor_display_name.is_empty() { "Guest".to_string() } else { message.actor_display_name.clone() };
        column.append(&gtk::Label::builder().label(name).xalign(0.0).css_classes(["message-author", "caption-heading"]).margin_start(12).build());
    }
    let bubble = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).halign(side).css_classes(["bubble", if own { "own" } else { "other" }]).build();
    bubble.set_overflow(gtk::Overflow::Hidden);
    if let Some(parent) = &message.parent {
        bubble.append(&quote(parent));
    }
    if message.is_deleted() {
        bubble.append(&gtk::Label::builder().label("Message deleted").xalign(0.0).css_classes(["dim-label"]).build());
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
        let files = message.files();
        let media_only = label.is_none() && files.len() == 1 && files[0].preview_available && (files[0].is_image() || files[0].is_video());
        for file in files {
            bubble.append(&file_card(view, message.id, &file));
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
    // The bubble's foot: edited, the time, and for one's own the read mark.
    let foot = gtk::Box::builder().spacing(4).halign(gtk::Align::End).css_classes(["bubble-foot"]).build();
    if message.last_edit_timestamp.is_some() && !message.is_deleted() {
        foot.append(&gtk::Label::builder().label("edited").css_classes(["message-time"]).build());
    }
    foot.append(&gtk::Label::builder().label(util::clock(message.timestamp)).css_classes(["message-time"]).build());
    if own && read_by_all {
        foot.append(&gtk::Image::builder().icon_name("object-select-symbolic").pixel_size(12).tooltip_text("Read").css_classes(["message-time"]).build());
    }
    bubble.append(&foot);
    if !message.is_deleted() {
        drag_message(view, &bubble, message);
    }
    column.append(&bubble);
    if !message.reactions.is_empty() {
        let reactions = gtk::Box::builder().spacing(4).halign(side).build();
        for (emoji, count) in &message.reactions {
            let mine = message.reactions_self.iter().any(|own| own == emoji);
            let chip = gtk::ToggleButton::builder().label(format!("{emoji} {count}")).active(mine).css_classes(["reaction-chip"]).build();
            let id = message.id;
            let emoji = emoji.clone();
            chip.connect_clicked(glib::clone!(
                #[weak]
                view,
                move |_| view.send(Command::React { id, emoji: emoji.clone() })
            ));
            reactions.append(&chip);
        }
        column.append(&reactions);
    }
    row.append(&column);
    attach_menu(view, &row, message, own);
    row.upcast()
}

/// A message that is one picture or video and nothing else: no text, no reply, no reactions.
fn is_lone_picture(message: &Message) -> bool {
    if message.is_system() || message.is_deleted() || message.parent.is_some() || !message.reactions.is_empty() {
        return false;
    }
    let files = message.files();
    files.len() == 1 && files[0].preview_available && (files[0].is_image() || files[0].is_video()) && markup(message, "", false).is_empty()
}

/// Pictures sent one after another, as tiles in one bubble; its menu is the last one's.
fn picture_group_row(view: &Rc<ConversationView>, run: &[&Message], grouped: bool, own: bool, read_by_all: bool) -> gtk::Widget {
    let first = run[0];
    let last = run[run.len() - 1];
    let row = gtk::Box::builder().spacing(8).margin_start(12).margin_end(12).margin_top(if grouped { 2 } else { 10 }).build();
    if !own {
        if grouped {
            row.append(&gtk::Box::builder().width_request(32).build());
        } else {
            let avatar = adw::Avatar::new(32, Some(&first.actor_display_name), true);
            avatar.set_valign(gtk::Align::Start);
            load_user_avatar(view, &first.actor_type, &first.actor_id, &avatar);
            row.append(&avatar);
        }
    }
    let side = if own { gtk::Align::End } else { gtk::Align::Start };
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(3).hexpand(true).halign(side).build();
    if !own && !grouped && !view.is_one_to_one() {
        column.append(&gtk::Label::builder().label(&first.actor_display_name).xalign(0.0).css_classes(["message-author", "caption-heading"]).margin_start(12).build());
    }
    let bubble = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).halign(side).css_classes(["bubble", if own { "own" } else { "other" }, "media"]).build();
    bubble.set_overflow(gtk::Overflow::Hidden);
    let grid = gtk::Grid::builder().row_spacing(2).column_spacing(2).build();
    // Two to a row, three when there are many.
    let across = if run.len() > 4 { 3 } else { 2 };
    let size = if across == 3 { 118 } else { 178 };
    for (position, message) in run.iter().enumerate() {
        if let Some(file) = message.files().into_iter().next() {
            grid.attach(&picture_tile(view, message.id, &file, size), (position % across) as i32, (position / across) as i32, 1, 1);
        }
    }
    bubble.append(&grid);
    let foot = gtk::Box::builder().spacing(4).halign(gtk::Align::End).css_classes(["bubble-foot"]).build();
    foot.append(&gtk::Label::builder().label(format!("{} pictures · {}", run.len(), util::clock(last.timestamp))).css_classes(["message-time"]).build());
    if own && read_by_all {
        foot.append(&gtk::Image::builder().icon_name("object-select-symbolic").pixel_size(12).tooltip_text("Read").css_classes(["message-time"]).build());
    }
    bubble.append(&foot);
    column.append(&bubble);
    row.append(&column);
    attach_menu(view, &row, last, own);
    row.upcast()
}

/// A picture held to `width` by `height`: a picture asks for its image's whole size, which would stretch the bubble.
fn sized(picture: &gtk::Picture, width: i32, height: i32) -> gtk::Widget {
    picture.set_can_shrink(true);
    picture.set_size_request(width, height);
    let tall = adw::Clamp::builder().orientation(gtk::Orientation::Vertical).maximum_size(height).tightening_threshold(height).child(picture).build();
    adw::Clamp::builder().maximum_size(width).tightening_threshold(width).child(&tall).build().upcast()
}

/// A square tile of a picture or video, opening it on a click.
fn picture_tile(view: &Rc<ConversationView>, message_id: i64, file: &FileRef, size: i32) -> gtk::Widget {
    let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).width_request(size).height_request(size).can_shrink(true).tooltip_text(&file.name).build();
    let client = view.session.client.clone();
    let id = file.id.clone();
    tasks::run(async move { client.file_preview(&id, (size * 2) as u32, (size * 2) as u32).await.ok() }, glib::clone!(
        #[weak]
        picture,
        move |bytes: Option<Vec<u8>>| {
            if let Some(texture) = bytes.and_then(|bytes| util::texture(&bytes)) {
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
    sized(&picture, size, size)
}

fn poll_card(view: &Rc<ConversationView>, message: &Message, poll_id: i64) -> gtk::Widget {
    let name = message.message_parameters.values().find(|parameter| parameter.kind == "talk-poll").map(|parameter| parameter.name.clone()).unwrap_or_default();
    let card = gtk::Box::builder().spacing(10).css_classes(["file-card"]).halign(gtk::Align::Start).build();
    card.append(&gtk::Label::new(Some("📊")));
    let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
    text.append(&gtk::Label::builder().label(&name).xalign(0.0).wrap(true).css_classes(["heading"]).build());
    text.append(&gtk::Label::builder().label("Poll · open to vote or see the results").xalign(0.0).css_classes(["dim-label", "caption"]).build());
    card.append(&text);
    let click = gtk::GestureClick::new();
    click.connect_released(glib::clone!(
        #[weak]
        view,
        move |_, _, _, _| view.open_poll(poll_id)
    ));
    card.add_controller(click);
    card.set_cursor_from_name(Some("pointer"));
    card.upcast()
}

/// A message's text to edit: mentions as `@id` (quoted when they hold a space or slash), files and objects by name,
/// as the person would type them; never the raw `{placeholders}`.
fn editable_text(message: &Message) -> String {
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

fn quote(parent: &Parent) -> gtk::Widget {
    let quote = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["quote"]).build();
    match parent {
        Parent::Message(parent) => {
            quote.append(&gtk::Label::builder().label(&parent.actor_display_name).xalign(0.0).css_classes(["caption-heading"]).build());
            let text = vox_core::talk_api::rich::plain_text(&parent.message, &parent.message_parameters);
            quote.append(&gtk::Label::builder().label(text.replace('\n', " ")).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).lines(2).css_classes(["dim-label"]).build());
        }
        Parent::Deleted { .. } => quote.append(&gtk::Label::builder().label("Message deleted").xalign(0.0).css_classes(["dim-label"]).build()),
    }
    quote.upcast()
}

fn file_card(view: &Rc<ConversationView>, message_id: i64, file: &FileRef) -> gtk::Widget {
    let link = file.link.clone();
    if file.preview_available && (file.is_image() || file.is_video()) {
        let (width, height) = match (file.width, file.height) {
            (Some(width), Some(height)) if width > 0 && height > 0 => {
                let scale = (360.0 / width as f32).min(270.0 / height as f32).min(1.0);
                ((width as f32 * scale) as i32, (height as f32 * scale) as i32)
            }
            _ => (320, 240),
        };
        // A tiny picture still makes a bubble wide enough for its time.
        let (width, height) = (width.max(120), height.max(80));
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).width_request(width).height_request(height).halign(gtk::Align::Start).css_classes(["card"]).tooltip_text(&file.name).build();
        picture.set_overflow(gtk::Overflow::Hidden);
        let client = view.session.client.clone();
        let id = file.id.clone();
        tasks::run(async move { client.file_preview(&id, (width * 2) as u32, (height * 2) as u32).await.ok() }, glib::clone!(
            #[weak]
            picture,
            move |bytes: Option<Vec<u8>>| {
                if let Some(texture) = bytes.and_then(|bytes| util::texture(&bytes)) {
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
        return held;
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

/// A link's preview card, filled in when the server has resolved it: the page's image across the top, its title and
/// its site under it, as other messengers show links.
pub fn fill_preview(view: &Rc<ConversationView>, slot: &gtk::Box, preview: &LinkPreview) {
    while let Some(child) = slot.first_child() {
        slot.remove(&child);
    }
    let card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).css_classes(["link-card"]).halign(gtk::Align::Start).width_request(300).build();
    card.set_overflow(gtk::Overflow::Hidden);
    if let Some(image) = &preview.image_url {
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).build();
        card.append(&sized(&picture, 300, 158));
        let client = view.session.client.clone();
        let image = image.clone();
        // On the server, with the account; elsewhere only where the person lets this computer visit links.
        let elsewhere = client.preview_picture_url(&image).is_none() && view.store.settings().local_link_previews;
        {
            tasks::run(async move { if elsewhere { vox_core::talk_api::pages::picture(&image).await.ok() } else { client.preview_picture(&image).await.ok() } }, glib::clone!(
                #[weak]
                picture,
                move |bytes: Option<Vec<u8>>| match bytes.and_then(|bytes| util::texture(&bytes)) {
                    Some(texture) => picture.set_paintable(Some(&texture)),
                    // No image after all: no empty space for it.
                    None => {
                        if let Some(held) = picture.parent().and_then(|tall| tall.parent()) {
                            held.set_visible(false);
                        }
                    }
                }
            ));
        }
    }
    let text = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(2).css_classes(["link-card-text"]).build();
    text.append(&gtk::Label::builder().label(&preview.title).xalign(0.0).wrap(true).lines(2).max_width_chars(34).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["heading"]).build());
    let site = url::Url::parse(&preview.url).ok().and_then(|url| url.host_str().map(|host| host.trim_start_matches("www.").to_string())).unwrap_or_else(|| preview.url.clone());
    text.append(&gtk::Label::builder().label(&site).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["dim-label", "caption"]).build());
    card.append(&text);
    card.set_tooltip_text(Some(&preview.url));
    let url = preview.url.clone();
    let click = gtk::GestureClick::new();
    click.connect_released(move |_, _, _, _| util::open_uri(&url));
    card.add_controller(click);
    drag_link(&card, &preview.url);
    card.set_cursor_from_name(Some("pointer"));
    slot.append(&card);
    // The card is the whole message: it fills the bubble.
    if slot.has_css_class("link-only") {
        if let Some(bubble) = slot.parent() {
            bubble.add_css_class("media");
        }
    }
}

fn pending_row(view: &Rc<ConversationView>, outgoing: &Outgoing) -> gtk::Widget {
    // One's own bubble on the right, faded until the server has it; its state and actions to its left.
    let row = gtk::Box::builder().spacing(6).margin_start(12).margin_end(12).margin_top(2).halign(gtk::Align::End).build();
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
            let retry = gtk::Button::builder().label("Retry").css_classes(["flat"]).build();
            let discard = gtk::Button::builder().label("Discard").css_classes(["flat"]).build();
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
                OutgoingState::Unconfirmed => "Not confirmed by the server yet",
                OutgoingState::Sending => "Sending",
                _ => "Waiting to send",
            };
            row.append(&gtk::Image::builder().icon_name("document-open-recent-symbolic").tooltip_text(tooltip).css_classes(["dim-label"]).build());
            // An unconfirmed message can be dropped too, rather than wait on an echo that may not come.
            if *state == OutgoingState::Unconfirmed {
                let discard = gtk::Button::builder().label("Discard").css_classes(["flat"]).build();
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
    row.append(&bubble);
    row.upcast()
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

/// The right-click menu (and a long press): react, reply, copy, edit and delete one's own, pin.
fn attach_menu(view: &Rc<ConversationView>, row: &gtk::Box, message: &Message, own: bool) {
    let message = message.clone();
    let open = glib::clone!(
        #[weak]
        view,
        #[weak]
        row,
        move |x: f64, y: f64| {
            let popover = gtk::Popover::builder().has_arrow(true).build();
            let column = gtk::Box::new(gtk::Orientation::Vertical, 4);
            let reactions = gtk::Box::new(gtk::Orientation::Horizontal, 2);
            for emoji in QUICK_REACTIONS {
                let button = gtk::Button::builder().label(emoji).css_classes(["flat"]).build();
                let id = message.id;
                button.connect_clicked(glib::clone!(
                    #[weak]
                    view,
                    #[weak]
                    popover,
                    move |_| {
                        view.send(Command::React { id, emoji: emoji.to_string() });
                        popover.popdown();
                    }
                ));
                reactions.append(&button);
            }
            column.append(&reactions);
            let action = |label: &str| gtk::Button::builder().label(label).css_classes(["flat"]).halign(gtk::Align::Fill).build();
            if message.is_replyable {
                let reply = action("Reply");
                let message = message.clone();
                reply.connect_clicked(glib::clone!(
                    #[weak]
                    view,
                    #[weak]
                    popover,
                    move |_| {
                        view.start_reply(&message);
                        popover.popdown();
                    }
                ));
                column.append(&reply);
            }
            let copy = action("Copy Text");
            let text = vox_core::talk_api::rich::plain_text(&message.message, &message.message_parameters);
            copy.connect_clicked(glib::clone!(
                #[weak]
                popover,
                move |button| {
                    button.clipboard().set_text(&text);
                    popover.popdown();
                }
            ));
            column.append(&copy);
            // Its files saved to this computer, each where the person picks.
            if !message.is_deleted() {
                let files = message.files();
                let several = files.len() > 1;
                for file in files {
                    let save = action(&if several { format!("Save {}…", file.name) } else { "Save As…".to_string() });
                    save.connect_clicked(glib::clone!(
                        #[weak]
                        view,
                        #[weak]
                        popover,
                        move |_| {
                            popover.popdown();
                            crate::viewer::save_as(&view, &file);
                        }
                    ));
                    column.append(&save);
                }
            }
            if own && !message.is_deleted() {
                let edit = action("Edit");
                let (id, original) = (message.id, editable_text(&message));
                edit.connect_clicked(glib::clone!(
                    #[weak]
                    view,
                    #[weak]
                    popover,
                    move |_| {
                        view.start_edit(id, &original);
                        popover.popdown();
                    }
                ));
                column.append(&edit);
                let delete = action("Delete");
                delete.add_css_class("destructive-action");
                let id = message.id;
                delete.connect_clicked(glib::clone!(
                    #[weak]
                    view,
                    #[weak]
                    popover,
                    move |_| {
                        view.send(Command::Delete { id });
                        popover.popdown();
                    }
                ));
                column.append(&delete);
            }
            // Reminders: Talk notifies the account about the message at the time chosen.
            if !message.is_deleted() {
                let now = vox_core::now_seconds();
                let tomorrow_nine = glib::DateTime::now_local()
                    .ok()
                    .and_then(|time| time.add_days(1).ok())
                    .and_then(|time| glib::DateTime::from_local(time.year(), time.month(), time.day_of_month(), 9, 0, 0.0).ok())
                    .map(|time| time.to_unix())
                    .unwrap_or(now + 86_400);
                for (label, at) in [("Remind Me in an Hour", now + 3600), ("Remind Me Tomorrow", tomorrow_nine)] {
                    let remind = action(label);
                    let (client, token, id) = (view.session.client.clone(), view.token.clone(), message.id);
                    remind.connect_clicked(glib::clone!(
                        #[weak]
                        view,
                        #[weak]
                        popover,
                        move |_| {
                            popover.popdown();
                            let (client, token) = (client.clone(), token.clone());
                            tasks::run(async move { client.set_reminder(&token, id, at).await.map(|_| ()) }, glib::clone!(
                                #[weak]
                                view,
                                move |result| match result {
                                    Ok(()) => view.toast("Reminder set"),
                                    Err(error) => view.toast(&error.to_string()),
                                }
                            ));
                        }
                    ));
                    column.append(&remind);
                }
            }
            // Pinning is for moderators (Talk refuses the others).
            if view.is_moderator() && !message.is_deleted() {
                let pinned = message.pin().is_some();
                let pin = action(if pinned { "Unpin" } else { "Pin" });
                let id = message.id;
                pin.connect_clicked(glib::clone!(
                    #[weak]
                    view,
                    #[weak]
                    popover,
                    move |_| {
                        view.send(Command::Pin { id, pinned: !pinned });
                        popover.popdown();
                    }
                ));
                column.append(&pin);
            }
            popover.set_child(Some(&column));
            popover.set_parent(&row);
            popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.connect_closed(|popover| popover.unparent());
            popover.popup();
        }
    );
    let open = Rc::new(open);
    let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).build();
    click.connect_pressed(glib::clone!(
        #[strong]
        open,
        move |_, _, x, y| open(x, y)
    ));
    row.add_controller(click);
    let press = gtk::GestureLongPress::new();
    press.connect_pressed(move |_, x, y| open(x, y));
    row.add_controller(press);
}

#[cfg(test)]
mod tests {
    use super::inline_markdown;

    #[test]
    fn block_markdown_marks_lines() {
        use super::block_markdown;
        assert_eq!(block_markdown("&gt; quoted\n- one\n* two\n# Title"), "<span alpha=\"70%\">▎ quoted</span>\n  • one\n  • two\n<b>Title</b>");
        assert_eq!(block_markdown("```\nlet x = 1;\n```\nafter"), "<tt>let x = 1;</tt>\nafter");
        assert_eq!(block_markdown("plain line"), "plain line");
    }

    #[test]
    fn inline_markdown_marks_pairs_only() {
        assert_eq!(inline_markdown("a **b** c"), "a <b>b</b> c");
        assert_eq!(inline_markdown("*it* and `co*de*`"), "<i>it</i> and <tt>co<i>de</i></tt>");
        assert_eq!(inline_markdown("2 * 3 * 4"), "2 * 3 * 4");
        assert_eq!(inline_markdown("~~gone~~ **open"), "<s>gone</s> **open");
    }
}
