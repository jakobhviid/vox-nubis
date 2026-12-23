//! Forward… from a message's menu (DESIGN.md, "Message actions"): a dialog choosing the conversation to forward it
//! to, searched by name as one types and ranked as Go To ranks it (`vox_core::forward::targets`). Choosing one forwards at once and closes the
//! dialog; a toast says where it went (`Window::forward`).

use crate::conversation::ConversationView;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use vox_core::forward::Forwarded;
use vox_core::i18n::tr;

pub fn show(view: &Rc<ConversationView>, author: &str, forwarded: Forwarded) {
    let Some(window) = view.window() else { return };
    let dialog = adw::Dialog::builder().title(tr("Forward Message")).content_width(400).content_height(520).build();
    let search = gtk::SearchEntry::builder().placeholder_text(tr("Search conversations")).hexpand(true).build();
    let header = adw::HeaderBar::new();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).valign(gtk::Align::Start).build();
    list.update_property(&[gtk::accessible::Property::Label(tr("Conversations"))]);
    let empty = adw::StatusPage::builder().icon_name("system-search-symbolic").title(tr("No Conversations Found")).css_classes(["compact"]).vexpand(true).visible(false).build();
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(12).margin_end(12).margin_top(6).margin_bottom(12).build();
    column.append(&search);
    column.append(&list);
    column.append(&empty);
    let content = adw::ToolbarView::new();
    content.add_top_bar(&header);
    content.set_content(Some(&gtk::ScrolledWindow::builder().child(&column).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build()));
    dialog.set_child(Some(&content));

    let from = view.token.clone();
    let author = author.to_string();
    let fill = glib::clone!(
        #[weak]
        list,
        #[weak]
        empty,
        #[weak]
        dialog,
        #[strong]
        window,
        #[strong]
        forwarded,
        #[strong]
        author,
        move |filter: &str| {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            let conversations = window.conversations();
            let account = window.session().map(|session| session.account.key()).unwrap_or_default();
            let targets = vox_core::forward::targets(&conversations, &from, filter, &window.palette.learned(), &account);
            list.set_visible(!targets.is_empty());
            empty.set_visible(targets.is_empty());
            for conversation in targets {
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(&conversation.display_name)).activatable(true).build();
                let avatar = adw::Avatar::new(32, Some(&conversation.display_name), true);
                window.load_conversation_avatar(conversation, &avatar);
                row.add_prefix(&avatar);
                let token = conversation.token.clone();
                row.connect_activated(glib::clone!(
                    #[weak]
                    dialog,
                    #[strong]
                    window,
                    #[strong]
                    forwarded,
                    #[strong]
                    author,
                    move |_| {
                        window.forward(&token, &author, forwarded.clone());
                        dialog.close();
                    }
                ));
                list.append(&row);
            }
        }
    );
    fill("");
    let fill = Rc::new(fill);
    search.connect_search_changed(glib::clone!(
        #[strong]
        fill,
        move |entry| fill(&entry.text())
    ));
    // Escape in the search closes the dialog, as it would anywhere else in it.
    search.connect_stop_search(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    // Enter forwards to the first match; Down goes into the list.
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
    dialog.present(view.widget().root().as_ref());
    search.grab_focus();
}
