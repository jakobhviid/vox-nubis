//! Polls (DESIGN.md, "The timeline"): a poll's dialog, to vote and see the results as Talk lets them show, and the
//! dialog that makes one.

use crate::tasks;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use vox_core::talk_api::polls::Poll;
use vox_core::talk_api::Client;
use vox_core::i18n::{fill, tr};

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

/// The dialog that makes a poll: a question, options (more as they are filled), one or many choices, results shown
/// as votes come or when it ends.
pub fn create(client: Client, token: String, parent: Option<gtk::Widget>, done: impl Fn() + 'static) {
    let dialog = adw::Dialog::builder().title(tr("New Poll")).content_width(420).build();
    let page = adw::PreferencesPage::new();
    // Translators: a new poll's question, and the field it is typed in.
    let group = adw::PreferencesGroup::builder().title(tr("Question")).build();
    let question = adw::EntryRow::builder().title(tr("Question")).build();
    group.add(&question);
    page.add(&group);
    // Translators: the heading over a new poll's answers to choose from.
    let options_group = adw::PreferencesGroup::builder().title(tr("Options")).build();
    let options: Rc<std::cell::RefCell<Vec<adw::EntryRow>>> = Rc::new(std::cell::RefCell::new(Vec::new()));
    fn add_option(group: &adw::PreferencesGroup, options: &Rc<std::cell::RefCell<Vec<adw::EntryRow>>>) {
        // Translators: the field of a new poll's answer: {number} is its place (Option 3).
        let row = adw::EntryRow::builder().title(fill(tr("Option {number}"), &[("number", &(options.borrow().len() + 1))])).build();
        // Filling the last option adds another.
        row.connect_changed(glib::clone!(
            #[weak]
            group,
            #[strong]
            options,
            move |row| {
                let last = options.borrow().last().is_some_and(|last| last == row);
                if last && !row.text().is_empty() {
                    add_option(&group, &options);
                }
            }
        ));
        group.add(&row);
        options.borrow_mut().push(row);
    }
    add_option(&options_group, &options);
    add_option(&options_group, &options);
    page.add(&options_group);
    let settings = adw::PreferencesGroup::new();
    let multiple = adw::SwitchRow::builder().title(tr("Allow Several Choices")).build();
    let hidden = adw::SwitchRow::builder().title(tr("Hide Results Until It Ends")).build();
    settings.add(&multiple);
    settings.add(&hidden);
    page.add(&settings);
    let create = gtk::Button::builder().label(tr("Create Poll")).css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).margin_bottom(18).build();
    let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
    column.append(&page);
    column.append(&create);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&column));
    dialog.set_child(Some(&view));
    let done = Rc::new(done);
    create.connect_clicked(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            let texts: Vec<String> = options.borrow().iter().map(|row| row.text().to_string()).collect();
            // The core's rules (`vox_core::polls::new_poll`): nothing is sent until the poll can be made.
            let Ok(poll) = vox_core::polls::new_poll(&question.text(), &texts, hidden.is_active(), if multiple.is_active() { 0 } else { 1 }) else { return };
            let (client, token, done) = (client.clone(), token.clone(), done.clone());
            tasks::run(async move { client.create_poll(&token, &poll).await }, move |_| done());
            dialog.close();
        }
    ));
    dialog.present(parent.as_ref());
}
