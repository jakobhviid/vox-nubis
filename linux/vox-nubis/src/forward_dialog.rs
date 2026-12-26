//! Forward… from a message's menu (DESIGN.md, "Message actions"): a dialog choosing the conversations to forward it
//! to, one or several, with an optional note. The conversations are searched by name as one types and ranked as Go
//! To ranks them (`vox_core::forward::targets`), each a row with a check box; what is chosen stays chosen while the
//! search changes. Forward, in the header bar, is dim until one is chosen and says how many; it forwards to each in
//! turn, the note first, and closes the dialog; one toast says where it went and what failed (`Window::forward_to`).
//! A file its owner did not let be shared on is said under the preview as the dialog opens (the core's withheld
//! words); when nothing else would go, Forward stays dim.

use crate::conversation::ConversationView;
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;
use vox_core::forward::Forwarded;
use vox_core::i18n::{fill, tr, tr_n};

pub fn show(view: &Rc<ConversationView>, author: &str, forwarded: Forwarded) {
    let Some(window) = view.window() else { return };
    let account = view.account().clone();
    let dialog = adw::Dialog::builder().title(tr("Forward Message")).content_width(420).content_height(600).build();
    let cancel = gtk::Button::with_label(tr("Cancel"));
    // Translators: the button that forwards a message to the conversations chosen.
    let send = gtk::Button::builder().label(tr("Forward")).css_classes(["suggested-action"]).sensitive(false).build();
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    header.pack_start(&cancel);
    header.pack_end(&send);
    // What goes: its text, else its files' names.
    let preview_text = forwarded.text.clone().unwrap_or_else(|| forwarded.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>().join(", "));
    let preview = gtk::Label::builder().label(&preview_text).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).justify(gtk::Justification::Center).css_classes(["dim-label"]).visible(!preview_text.is_empty()).build();
    // The files that will not go, said now rather than after Forward; with nothing else to send, Forward stays dim.
    let sends = !forwarded.is_empty();
    let withheld = forwarded.withheld_words();
    let withheld_label = gtk::Label::builder().label(withheld.as_deref().unwrap_or_default()).wrap(true).justify(gtk::Justification::Center).css_classes(["warning"]).visible(withheld.is_some()).build();
    if let Some(words) = &withheld {
        dialog.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Description(words)]);
    }
    let search = gtk::SearchEntry::builder().placeholder_text(tr("Search conversations")).hexpand(true).build();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).valign(gtk::Align::Start).build();
    list.update_property(&[gtk::accessible::Property::Label(tr("Conversations"))]);
    let empty = adw::StatusPage::builder().icon_name("system-search-symbolic").title(tr("No Conversations Found")).css_classes(["compact"]).vexpand(true).visible(false).build();
    let scrolled_column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_start(12).margin_end(12).margin_top(2).margin_bottom(6).build();
    scrolled_column.append(&list);
    scrolled_column.append(&empty);
    let scrolled = gtk::ScrolledWindow::builder().child(&scrolled_column).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
    // Translators: the field for a note sent with a forwarded message, before it; it may stay empty.
    let note = adw::EntryRow::builder().title(tr("Note (Optional)")).build();
    let note_list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).margin_start(12).margin_end(12).margin_bottom(12).build();
    note_list.append(&note);
    let top = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(12).margin_end(12).margin_top(6).margin_bottom(6).build();
    top.append(&preview);
    top.append(&withheld_label);
    top.append(&search);
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&top);
    column.append(&scrolled);
    column.append(&note_list);
    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.set_content(Some(&column));
    dialog.set_child(Some(&content));

    // The conversations chosen, by token and name, in the order chosen.
    let chosen: Rc<RefCell<Vec<(String, String)>>> = Rc::default();
    let chosen_changed = Rc::new(glib::clone!(
        #[weak]
        send,
        #[strong]
        chosen,
        move || {
            let count = chosen.borrow().len();
            send.set_sensitive(sends && count > 0);
            let label = if count > 1 {
                // Translators: the Forward button once several conversations are chosen: {count} of them.
                fill(tr_n("Forward to {count}", "Forward to {count}", count as u64), &[("count", &count)])
            } else {
                tr("Forward").to_string()
            };
            send.set_label(&label);
        }
    ));

    let from = view.token.clone();
    let fill_list = Rc::new(glib::clone!(
        #[weak]
        list,
        #[weak]
        empty,
        #[strong]
        window,
        #[strong]
        chosen,
        #[strong]
        chosen_changed,
        #[strong]
        account,
        move |filter: &str| {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            // The message's account's conversations: Talk forwards within one server.
            let conversations: Vec<_> = account.list().all().cloned().collect();
            let key = account.session().map(|session| session.account.key()).unwrap_or_default();
            let targets = vox_core::forward::targets(&conversations, &from, filter, &window.palette.learned(), &key);
            list.set_visible(!targets.is_empty());
            empty.set_visible(targets.is_empty());
            for conversation in targets {
                let token = conversation.token.clone();
                let check = gtk::CheckButton::builder().valign(gtk::Align::Center).active(chosen.borrow().iter().any(|(known, _)| *known == token)).build();
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(&conversation.display_name)).activatable_widget(&check).build();
                let avatar = adw::Avatar::new(32, Some(&conversation.display_name), true);
                window.load_conversation_avatar(conversation, &avatar);
                // add_prefix puts each widget first, so the check box, added last, is leftmost.
                row.add_prefix(&avatar);
                row.add_prefix(&check);
                let name = conversation.display_name.clone();
                check.connect_toggled(glib::clone!(
                    #[strong]
                    chosen,
                    #[strong]
                    chosen_changed,
                    move |check| {
                        {
                            let mut chosen = chosen.borrow_mut();
                            chosen.retain(|(known, _)| *known != token);
                            if check.is_active() {
                                chosen.push((token.clone(), name.clone()));
                            }
                        }
                        chosen_changed();
                    }
                ));
                list.append(&row);
            }
        }
    ));
    fill_list("");
    search.connect_search_changed(glib::clone!(
        #[strong]
        fill_list,
        move |entry| fill_list(&entry.text())
    ));
    // Escape in the search closes the dialog, as it would anywhere else in it.
    search.connect_stop_search(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    // Enter checks the first match, or unchecks it; Down goes into the list.
    search.connect_activate(glib::clone!(
        #[weak]
        list,
        move |_| {
            if let Some(row) = list.row_at_index(0) {
                row.activate();
            }
        }
    ));
    let keys = gtk::EventControllerKey::new();
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        list,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, key, _, _| {
            if key == gtk::gdk::Key::Down {
                if let Some(row) = list.row_at_index(0) {
                    row.grab_focus();
                    return glib::Propagation::Stop;
                }
            }
            glib::Propagation::Proceed
        }
    ));
    search.add_controller(keys);

    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    let author = author.to_string();
    let forward = Rc::new(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        note,
        #[strong]
        window,
        #[strong]
        chosen,
        #[strong]
        account,
        move || {
            let targets = chosen.borrow().clone();
            if targets.is_empty() || forwarded.is_empty() {
                return;
            }
            window.forward_to(&account, &targets, &author, forwarded.clone(), &note.text());
            dialog.close();
        }
    ));
    send.connect_clicked(glib::clone!(
        #[strong]
        forward,
        move |_| forward()
    ));
    // Enter in the note forwards, once a conversation is chosen.
    note.connect_entry_activated(move |_| forward());
    dialog.present(view.widget().root().as_ref());
    search.grab_focus();
}
