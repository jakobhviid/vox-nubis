//! Scheduled Messages, from the conversation's menu (DESIGN.md, "The conversation"): the messages this account
//! scheduled here, each opening a page to change its text and when it is sent, with Cancel beside it. Talk sends a
//! scheduled message itself at its time (`talk_api::scheduled`); until then it is the account's alone.

use crate::conversation::ConversationView;
use crate::{tasks, util};
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use vox_core::talk_api::scheduled::{ScheduledChange, ScheduledMessage};

pub fn show(view: &Rc<ConversationView>) {
    let dialog = adw::Dialog::builder().title("Scheduled Messages").content_width(440).content_height(480).build();
    let navigation = adw::NavigationView::new();
    let list = gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::None).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).valign(gtk::Align::Start).build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).build()));
    navigation.push(&adw::NavigationPage::new(&toolbar, "Scheduled Messages"));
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
                    list.append(&adw::ActionRow::builder().title(glib::markup_escape_text(&error.to_string())).build());
                    return;
                }
            };
            if messages.is_empty() {
                list.append(&adw::ActionRow::builder().title("Nothing scheduled").build());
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
    let subtitle = if message.failed() { format!("{when} · Not sent") } else { when };
    let title = message.message.split_whitespace().collect::<Vec<_>>().join(" ");
    let row = adw::ActionRow::builder().title(glib::markup_escape_text(&title)).title_lines(2).subtitle(subtitle).activatable(true).build();
    let cancel = gtk::Button::builder().icon_name("user-trash-symbolic").tooltip_text("Cancel Message").valign(gtk::Align::Center).css_classes(["flat"]).build();
    let id = message.id.clone();
    cancel.connect_clicked(glib::clone!(
        #[weak]
        view,
        #[weak]
        row,
        move |_| {
            row.set_visible(false);
            let (client, token, id) = (view.session.client.clone(), view.token.clone(), id.clone());
            tasks::run(async move { client.delete_scheduled_message(&token, &id).await }, glib::clone!(
                #[weak]
                view,
                #[weak]
                row,
                move |result| {
                    if let Err(error) = result {
                        row.set_visible(true);
                        view.toast(&error.to_string());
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
    let text = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).top_margin(8).bottom_margin(8).left_margin(8).right_margin(8).build();
    text.buffer().set_text(&message.message);
    text.update_property(&[gtk::accessible::Property::Label("Message")]);
    let frame = gtk::ScrolledWindow::builder().child(&text).min_content_height(96).max_content_height(240).propagate_natural_height(true).hscrollbar_policy(gtk::PolicyType::Never).css_classes(["card"]).build();
    let picker = TimePicker::new(message.send_at);
    let when = adw::PreferencesGroup::builder().title("Send At").build();
    when.add(&picker.widget);
    let save = gtk::Button::builder().label("Save").css_classes(["suggested-action"]).build();
    let header = adw::HeaderBar::new();
    header.pack_end(&save);
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(18).margin_start(12).margin_end(12).margin_top(12).margin_bottom(12).build();
    column.append(&frame);
    column.append(&when);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&gtk::ScrolledWindow::builder().child(&column).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build()));
    let page = adw::NavigationPage::new(&toolbar, "Edit Scheduled Message");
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
                return view.toast("A scheduled message needs text; Cancel it to send nothing");
            }
            let Some(send_at) = picker.chosen().filter(|at| *at > vox_core::now_seconds()) else {
                return view.toast("Choose a time still to come");
            };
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
                        view.toast(&format!("Scheduled for {}", util::date_and_time(changed.send_at)));
                        navigation.pop();
                        load(&view, &list, &navigation);
                    }
                    // The page stays, with what was typed.
                    Err(error) => {
                        save.set_sensitive(true);
                        view.toast(&error.to_string());
                    }
                }
            ));
        }
    ));
}

/// A date and a time of day: a row showing them, opening a calendar with the hour and the minute (and AM or PM on a
/// 12-hour clock).
struct TimePicker {
    widget: adw::ActionRow,
    calendar: gtk::Calendar,
    hours: gtk::SpinButton,
    minutes: gtk::SpinButton,
    afternoon: gtk::DropDown,
    twelve: bool,
}

impl TimePicker {
    fn new(at: i64) -> Self {
        let twelve = util::twelve_hour();
        let spin = |least: f64, most: f64, name: &str| {
            let button = gtk::SpinButton::with_range(least, most, 1.0);
            button.set_wrap(true);
            button.set_numeric(true);
            button.set_width_chars(2);
            button.set_orientation(gtk::Orientation::Vertical);
            button.update_property(&[gtk::accessible::Property::Label(name)]);
            button
        };
        let (hours, minutes) = if twelve { (spin(1.0, 12.0, "Hour"), spin(0.0, 59.0, "Minute")) } else { (spin(0.0, 23.0, "Hour"), spin(0.0, 59.0, "Minute")) };
        for button in [&hours, &minutes] {
            button.connect_output(|button| {
                button.set_text(&format!("{:02}", button.value_as_int()));
                glib::Propagation::Stop
            });
        }
        let afternoon = gtk::DropDown::from_strings(&["AM", "PM"]);
        afternoon.set_valign(gtk::Align::Center);
        afternoon.set_visible(twelve);
        afternoon.update_property(&[gtk::accessible::Property::Label("AM or PM")]);
        let clock = gtk::Box::builder().spacing(6).halign(gtk::Align::Center).build();
        clock.append(&hours);
        clock.append(&gtk::Label::new(Some(":")));
        clock.append(&minutes);
        clock.append(&afternoon);
        let calendar = gtk::Calendar::new();
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        content.append(&calendar);
        content.append(&clock);
        let popover = gtk::Popover::builder().child(&content).build();
        let choose = gtk::MenuButton::builder().icon_name("x-office-calendar-symbolic").tooltip_text("Choose Date and Time").popover(&popover).valign(gtk::Align::Center).css_classes(["flat"]).build();
        let widget = adw::ActionRow::builder().title(util::date_and_time(at)).activatable_widget(&choose).build();
        widget.add_suffix(&choose);
        let picker = Self { widget, calendar, hours, minutes, afternoon, twelve };
        picker.set(at);
        // The row says what is chosen as it changes.
        let shown = picker.widget.clone();
        let (calendar, hours, minutes, afternoon) = (picker.calendar.clone(), picker.hours.clone(), picker.minutes.clone(), picker.afternoon.clone());
        let update = Rc::new(move || {
            if let Some(at) = chosen(&calendar, &hours, &minutes, &afternoon, twelve) {
                shown.set_title(&util::date_and_time(at));
            }
        });
        picker.calendar.connect_day_selected(glib::clone!(
            #[strong]
            update,
            move |_| update()
        ));
        for button in [&picker.hours, &picker.minutes] {
            button.connect_value_changed(glib::clone!(
                #[strong]
                update,
                move |_| update()
            ));
        }
        picker.afternoon.connect_selected_notify(move |_| update());
        picker
    }

    fn set(&self, at: i64) {
        let Ok(time) = glib::DateTime::from_unix_local(at) else { return };
        self.calendar.select_day(&time);
        let hour = time.hour();
        if self.twelve {
            self.hours.set_value(f64::from(if hour % 12 == 0 { 12 } else { hour % 12 }));
            self.afternoon.set_selected(u32::from(hour >= 12));
        } else {
            self.hours.set_value(hour.into());
        }
        self.minutes.set_value(time.minute().into());
    }

    fn chosen(&self) -> Option<i64> {
        chosen(&self.calendar, &self.hours, &self.minutes, &self.afternoon, self.twelve)
    }
}

/// The time the picker's parts say, seconds since the epoch.
fn chosen(calendar: &gtk::Calendar, hours: &gtk::SpinButton, minutes: &gtk::SpinButton, afternoon: &gtk::DropDown, twelve: bool) -> Option<i64> {
    let day = calendar.date();
    let hour = if twelve { hours.value_as_int() % 12 + if afternoon.selected() == 1 { 12 } else { 0 } } else { hours.value_as_int() };
    glib::DateTime::from_local(day.year(), day.month(), day.day_of_month(), hour, minutes.value_as_int(), 0.0).ok().map(|time| time.to_unix())
}
