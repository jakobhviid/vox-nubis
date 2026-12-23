//! The thread view (Talk's `threads`): a conversation's recent threads, and one thread's messages with a reply field.
//! The timeline shows a thread in place under its first message (DESIGN.md, "Threads"); this is where all of a long
//! one is read, and where the threads are found from the conversation's menu.

use crate::conversation::ConversationView;
use crate::tasks;
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;
use vox_core::talk_api::chat::{Message, SendMessage};
use vox_core::threads::ThreadList;
use vox_core::talk_api::Client;
use vox_core::i18n::{fill, tr, tr_n};

pub fn show(view: &Rc<ConversationView>) {
    show_at(view, None);
}

/// The thread view, opened at one thread (its id and title) when given, the list of threads behind it. The list
/// follows the messages that come into the conversation's timeline while it is open (`vox_core::threads::ThreadList`):
/// a reply's count and the newest activity change without opening it again.
pub fn show_at(conversation: &Rc<ConversationView>, thread: Option<(i64, String)>) {
    let (client, token) = (conversation.session.client.clone(), conversation.token.clone());
    let parent = conversation.widget().root().map(|root| root.upcast::<gtk::Widget>());
    // Translators: the title of the dialog listing a conversation's threads (replies gathered under a first message).
    let dialog = adw::Dialog::builder().title(tr("Threads")).content_width(480).content_height(600).build();
    let navigation = adw::NavigationView::new();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).valign(gtk::Align::Start).build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).build()));
    navigation.push(&adw::NavigationPage::new(&view, tr("Threads")));
    dialog.set_child(Some(&navigation));
    dialog.present(parent.as_ref());

    let state = Rc::new((client, token, navigation));
    if let Some((id, title)) = thread {
        open_thread(&state, id, &title);
    }
    // The threads as last fetched, then as the timeline's messages change them; `None` until the server answers.
    let threads: Rc<RefCell<Option<ThreadList>>> = Rc::new(RefCell::new(None));
    let (client, token) = (state.0.clone(), state.1.clone());
    tasks::run(async move { client.recent_threads(&token, 50).await }, glib::clone!(
        #[weak]
        list,
        #[strong]
        state,
        #[strong]
        threads,
        move |result| {
            match result {
                Ok(infos) => {
                    let mut known = ThreadList::default();
                    known.apply_infos(infos);
                    threads.replace(Some(known));
                    fill_list(&list, &state, threads.borrow().as_ref());
                }
                Err(error) => list.append(&adw::ActionRow::builder().title(glib::markup_escape_text(&vox_core::failure::say(vox_core::failure::Action::ShowThread, &error))).build()),
            }
        }
    ));
    let (weak_list, weak_state) = (list.downgrade(), Rc::downgrade(&state));
    conversation.watch_threads(Box::new(move |messages: &[Message]| {
        let (Some(list), Some(state)) = (weak_list.upgrade(), weak_state.upgrade()) else { return false };
        let changed = match threads.borrow_mut().as_mut() {
            // Oldest first, so the newest message of a thread has the last word on its count.
            // Every message is applied: a later one may change another thread.
            Some(known) => messages.iter().filter(|message| known.apply_message(message).is_some()).count() > 0,
            None => false,
        };
        if changed {
            fill_list(&list, &state, threads.borrow().as_ref());
        }
        true
    }));
}

/// The list's rows, newest activity first, made again from what is known of the threads.
fn fill_list(list: &gtk::ListBox, state: &State, threads: Option<&ThreadList>) {
    let Some(threads) = threads else { return };
    list.remove_all();
    let ordered = threads.ordered();
    if ordered.is_empty() {
        list.append(&adw::ActionRow::builder().title(tr("No threads yet")).build());
    }
    for info in ordered {
        let thread = &info.thread;
        // Translators: under a thread's title in the list of threads, before the time of its last reply.
        let replies = fill(tr_n("{count} reply", "{count} replies", thread.num_replies as u64), &[("count", &thread.num_replies)]);
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&thread.title))
            .subtitle(format!("{replies} · {}", crate::util::short_time(thread.last_activity)))
            .activatable(true)
            .build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        let (id, title) = (thread.id, thread.title.clone());
        row.connect_activated(glib::clone!(
            #[strong]
            state,
            move |_| open_thread(&state, id, &title)
        ));
        list.append(&row);
    }
}

type State = Rc<(Client, String, adw::NavigationView)>;

fn open_thread(state: &State, thread_id: i64, title: &str) {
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
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&column));
    state.2.push(&adw::NavigationPage::new(&view, title));
    load_thread(state, thread_id, &messages);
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
            let message = SendMessage { message: text, thread_id: Some(thread_id), reference_id: Some(vox_core::new_reference_id()), ..Default::default() };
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
