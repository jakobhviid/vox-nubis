//! Setting one's status message (DESIGN.md, "The sidebar's foot"): an emoji and a message of one's own, or one of the
//! server's predefined messages, and when it clears; or clearing it.

use crate::tasks;
use crate::window::Window;
use adw::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;
use vox_core::talk_api::user_status::{ClearAt, PredefinedStatus};
use vox_core::i18n::{fill, tr};

/// When a message clears, as offered: its label and rule (`None` for never).
fn clear_choices() -> Vec<(&'static str, Option<ClearAt>)> {
    vec![
        // Translators: when one's status message clears by itself: never, after a while, or at the end of the day or
        // week.
        (tr("Don't Clear"), None),
        (tr("30 Minutes"), Some(ClearAt::Period { time: 30 * 60 })),
        (tr("1 Hour"), Some(ClearAt::Period { time: 60 * 60 })),
        (tr("4 Hours"), Some(ClearAt::Period { time: 4 * 60 * 60 })),
        (tr("Today"), Some(ClearAt::EndOf { time: "day".into() })),
        (tr("This Week"), Some(ClearAt::EndOf { time: "week".into() })),
    ]
}

/// The local clock's offset from UTC, in seconds.
fn utc_offset() -> i64 {
    glib::DateTime::now_local().map(|now| now.utc_offset().as_seconds()).unwrap_or(0)
}

pub fn show(window: &Rc<Window>, current_icon: Option<String>, current_message: Option<String>) {
    let Some(session) = window.session() else { return };
    // Translators: the dialog that sets one's status message (an emoji and a few words others see).
    let dialog = adw::Dialog::builder().title(tr("Status Message")).content_width(420).content_height(560).build();
    let emoji = gtk::MenuButton::builder().label(current_icon.as_deref().unwrap_or("💬")).valign(gtk::Align::Center).css_classes(["flat"]).tooltip_text(tr("Choose an Emoji")).build();
    let chooser = gtk::EmojiChooser::new();
    emoji.set_popover(Some(&chooser));
    chooser.connect_emoji_picked(glib::clone!(
        #[weak]
        emoji,
        move |_, picked| emoji.set_label(picked)
    ));
    let message = adw::EntryRow::builder().title(tr("What's your status?")).text(current_message.as_deref().unwrap_or("")).build();
    message.add_prefix(&emoji);
    let clear = adw::ComboRow::builder().title(tr("Clear After")).model(&gtk::StringList::new(&clear_choices().iter().map(|(label, _)| *label).collect::<Vec<_>>())).build();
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
        emoji,
        #[weak]
        clear,
        #[strong]
        picked,
        #[strong]
        client,
        move |_| {
            let rule = clear_choices().into_iter().nth(clear.selected() as usize).and_then(|(_, rule)| rule);
            let clear_at = vox_core::user_status::clear_at(rule.as_ref(), vox_core::now_seconds(), utc_offset());
            let (text, icon, predefined) = (message.text().trim().to_string(), emoji.label().map(|label| label.to_string()), picked.borrow().clone());
            let client = client.clone();
            tasks::run(
                async move {
                    match predefined {
                        Some(status) => client.set_predefined_status_message(&status.id, clear_at).await.map(|_| ()),
                        None if text.is_empty() => client.clear_status_message().await,
                        None => client.set_custom_status_message(icon.as_deref(), &text, clear_at).await.map(|_| ()),
                    }
                },
                glib::clone!(
                    #[weak]
                    window,
                    move |result| match result {
                        Ok(()) => window.refresh_own_status(),
                        Err(error) => window.toast(&fill(tr("Cannot set the status message: {error}"), &[("error", &error)])),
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
            tasks::run(async move { client.clear_status_message().await }, glib::clone!(
                #[weak]
                window,
                move |result| match result {
                    Ok(()) => window.refresh_own_status(),
                    Err(error) => window.toast(&fill(tr("Cannot clear the status message: {error}"), &[("error", &error)])),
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
        clear,
        move |statuses: Vec<PredefinedStatus>| {
            for status in statuses {
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(&status.message)).activatable(true).build();
                row.add_prefix(&gtk::Label::new(Some(&status.icon)));
                let at = clear_choices().iter().position(|(_, rule)| *rule == status.clear_at).unwrap_or(0);
                if let Some((label, _)) = clear_choices().get(at) {
                    row.set_subtitle(label);
                }
                let picked = picked.clone();
                row.connect_activated(glib::clone!(
                    #[weak]
                    message,
                    #[weak]
                    emoji,
                    #[weak]
                    clear,
                    move |_| {
                        *picked.borrow_mut() = Some(status.clone());
                        emoji.set_label(&status.icon);
                        message.set_text(&status.message);
                        clear.set_selected(at as u32);
                    }
                ));
                predefined_group.add(&row);
            }
        }
    ));
    dialog.present(Some(&window.window));
}
