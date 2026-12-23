//! A date and a time of day, chosen in a popover: a calendar, and the hour and the minute in the desktop's clock
//! format (an hour from 1 to 12 with AM or PM, or from 0 to 23). The scheduled message's Send At and the lobby's
//! Start Time both use it.

use crate::util;
use adw::prelude::*;
use gtk::glib;
use vox_core::i18n::tr;

/// The calendar button that opens the picker's `popover`, which opens beside it, to its left, rather than below or
/// above it. The calendar and the clock are about 420 pixels tall, more than there is below or above a button in the
/// middle of a short screen (1280 by 800, under GNOME's top bar); the compositor then gives the popover less than its
/// height, and GTK closes a popover given less than it needs as it opens, so nothing showed. Beside the button it
/// slides up or down to fit. The button's direction decides it: a menu button sets its popover's position.
pub fn button(popover: &gtk::Popover, tooltip: &str) -> gtk::MenuButton {
    gtk::MenuButton::builder()
        .icon_name("vox-calendar-symbolic")
        .tooltip_text(tooltip)
        .popover(popover)
        .direction(gtk::ArrowType::Left)
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build()
}

pub struct TimePicker {
    content: gtk::Box,
    calendar: gtk::Calendar,
    hours: gtk::SpinButton,
    minutes: gtk::SpinButton,
    afternoon: gtk::DropDown,
}

impl TimePicker {
    pub fn new() -> Self {
        let spin = |most: f64, name: &str| {
            let button = gtk::SpinButton::with_range(0.0, most, 1.0);
            button.set_wrap(true);
            button.set_numeric(true);
            button.set_width_chars(2);
            button.set_orientation(gtk::Orientation::Vertical);
            button.update_property(&[gtk::accessible::Property::Label(name)]);
            button.connect_output(|button| {
                button.set_text(&format!("{:02}", button.value_as_int()));
                glib::Propagation::Stop
            });
            button
        };
        // Translators: what a screen reader says for the fields of a time picker.
        let (hours, minutes) = (spin(23.0, tr("Hour")), spin(59.0, tr("Minute")));
        // Translators: the morning and the afternoon of a 12-hour clock, in a time picker.
        let afternoon = gtk::DropDown::from_strings(&[tr("AM"), tr("PM")]);
        afternoon.set_valign(gtk::Align::Center);
        afternoon.update_property(&[gtk::accessible::Property::Label(tr("AM or PM"))]);
        let clock = gtk::Box::builder().spacing(6).halign(gtk::Align::Center).build();
        clock.append(&hours);
        clock.append(&gtk::Label::new(Some(":")));
        clock.append(&minutes);
        clock.append(&afternoon);
        let calendar = gtk::Calendar::new();
        let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        content.append(&calendar);
        content.append(&clock);
        Self { content, calendar, hours, minutes, afternoon }
    }

    /// The calendar and the clock, for a popover; a button of the caller's may follow them.
    pub fn widget(&self) -> &gtk::Box {
        &self.content
    }

    /// Shows a time, in the clock format as it is now (it may have changed since the picker was last shown).
    pub fn set(&self, at: i64) {
        let twelve = util::twelve_hour();
        self.afternoon.set_visible(twelve);
        if twelve {
            self.hours.set_range(1.0, 12.0);
        } else {
            self.hours.set_range(0.0, 23.0);
        }
        let Ok(time) = glib::DateTime::from_unix_local(at) else { return };
        self.calendar.select_day(&time);
        let hour = time.hour() as u32;
        if twelve {
            let (shown, after_noon) = util::twelve_hour_of(hour);
            self.hours.set_value(shown.into());
            self.afternoon.set_selected(u32::from(after_noon));
        } else {
            self.hours.set_value(hour.into());
        }
        self.minutes.set_value(time.minute().into());
    }

    /// The time shown, in seconds since the epoch.
    pub fn chosen(&self) -> Option<i64> {
        let day = self.calendar.date();
        let hour = if self.afternoon.is_visible() { util::hour_of_day(self.hours.value_as_int() as u32, self.afternoon.selected() == 1) as i32 } else { self.hours.value_as_int() };
        glib::DateTime::from_local(day.year(), day.month(), day.day_of_month(), hour, self.minutes.value_as_int(), 0.0).ok().map(|time| time.to_unix())
    }

    /// Calls `changed` with the time shown whenever a part of it changes.
    pub fn connect_changed(&self, changed: impl Fn(i64) + 'static) {
        let changed = std::rc::Rc::new(changed);
        let (calendar, hours, minutes, afternoon) = (self.calendar.downgrade(), self.hours.downgrade(), self.minutes.downgrade(), self.afternoon.downgrade());
        let content = self.content.downgrade();
        let tell = move || {
            let (Some(calendar), Some(hours), Some(minutes), Some(afternoon), Some(content)) = (calendar.upgrade(), hours.upgrade(), minutes.upgrade(), afternoon.upgrade(), content.upgrade()) else { return };
            let picker = TimePicker { content, calendar, hours, minutes, afternoon };
            if let Some(at) = picker.chosen() {
                changed(at);
            }
        };
        let tell = std::rc::Rc::new(tell);
        let again = tell.clone();
        self.calendar.connect_day_selected(move |_| again());
        for button in [&self.hours, &self.minutes] {
            let again = tell.clone();
            button.connect_value_changed(move |_| again());
        }
        self.afternoon.connect_selected_notify(move |_| tell());
    }
}
