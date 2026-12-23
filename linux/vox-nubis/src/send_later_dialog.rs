//! Send Later's Custom Time… (DESIGN.md, "The conversation"): a dialog with the date and time picker that Scheduled
//! Messages and the lobby's start time use (`time_picker`), set to tomorrow at 9:00 as the Mac's sheet is, the time
//! chosen in words under it, and Schedule, which a time already gone leaves dimmed (`vox_core::send_later`).

use crate::conversation::ConversationView;
use crate::time_picker::TimePicker;
use crate::util;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use vox_core::i18n::tr;
use vox_core::send_later;

pub fn show(view: &Rc<ConversationView>) {
    let picker = Rc::new(TimePicker::new());
    let start = util::morning_in(1);
    picker.set(start);
    // Translators: the dialog that schedules the typed message for a day and a time chosen in it.
    let dialog = adw::Dialog::builder().title(tr("Send Later")).content_width(360).build();
    let cancel = gtk::Button::with_label(tr("Cancel"));
    // Translators: the button that schedules the typed message for the time chosen.
    let schedule = gtk::Button::builder().label(tr("Schedule")).css_classes(["suggested-action"]).build();
    let header = adw::HeaderBar::builder().show_start_title_buttons(false).show_end_title_buttons(false).build();
    header.pack_start(&cancel);
    header.pack_end(&schedule);
    // The time chosen in words, or why it cannot be: a screen reader hears it with the button it dims.
    let when = gtk::Label::builder().wrap(true).justify(gtk::Justification::Center).build();
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(18).margin_end(18).margin_top(12).margin_bottom(18).build();
    column.append(picker.widget());
    column.append(&when);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&header);
    toolbar.set_content(Some(&column));
    dialog.set_child(Some(&toolbar));
    dialog.set_default_widget(Some(&schedule));

    let show_choice = {
        let (when, schedule) = (when.downgrade(), schedule.downgrade());
        move |at: i64| {
            let (Some(when), Some(schedule)) = (when.upgrade(), schedule.upgrade()) else { return };
            match send_later::refusal(at, vox_core::now_seconds()) {
                Some(why) => {
                    when.set_label(why);
                    when.remove_css_class("dim-label");
                    when.add_css_class("error");
                    schedule.set_sensitive(false);
                }
                None => {
                    when.set_label(&util::date_and_time(at));
                    when.remove_css_class("error");
                    when.add_css_class("dim-label");
                    schedule.set_sensitive(true);
                }
            }
            schedule.update_relation(&[gtk::accessible::Relation::DescribedBy(&[when.upcast_ref()])]);
        }
    };
    show_choice(start);
    let show_choice = Rc::new(show_choice);
    let again = show_choice.clone();
    picker.connect_changed(move |at| again(at));

    cancel.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
        }
    ));
    schedule.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        view,
        #[strong]
        picker,
        move |_| {
            let Some(at) = picker.chosen() else { return };
            // The dialog may have stayed open past the time chosen.
            if !send_later::still_to_come(at, vox_core::now_seconds()) {
                return show_choice(at);
            }
            dialog.close();
            view.schedule(at);
        }
    ));
    dialog.present(view.widget().root().as_ref());
}
