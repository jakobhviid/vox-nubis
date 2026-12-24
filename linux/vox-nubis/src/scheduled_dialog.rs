//! Scheduled Messages, from the conversation's menu (DESIGN.md, "The conversation"): the messages this account
//! scheduled here, each opening a page to change its text and when it is sent, with Cancel beside it. Talk sends a
//! scheduled message itself at its time (`talk_api::scheduled`); until then it is the account's alone.

use crate::conversation::ConversationView;
use crate::{tasks, util};
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use vox_core::talk_api::scheduled::{ScheduledChange, ScheduledMessage};
use vox_core::i18n::{fill, tr};

pub fn show(view: &Rc<ConversationView>) {
    // Translators: the dialog listing messages set to be sent later.
    let dialog = adw::Dialog::builder().title(tr("Scheduled Messages")).content_width(440).content_height(480).build();
    let navigation = adw::NavigationView::new();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).valign(gtk::Align::Start).build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).build()));
    navigation.push(&adw::NavigationPage::new(&toolbar, tr("Scheduled Messages")));
    dialog.set_child(Some(&navigation));
    dialog.present(view.widget().root().as_ref());
    load(view, &list, &navigation);
}

/// Fills the list from the server, again after a change.
fn load(view: &Rc<ConversationView>, list: &gtk::ListBox, navigation: &adw::NavigationView) {
    let (client, token) = (view.session.client.clone(), view.token.clone());
    tasks::run(async move { client.scheduled_messages(&token).await }, glib::clone!(
        #[weak]
        view,
        #[weak]
        list,
        #[weak]
        navigation,
        move |result| {
            while let Some(child) = list.first_child() {
                list.remove(&child);
            }
            let mut messages = match result {
                Ok(messages) => messages,
                Err(error) => {
                    list.append(&adw::ActionRow::builder().title(glib::markup_escape_text(&vox_core::failure::say(vox_core::failure::Action::ShowScheduled, &error))).build());
                    return;
                }
            };
            if messages.is_empty() {
                list.append(&adw::ActionRow::builder().title(tr("Nothing scheduled")).build());
            }
            messages.sort_by_key(|message| message.send_at);
            for message in messages {
                list.append(&row(&view, &list, &navigation, message));
            }
        }
    ));
}

fn row(view: &Rc<ConversationView>, list: &gtk::ListBox, navigation: &adw::NavigationView, message: ScheduledMessage) -> adw::ActionRow {
    let when = util::date_and_time(message.send_at);
    // Translators: under a scheduled message the server failed to send: {when} is the date and time it was due.
    let subtitle = if message.failed() { fill(tr("{when} · Not sent"), &[("when", &when)]) } else { when };
    let title = message.message.split_whitespace().collect::<Vec<_>>().join(" ");
    let row = adw::ActionRow::builder().title(glib::markup_escape_text(&title)).title_lines(2).subtitle(subtitle).activatable(true).build();
    // Translators: the button that deletes a scheduled message, so it is never sent.
    let cancel = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text(tr("Cancel Message")).valign(gtk::Align::Center).css_classes(["flat"]).build();
    let id = message.id.clone();
    cancel.connect_clicked(glib::clone!(
        #[weak]
        view,
        #[weak]
        row,
        #[weak]
        list,
        #[weak]
        navigation,
        move |_| {
            row.set_visible(false);
            let (client, token, id) = (view.session.client.clone(), view.token.clone(), id.clone());
            tasks::run(async move { client.delete_scheduled_message(&token, &id).await }, glib::clone!(
                #[weak]
                view,
                #[weak]
                row,
                #[weak]
                list,
                #[weak]
                navigation,
                move |result| match result {
                    // The list again from the server, so the last one cancelled leaves "Nothing scheduled".
                    Ok(_) => load(&view, &list, &navigation),
                    Err(error) => {
                        row.set_visible(true);
                        view.toast(&vox_core::failure::say(vox_core::failure::Action::ChangeScheduled, &error));
                    }
                }
            ));
        }
    ));
    row.add_suffix(&cancel);
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    row.connect_activated(glib::clone!(
        #[weak]
        view,
        #[weak]
        list,
        #[weak]
        navigation,
        move |_| edit(&view, &list, &navigation, &message)
    ));
    row
}

/// The page that changes a scheduled message: its text, and when it is sent (a date and a time of day, in the
/// desktop's clock format). Nothing changes until Save, which Talk takes as the whole message again
/// (`ScheduledChange`), keeping what it replies to.
fn edit(view: &Rc<ConversationView>, list: &gtk::ListBox, navigation: &adw::NavigationView, message: &ScheduledMessage) {
    let text = crate::spelling::message_view(8);
    text.buffer().set_text(&message.message);
    // Spelling checked as in the composer, where the system has libspelling (Check Spelling in Preferences); the
    // checker lives as long as the text view.
    if let Some(spelling) = view.window().and_then(|window| crate::spelling::attach_kept(&window, &text, false)) {
        text.connect_destroy(move |_| {
            let _ = &spelling;
        });
    }
    // Translators: what a screen reader says for the text field of a scheduled message.
    text.update_property(&[gtk::accessible::Property::Label(tr("Message"))]);
    let frame = gtk::ScrolledWindow::builder().child(&text).min_content_height(96).max_content_height(240).propagate_natural_height(true).hscrollbar_policy(gtk::PolicyType::Never).css_classes(["card"]).build();
    let picker = TimePicker::new(message.send_at);
    // Translators: the heading over the date and time a scheduled message goes.
    let when = adw::PreferencesGroup::builder().title(tr("Send At")).build();
    when.add(&picker.widget);
    let save = gtk::Button::builder().label(tr("Save")).css_classes(["suggested-action"]).build();
    let header = adw::HeaderBar::new();
    header.pack_end(&save);
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).build();
    column.append(&frame);
    column.append(&when);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&gtk::ScrolledWindow::builder().child(&column).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build()));
    let page = adw::NavigationPage::new(&toolbar, tr("Edit Scheduled Message"));
    navigation.push(&page);
    text.grab_focus();
    let (id, silent, thread_title) = (message.id.clone(), message.silent, message.thread_title.clone());
    let picker = Rc::new(picker);
    save.connect_clicked(glib::clone!(
        #[weak]
        view,
        #[weak]
        list,
        #[weak]
        navigation,
        #[weak]
        text,
        #[strong]
        picker,
        move |save| {
            let buffer = text.buffer();
            let message = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).trim().to_string();
            if message.is_empty() {
                // Translators: Cancel names the Cancel Message button.
                return view.toast(tr("A scheduled message needs text; Cancel it to send nothing"));
            }
            let Some(send_at) = picker.chosen() else { return };
            if let Some(why) = vox_core::send_later::refusal(send_at, vox_core::now_seconds()) {
                return view.toast(why);
            }
            save.set_sensitive(false);
            let change = ScheduledChange { message, send_at, silent, thread_title: thread_title.clone() };
            let (client, token, id) = (view.session.client.clone(), view.token.clone(), id.clone());
            tasks::run(async move { client.edit_scheduled_message(&token, &id, &change).await }, glib::clone!(
                #[weak]
                view,
                #[weak]
                list,
                #[weak]
                navigation,
                #[weak]
                save,
                move |result| match result {
                    Ok(changed) => {
                        // Translators: a toast: {when} is a date with its time of day.
                        view.toast(&fill(tr("Scheduled for {when}"), &[("when", &util::date_and_time(changed.send_at))]));
                        navigation.pop();
                        load(&view, &list, &navigation);
                    }
                    // The page stays, with what was typed.
                    Err(error) => {
                        save.set_sensitive(true);
                        view.toast(&vox_core::failure::say(vox_core::failure::Action::ChangeScheduled, &error));
                    }
                }
            ));
        }
    ));
}

/// A date and a time of day: a row showing them, opening the date and time picker (`time_picker`).
struct TimePicker {
    widget: adw::ActionRow,
    picker: crate::time_picker::TimePicker,
}

impl TimePicker {
    fn new(at: i64) -> Self {
        let picker = crate::time_picker::TimePicker::new();
        picker.set(at);
        let popover = gtk::Popover::builder().child(picker.widget()).build();
        let choose = crate::time_picker::button(&popover, tr("Choose Date and Time"));
        let widget = adw::ActionRow::builder().title(util::date_and_time(at)).activatable_widget(&choose).build();
        widget.add_suffix(&choose);
        // The row says what is chosen as it changes.
        let shown = widget.downgrade();
        picker.connect_changed(move |at| {
            if let Some(shown) = shown.upgrade() {
                shown.set_title(&util::date_and_time(at));
            }
        });
        Self { widget, picker }
    }

    fn chosen(&self) -> Option<i64> {
        self.picker.chosen()
    }
}
