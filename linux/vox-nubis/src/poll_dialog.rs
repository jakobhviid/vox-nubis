//! Polls (DESIGN.md, "The timeline"): a poll's dialog, to vote and see the results as Talk lets them show, and the
//! dialog that makes one.

use crate::tasks;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use vox_core::talk_api::polls::Poll;
use vox_core::talk_api::Client;
use vox_core::i18n::{fill, tr, tr_n};

pub fn show(client: Client, token: String, poll_id: i64, moderator: bool, own_user: String, parent: Option<gtk::Widget>) {
    // Translators: the title of the dialog that shows a poll, to vote in it.
    let dialog = adw::Dialog::builder().title(tr("Poll")).content_width(420).build();
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(18).margin_end(18).margin_top(6).margin_bottom(18).build();
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&column));
    dialog.set_child(Some(&view));
    dialog.present(parent.as_ref());
    let state = Rc::new((client, token, poll_id, moderator, own_user, column));
    load(&state);
}

type State = Rc<(Client, String, i64, bool, String, gtk::Box)>;

fn load(state: &State) {
    let (client, token, poll_id) = (state.0.clone(), state.1.clone(), state.2);
    tasks::run(async move { client.poll(&token, poll_id).await }, glib::clone!(
        #[strong]
        state,
        move |result| match result {
            Ok(poll) => draw(&state, &poll),
            Err(error) => {
                clear(&state.5);
                state.5.append(&gtk::Label::builder().label(vox_core::failure::say(vox_core::failure::Action::ShowPoll, &error)).wrap(true).build());
            }
        }
    ));
}

/// The poll fetched again, with why a change was refused under it.
fn refused(state: &State, why: &str) {
    let (client, token, poll_id, why) = (state.0.clone(), state.1.clone(), state.2, why.to_string());
    tasks::run(async move { client.poll(&token, poll_id).await }, glib::clone!(
        #[strong]
        state,
        move |result| {
            if let Ok(poll) = result {
                draw(&state, &poll);
            } else {
                clear(&state.5);
            }
            state.5.append(&gtk::Label::builder().label(&why).wrap(true).xalign(0.0).css_classes(["error"]).build());
        }
    ));
}

fn clear(column: &gtk::Box) {
    while let Some(child) = column.first_child() {
        column.remove(&child);
    }
}

fn draw(state: &State, poll: &Poll) {
    let column = &state.5;
    clear(column);
    let author = poll.actor_type == "users" && poll.actor_id == state.4;
    let view = vox_core::polls::view(poll, author || state.3);
    column.append(&gtk::Label::builder().label(&poll.question).wrap(true).xalign(0.0).css_classes(["title-3"]).build());
    column.append(&gtk::Label::builder().label(vox_core::polls::byline(poll, &view)).xalign(0.0).css_classes(["dim-label"]).build());
    let mut checks: Vec<(u32, gtk::CheckButton)> = Vec::new();
    let mut group: Option<gtk::CheckButton> = None;
    for option in &view.options {
        let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
        let check = gtk::CheckButton::builder().label(&option.text).active(option.voted_self).sensitive(view.can_vote).build();
        if view.max_choices == Some(1) {
            match &group {
                Some(first) => check.set_group(Some(first)),
                None => group = Some(check.clone()),
            }
        }
        row.append(&check);
        if view.results_visible {
            let bar = gtk::LevelBar::builder().value(option.share as f64).build();
            row.append(&bar);
            row.append(&gtk::Label::builder().label(vox_core::polls::result_line(option)).xalign(0.0).css_classes(["dim-label", "caption"]).build());
            // Who picked it, where Talk tells it (a public poll once it has ended: `polls::OptionView::voters`).
            if !option.voters.is_empty() {
                let names = option.voters.join(", ");
                let voters = gtk::Label::builder().label(&names).wrap(true).xalign(0.0).css_classes(["dim-label", "caption"]).build();
                // Translators: what a screen reader says for the names under a poll's answer: {names} picked it.
                voters.update_property(&[gtk::accessible::Property::Label(&fill(tr("Voted for it: {names}"), &[("names", &names)]))]);
                row.append(&voters);
            }
        }
        checks.push((option.index, check));
        column.append(&row);
    }
    if let Some(voters) = view.voters {
        column.append(&gtk::Label::builder().label(vox_core::polls::voters_line(voters)).xalign(0.0).css_classes(["dim-label"]).build());
    }
    let buttons = gtk::Box::builder().spacing(8).halign(gtk::Align::End).build();
    if view.can_close {
        // Translators: a button that closes a poll, so nobody votes any more.
        let close = gtk::Button::builder().label(tr("End Poll")).css_classes(["destructive-action"]).build();
        close.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| {
                let (client, token, poll_id) = (state.0.clone(), state.1.clone(), state.2);
                // The ended poll from the server's answer at once; refused, why, the poll as it is.
                tasks::run(async move { client.close_poll(&token, poll_id).await }, glib::clone!(
                    #[strong]
                    state,
                    move |result| match result {
                        Ok(Some(poll)) => draw(&state, &poll),
                        Ok(None) => load(&state),
                        Err(error) => refused(&state, &vox_core::failure::say(vox_core::failure::Action::EndPoll, &error)),
                    }
                ));
            }
        ));
        buttons.append(&close);
    }
    if view.can_vote {
        let vote = gtk::Button::builder().label(tr("Vote")).css_classes(["suggested-action"]).build();
        let poll = poll.clone();
        vote.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| {
                let choice: Vec<u32> = checks.iter().filter(|(_, check)| check.is_active()).map(|(index, _)| *index).collect();
                if let Err(error) = vox_core::polls::check_choice(&poll, &choice) {
                    state.5.append(&gtk::Label::builder().label(error.words()).css_classes(["error"]).build());
                    return;
                }
                let (client, token, poll_id) = (state.0.clone(), state.1.clone(), state.2);
                tasks::run(async move { client.vote_poll(&token, poll_id, &choice).await }, glib::clone!(
                    #[strong]
                    state,
                    move |result| match result {
                        Ok(poll) => draw(&state, &poll),
                        Err(error) => refused(&state, &vox_core::failure::say(vox_core::failure::Action::Vote, &error)),
                    }
                ));
            }
        ));
        buttons.append(&vote);
    }
    column.append(&buttons);
}

/// The dialog that makes a poll: a question, options (more as they are filled), one or many choices (and at most how
/// many), results shown as votes come or when it ends. Create Poll is dimmed with the core's reason under the fields
/// until the poll can be made (`vox_core::polls::new_poll`); the dialog stays until the server has made it, and says
/// why where it refuses.
pub fn create(client: Client, token: String, parent: Option<gtk::Widget>, done: impl Fn() + 'static) {
    let dialog = adw::Dialog::builder().title(tr("New Poll")).content_width(420).build();
    let page = adw::PreferencesPage::builder().vexpand(true).build();
    // Translators: a new poll's question, and the field it is typed in.
    let group = adw::PreferencesGroup::builder().title(tr("Question")).build();
    let question = adw::EntryRow::builder().title(tr("Question")).build();
    group.add(&question);
    page.add(&group);
    // Translators: the heading over a new poll's answers to choose from.
    let options_group = adw::PreferencesGroup::builder().title(tr("Options")).build();
    let options: Rc<RefCell<Vec<adw::EntryRow>>> = Rc::new(RefCell::new(Vec::new()));
    page.add(&options_group);
    let settings = adw::PreferencesGroup::new();
    let multiple = adw::SwitchRow::builder().title(tr("Allow Several Choices")).build();
    let most_list = gtk::StringList::new(&[]);
    // Translators: in the window that makes a poll, under Allow Several Choices: how many answers each person may
    // pick (Any Number, Up to 2, Up to 3).
    let most = adw::ComboRow::builder().title(tr("Most Choices")).model(&most_list).build();
    multiple.bind_property("active", &most, "visible").sync_create().build();
    let hidden = adw::SwitchRow::builder().title(tr("Hide Results Until It Ends")).build();
    settings.add(&multiple);
    settings.add(&most);
    settings.add(&hidden);
    page.add(&settings);
    // The core's reason while the poll cannot be made, dim; the server's refusal, in red.
    let why = gtk::Label::builder().wrap(true).xalign(0.0).margin_start(24).margin_end(24).margin_bottom(12).css_classes(["dim-label"]).visible(false).build();
    let create = gtk::Button::builder().label(tr("Create Poll")).css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).margin_bottom(18).sensitive(false).build();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&page);
    column.append(&why);
    column.append(&create);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&column));
    dialog.set_child(Some(&view));
    let busy = Rc::new(Cell::new(false));

    // What was typed, as the core makes a poll of it: Most Choices' list follows the options filled in.
    let made = {
        let (question, options, multiple, most, most_list, hidden) = (question.clone(), options.clone(), multiple.clone(), most.clone(), most_list.clone(), hidden.clone());
        move || {
            let texts: Vec<String> = options.borrow().iter().map(|row| row.text().to_string()).collect();
            let filled = texts.iter().filter(|text| !text.trim().is_empty()).count();
            // Any Number, then Up to 2 and on to one fewer than the options (as many as the options is any number).
            let choices = 1 + filled.saturating_sub(2);
            if most_list.n_items() as usize != choices {
                let selected = most.selected() as usize;
                // Translators: the choices of Most Choices in the window that makes a poll: no limit, or {count}
                // answers at most ({count} is 2 or more).
                let mut labels = vec![tr("Any Number").to_string()];
                // Translators: one of Most Choices in the window that makes a poll: {count} answers at most, 2 or more.
                labels.extend((2..filled).map(|count| fill(tr_n("Up to {count}", "Up to {count}", count as u64), &[("count", &count)])));
                most_list.splice(0, most_list.n_items(), &labels.iter().map(String::as_str).collect::<Vec<_>>());
                most.set_selected(if selected < choices { selected as u32 } else { 0 });
            }
            let max_votes = if !multiple.is_active() {
                1
            } else {
                match most.selected() {
                    0 | gtk::INVALID_LIST_POSITION => 0,
                    index => index + 1,
                }
            };
            let typed = !question.text().trim().is_empty() || filled > 0;
            (vox_core::polls::new_poll(&question.text(), &texts, hidden.is_active(), max_votes), typed)
        }
    };
    let made: Rc<dyn Fn() -> (Result<vox_core::talk_api::polls::NewPoll, vox_core::polls::NewPollError>, bool)> = Rc::new(made);
    let refresh: Rc<dyn Fn()> = Rc::new(glib::clone!(
        #[strong]
        made,
        #[weak]
        create,
        #[weak]
        why,
        #[strong]
        busy,
        move || {
            let (poll, typed) = made();
            create.set_sensitive(poll.is_ok() && !busy.get());
            why.remove_css_class("error");
            why.add_css_class("dim-label");
            match poll {
                Err(error) if typed => why.set_label(error.words()),
                _ => why.set_label(""),
            }
            why.set_visible(!why.label().is_empty());
        }
    ));
    fn add_option(group: &adw::PreferencesGroup, options: &Rc<RefCell<Vec<adw::EntryRow>>>, refresh: &Rc<dyn Fn()>) {
        // Translators: the field of a new poll's answer: {number} is its place (Option 3).
        let row = adw::EntryRow::builder().title(fill(tr("Option {number}"), &[("number", &(options.borrow().len() + 1))])).build();
        // Filling the last option adds another.
        row.connect_changed(glib::clone!(
            #[weak]
            group,
            #[strong]
            options,
            #[strong]
            refresh,
            move |row| {
                let last = options.borrow().last().is_some_and(|last| last == row);
                if last && !row.text().is_empty() {
                    add_option(&group, &options, &refresh);
                }
                refresh();
            }
        ));
        group.add(&row);
        options.borrow_mut().push(row);
    }
    add_option(&options_group, &options, &refresh);
    add_option(&options_group, &options, &refresh);
    question.connect_changed(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    multiple.connect_active_notify(glib::clone!(
        #[strong]
        refresh,
        move |_| refresh()
    ));
    refresh();
    let done = Rc::new(done);
    create.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        #[weak]
        why,
        move |button| {
            let Ok(poll) = made().0 else { return };
            busy.set(true);
            button.set_sensitive(false);
            let (client, token, done, busy) = (client.clone(), token.clone(), done.clone(), busy.clone());
            tasks::run(async move { client.create_poll(&token, &poll).await }, glib::clone!(
                #[weak]
                dialog,
                #[weak]
                why,
                #[weak]
                button,
                move |result| match result {
                    Ok(_) => {
                        done();
                        dialog.close();
                    }
                    Err(error) => {
                        busy.set(false);
                        button.set_sensitive(true);
                        why.remove_css_class("dim-label");
                        why.add_css_class("error");
                        why.set_label(&vox_core::failure::say(vox_core::failure::Action::CreatePoll, &error));
                        why.set_visible(true);
                    }
                }
            ));
        }
    ));
    dialog.present(parent.as_ref());
    crate::util::focus_once_shown(&question);
}
