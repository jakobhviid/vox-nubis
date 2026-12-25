//! Setting one's status message (DESIGN.md, "The sidebar's foot"): an emoji and a message of one's own, or one of the
//! server's predefined messages, and when it clears; or clearing it.

use vox_core::talk_api::IntentTicket;
use crate::tasks;
use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;
use vox_core::talk_api::user_status::PredefinedStatus;
use vox_core::i18n::tr;

/// When a message clears, as offered (the core's choices): their titles, translated.
fn clear_titles() -> Vec<&'static str> {
    vox_core::user_status::clear_choices().into_iter().map(|(title, _)| tr(title)).collect()
}

/// The emoji button shows the emoji chosen, or a face when none is (then none is sent, as on the Mac); No Emoji beside
/// it shows while one is chosen.
fn show_emoji(button: &gtk::MenuButton, none: &gtk::Button, chosen: Option<&str>) {
    match chosen {
        // A label as its child rather than its label, which would draw a menu's arrow beside it.
        Some(emoji) => button.set_child(Some(&gtk::Label::new(Some(emoji)))),
        None => button.set_icon_name("face-smile-symbolic"),
    }
    none.set_visible(chosen.is_some());
}

/// The local clock's offset from UTC, in seconds.
fn utc_offset() -> i64 {
    glib::DateTime::now_local().map(|now| now.utc_offset().as_seconds()).unwrap_or(0)
}

pub fn show(window: &Rc<Window>, current_icon: Option<String>, current_message: Option<String>) {
    let Some(session) = window.session() else { return };
    // Translators: the dialog that sets one's status message (an emoji and a few words others see).
    let dialog = adw::Dialog::builder().title(tr("Status Message")).content_width(420).content_height(560).build();
    // The emoji chosen, none unless the message has one: nothing is sent for none.
    let chosen: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(current_icon.filter(|icon| !icon.trim().is_empty())));
    let emoji = gtk::MenuButton::builder().valign(gtk::Align::Center).css_classes(["flat"]).tooltip_text(tr("Choose an Emoji")).build();
    // Translators: beside the status message's emoji, once one is chosen: the message goes without an emoji.
    let no_emoji = gtk::Button::builder().icon_name("edit-clear-symbolic").valign(gtk::Align::Center).css_classes(["flat", "circular"]).tooltip_text(tr("No Emoji")).build();
    show_emoji(&emoji, &no_emoji, chosen.borrow().as_deref());
    let chooser = gtk::EmojiChooser::new();
    emoji.set_popover(Some(&chooser));
    chooser.connect_emoji_picked(glib::clone!(
        #[weak]
        emoji,
        #[weak]
        no_emoji,
        #[strong]
        chosen,
        move |_, picked| {
            *chosen.borrow_mut() = Some(picked.to_string());
            show_emoji(&emoji, &no_emoji, Some(picked));
        }
    ));
    no_emoji.connect_clicked(glib::clone!(
        #[weak]
        emoji,
        #[strong]
        chosen,
        move |none| {
            chosen.borrow_mut().take();
            show_emoji(&emoji, none, None);
            emoji.grab_focus();
        }
    ));
    let message = adw::EntryRow::builder().title(tr("What's your status?")).text(current_message.as_deref().unwrap_or("")).build();
    // Each prefix goes before the ones added earlier: the emoji first, then No Emoji.
    message.add_prefix(&no_emoji);
    message.add_prefix(&emoji);
    let clear = adw::ComboRow::builder().title(tr("Clear After")).model(&gtk::StringList::new(&clear_titles())).build();
    let own = adw::PreferencesGroup::new();
    own.add(&message);
    own.add(&clear);
    // Translators: the heading over the status messages the server suggests (In a meeting, Commuting).
    let predefined_group = adw::PreferencesGroup::builder().title(tr("Suggestions")).build();
    // A predefined message picked, until the text is changed by hand.
    let picked: Rc<RefCell<Option<PredefinedStatus>>> = Rc::new(RefCell::new(None));
    let page = adw::PreferencesPage::new();
    page.add(&own);
    page.add(&predefined_group);

    // Translators: the button that sets the status message.
    let set = gtk::Button::builder().label(tr("Set")).css_classes(["suggested-action"]).build();
    let remove = gtk::Button::builder().label(tr("Clear Message")).build();
    let header = adw::HeaderBar::builder().show_end_title_buttons(false).show_start_title_buttons(false).build();
    let cancel = gtk::Button::builder().label(tr("Cancel")).build();
    header.pack_start(&cancel);
    header.pack_end(&set);
    let bottom = gtk::Box::builder().halign(gtk::Align::Center).margin_top(6).margin_bottom(12).build();
    bottom.append(&remove);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&header);
    view.set_content(Some(&page));
    view.add_bottom_bar(&bottom);
    dialog.set_child(Some(&view));

    message.connect_changed(glib::clone!(
        #[strong]
        picked,
        move |row| {
            if picked.borrow().as_ref().is_some_and(|status| status.message != row.text().as_str()) {
                *picked.borrow_mut() = None;
            }
        }
    ));
    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    let client = session.client.clone();
    set.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        dialog,
        #[weak]
        message,
        #[weak]
        clear,
        #[strong]
        picked,
        #[strong]
        chosen,
        #[strong]
        client,
        move |_| {
            use vox_core::user_status::MessageChange;
            let rule = vox_core::user_status::clear_choices().into_iter().nth(clear.selected() as usize).and_then(|(_, rule)| rule);
            let clear_at = vox_core::user_status::clear_at(rule.as_ref(), vox_core::now_seconds(), utc_offset());
            let icon = chosen.borrow().clone();
            let change = vox_core::user_status::message_change(&message.text(), icon.as_deref(), picked.borrow().as_ref());
            let client = client.clone();
            tasks::run(
                async move {
                    match change {
                        MessageChange::Predefined { id } => client.set_predefined_status_message(&IntentTicket::person(), &id, clear_at).await.map(|_| ()),
                        MessageChange::Clear => client.clear_status_message(&IntentTicket::person()).await,
                        MessageChange::Custom { icon, message } => client.set_custom_status_message(&IntentTicket::person(), icon.as_deref(), &message, clear_at).await.map(|_| ()),
                    }
                },
                glib::clone!(
                    #[weak]
                    window,
                    move |result| match result {
                        Ok(()) => window.refresh_own_status(),
                        Err(error) => window.toast(&vox_core::failure::say(vox_core::failure::Action::SetStatus, &error)),
                    }
                ),
            );
            dialog.close();
        }
    ));
    remove.connect_clicked(glib::clone!(
        #[weak]
        window,
        #[weak]
        dialog,
        #[strong]
        client,
        move |_| {
            let client = client.clone();
            tasks::run(async move { client.clear_status_message(&IntentTicket::person()).await }, glib::clone!(
                #[weak]
                window,
                move |result| match result {
                    Ok(()) => window.refresh_own_status(),
                    Err(error) => window.toast(&vox_core::failure::say(vox_core::failure::Action::ClearStatus, &error)),
                }
            ));
            dialog.close();
        }
    ));
    // The server's suggestions: picking one fills the message and its own clearing time.
    tasks::run(async move { client.predefined_statuses().await.unwrap_or_default() }, glib::clone!(
        #[weak]
        predefined_group,
        #[weak]
        message,
        #[weak]
        emoji,
        #[weak]
        no_emoji,
        #[weak]
        clear,
        #[strong]
        chosen,
        move |statuses: Vec<PredefinedStatus>| {
            for status in statuses {
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(&status.message)).activatable(true).build();
                row.add_prefix(&gtk::Label::new(Some(&status.icon)));
                let at = vox_core::user_status::clear_choice_of(status.clear_at.as_ref());
                if let Some(title) = clear_titles().get(at) {
                    row.set_subtitle(title);
                }
                let picked = picked.clone();
                let chosen = chosen.clone();
                row.connect_activated(glib::clone!(
                    #[weak]
                    message,
                    #[weak]
                    emoji,
                    #[weak]
                    no_emoji,
                    #[weak]
                    clear,
                    move |_| {
                        // The text first: replacing it empties the row on the way, which would forget the pick.
                        message.set_text(&status.message);
                        *picked.borrow_mut() = Some(status.clone());
                        let icon = Some(status.icon.clone()).filter(|icon| !icon.trim().is_empty());
                        show_emoji(&emoji, &no_emoji, icon.as_deref());
                        *chosen.borrow_mut() = icon;
                        clear.set_selected(at as u32);
                    }
                ));
                predefined_group.add(&row);
            }
        }
    ));
    dialog.present(Some(&window.window));
}
