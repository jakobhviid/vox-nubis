//! Search across all conversations (Ctrl+Shift+F; DESIGN.md, "Search"): Talk's message search with no conversation
//! given, its hits under their conversation's name; choosing one opens the conversation at that message.

use crate::tasks;
use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use std::time::Duration;
use vox_core::talk_api::search::{MessageSearch, SearchHit};
use vox_core::i18n::tr;

/// Shows the search, its entry focused, with a term to begin with (the conversation list's filter) or none.
pub fn show(window: &Rc<Window>, term: &str) {
    let Some(session) = window.session() else { return };
    let dialog = adw::Dialog::builder().title(tr("Search All Conversations")).content_width(560).content_height(620).build();
    let entry = gtk::SearchEntry::builder().placeholder_text(tr("Search messages in every conversation")).search_delay(300).hexpand(true).build();
    let results = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).valign(gtk::Align::Start).build();
    // Translators: the empty page of the search across all conversations, before anything is typed.
    let status = adw::StatusPage::builder().icon_name("system-search-symbolic").title(tr("Search Messages")).description(tr("Type at least two letters.")).vexpand(true).build();
    let stack = gtk::Stack::new();
    stack.add_named(&status, Some("status"));
    stack.add_named(&gtk::ScrolledWindow::builder().child(&adw::Clamp::builder().child(&results).margin_top(12).margin_bottom(12).margin_start(12).margin_end(12).build()).vexpand(true).build(), Some("results"));
    let header = adw::HeaderBar::new();
    header.set_title_widget(Some(&entry));
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&stack));
    dialog.set_child(Some(&view));

    // Each search has a number: an answer to one replaced since is dropped.
    let generation = Rc::new(std::cell::Cell::new(0u64));
    entry.connect_search_changed(glib::clone!(
        #[weak]
        window,
        #[weak]
        results,
        #[weak]
        stack,
        #[weak]
        status,
        #[weak]
        dialog,
        move |entry| {
            let term = entry.text().trim().to_string();
            generation.set(generation.get() + 1);
            let mine = generation.get();
            while let Some(child) = results.first_child() {
                results.remove(&child);
            }
            if term.chars().count() < 2 {
                status.set_title(tr("Search Messages"));
                status.set_description(Some(tr("Type at least two letters.")));
                stack.set_visible_child_name("status");
                return;
            }
            let client = session.client.clone();
            let generation = generation.clone();
            tasks::run(
                async move {
                    let mut query = MessageSearch::new(&term);
                    query.limit = 50;
                    client.search_messages(&query).await
                },
                glib::clone!(
                    #[weak]
                    window,
                    #[weak]
                    results,
                    #[weak]
                    stack,
                    #[weak]
                    status,
                    #[weak]
                    dialog,
                    move |result| {
                        if generation.get() != mine {
                            return;
                        }
                        let hits = result.map(|page| page.hits).unwrap_or_default();
                        if hits.is_empty() {
                            status.set_title(tr("No Messages Found"));
                            status.set_description(Some(tr("Try other words.")));
                            stack.set_visible_child_name("status");
                            return;
                        }
                        let names: std::collections::HashMap<String, String> = window.conversations().into_iter().map(|conversation| (conversation.token, conversation.display_name)).collect();
                        for hit in hits {
                            results.append(&hit_row(&window, &dialog, &names, hit));
                        }
                        stack.set_visible_child_name("results");
                    }
                ),
            );
        }
    ));
    dialog.present(Some(&window.window));
    entry.set_text(term);
    entry.grab_focus();
    // Focusing selects the term; the cursor goes to its end, to add to it.
    entry.set_position(-1);
}

/// A hit: its conversation's name, the author and when, and the text around the match.
fn hit_row(window: &Rc<Window>, dialog: &adw::Dialog, names: &std::collections::HashMap<String, String>, hit: SearchHit) -> adw::ActionRow {
    let conversation = names.get(&hit.token).cloned().unwrap_or_else(|| hit.title.clone());
    // The server's title is "Alice in Conversation": the conversation is the row's title already.
    let author = hit.title.strip_suffix(&format!(" in {conversation}")).unwrap_or(&hit.title).to_string();
    let row = adw::ActionRow::builder()
        .title(glib::markup_escape_text(&conversation))
        .subtitle(glib::markup_escape_text(&format!("{author} · {} · {}", crate::util::short_time(hit.timestamp), hit.excerpt.replace('\n', " "))))
        .subtitle_lines(2)
        .activatable(true)
        .build();
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row.connect_activated(glib::clone!(
        #[weak]
        window,
        #[weak]
        dialog,
        move |_| {
            dialog.close();
            open_at(&window, &hit);
        }
    ));
    row
}

/// Opens the hit's conversation and goes to the hit: once the view is there, it scrolls to the hit, or loads the
/// messages around it when it is older than those loaded (`ConversationView::reveal_message`). Only a server that
/// cannot load around a message has it open in the browser.
fn open_at(window: &Rc<Window>, hit: &SearchHit) {
    window.open_conversation(&hit.token);
    let (window, token, id, url) = (window.clone(), hit.token.clone(), hit.message_id, hit.resource_url.clone());
    let tries = std::cell::Cell::new(0);
    glib::timeout_add_local(Duration::from_millis(100), move || {
        if let Some(view) = window.open_view().filter(|view| view.token == token) {
            if !view.reveal_message(id, Some(url.clone())) {
                // Translators: a toast after choosing a search's hit in a message the window has not loaded; Talk's
                // web app opens on it.
                window.toast(tr("That message is older than those loaded: it opens in the browser"));
                crate::util::open_uri(&url);
            }
            return glib::ControlFlow::Break;
        }
        tries.set(tries.get() + 1);
        if tries.get() >= 60 {
            return glib::ControlFlow::Break;
        }
        glib::ControlFlow::Continue
    });
}
