//! Writing to someone without a one-to-one, from Go To (docs/palette.md, "Actions on a picked row"; the maintainer's
//! decision): an empty composer for them where a conversation would be. Nothing is made on the server until the first
//! message is sent: then the one-to-one is made (or found, as Talk answers the one there is), opened, and the message
//! sent in it.

use crate::tasks;
use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use vox_core::conversation::Command;
use vox_core::i18n::{fill, tr};
use vox_core::people::{self, Plan};

/// The composer for `user` on `account` (a Go To entry's account, `vox_core::palette::Target`), the first account's
/// where that one is not signed in.
pub fn show(window: &Rc<Window>, account: &str, user: &str, name: &str) {
    let drivers = window.drivers();
    let Some(driver) = drivers.iter().find(|driver| driver.session().is_some_and(|session| session.account.key() == account)).or(drivers.first()).cloned() else { return };
    let Some(session) = driver.session() else { return };
    let header = adw::HeaderBar::builder().title_widget(&adw::WindowTitle::new(name, "")).build();
    let avatar = adw::Avatar::new(96, Some(name), true);
    let page = adw::StatusPage::builder()
        .title(name)
        // Translators: the empty page for writing to someone with no conversation yet, opened from Go To. {name} is
        // the person.
        .description(fill(tr("Your first message starts a conversation with {name}."), &[("name", &name)]))
        .child(&avatar)
        .vexpand(true)
        .build();
    // Translators: the placeholder of the message field, on the page for writing to someone new.
    let entry = gtk::Entry::builder().placeholder_text(tr("Message")).hexpand(true).build();
    entry.update_property(&[gtk::accessible::Property::Label(&fill(tr("Message to {name}"), &[("name", &name)]))]);
    let send = gtk::Button::builder().icon_name("vox-send-symbolic").tooltip_text(tr("Send")).css_classes(["circular", "suggested-action"]).sensitive(false).build();
    let bar = gtk::Box::builder().spacing(6).margin_start(12).margin_end(12).margin_top(6).margin_bottom(12).build();
    bar.append(&entry);
    bar.append(&send);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    view.add_bottom_bar(&bar);
    entry.connect_changed(glib::clone!(
        #[weak]
        send,
        move |entry| send.set_sensitive(!entry.text().trim().is_empty())
    ));
    let title = name.to_string();
    let (user, name) = (user.to_string(), name.to_string());
    let start = Rc::new(glib::clone!(
        #[weak]
        window,
        #[weak]
        entry,
        #[weak]
        send,
        move || {
            let text = entry.text().trim().to_string();
            if text.is_empty() || !entry.is_sensitive() {
                return;
            }
            entry.set_sensitive(false);
            send.set_sensitive(false);
            let client = session.client.clone();
            let plan = Plan::OneToOne { user_id: user.clone() };
            let name = name.clone();
            let driver = driver.clone();
            tasks::run(async move { people::start(&client, &plan, "").await }, glib::clone!(
                #[weak]
                window,
                #[weak]
                entry,
                #[weak]
                send,
                move |result| match result {
                    Ok(started) => {
                        window.show_conversation_in(&driver, started.conversation);
                        if let Some(view) = window.open_view() {
                            view.send(Command::SendText { text, reply_to: None, reply_from: None });
                        }
                    }
                    Err(error) => {
                        entry.set_sensitive(true);
                        send.set_sensitive(true);
                        // Translators: starting a conversation from Go To failed. {name} is the person, {why} why, in words.
                        window.toast(&fill(tr("Cannot start a conversation with {name}: {why}."), &[("name", &name), ("why", &vox_core::failure::why(vox_core::failure::Action::StartConversation, &error))]));
                    }
                }
            ));
        }
    ));
    entry.connect_activate(glib::clone!(
        #[strong]
        start,
        move |_| start()
    ));
    send.connect_clicked(move |_| start());
    window.show_page(&title, &view);
    entry.grab_focus();
}
