//! Polls (DESIGN.md, "The timeline"): a poll's dialog, to vote and see the results as Talk lets them show, and the
//! dialog that makes one.

use crate::tasks;
use adw::prelude::*;
use gtk::glib;
use std::rc::Rc;
use vox_core::talk_api::polls::{NewPoll, Poll, PollResultMode, PollStatus};
use vox_core::talk_api::Client;

pub fn show(client: Client, token: String, poll_id: i64, moderator: bool, own_user: String, parent: Option<gtk::Widget>) {
    let dialog = adw::Dialog::builder().title("Poll").content_width(420).build();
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
                state.5.append(&gtk::Label::new(Some(&error.to_string())));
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
    let status = match poll.status {
        PollStatus::Closed => "Closed".to_string(),
        PollStatus::Draft => "Draft".to_string(),
        PollStatus::Open => match view.max_choices {
            Some(1) => "Pick one".to_string(),
            Some(count) => format!("Pick up to {count}"),
            None => "Pick any".to_string(),
        },
    };
    column.append(&gtk::Label::builder().label(format!("By {} · {status}", poll.actor_display_name)).xalign(0.0).css_classes(["dim-label"]).build());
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
            row.append(&gtk::Label::builder().label(format!("{} · {:.0}%", if option.votes == 1 { "1 vote".to_string() } else { format!("{} votes", option.votes) }, option.share * 100.0)).xalign(0.0).css_classes(["dim-label", "caption"]).build());
        }
        checks.push((option.index, check));
        column.append(&row);
    }
    if let Some(voters) = view.voters {
        column.append(&gtk::Label::builder().label(format!("{voters} voted")).xalign(0.0).css_classes(["dim-label"]).build());
    }
    let buttons = gtk::Box::builder().spacing(8).halign(gtk::Align::End).build();
    if view.can_close {
        let close = gtk::Button::builder().label("End Poll").css_classes(["destructive-action"]).build();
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
                        Err(error) => refused(&state, &format!("Cannot end the poll: {error}")),
                    }
                ));
            }
        ));
        buttons.append(&close);
    }
    if view.can_vote {
        let vote = gtk::Button::builder().label("Vote").css_classes(["suggested-action"]).build();
        let poll = poll.clone();
        vote.connect_clicked(glib::clone!(
            #[strong]
            state,
            move |_| {
                let choice: Vec<u32> = checks.iter().filter(|(_, check)| check.is_active()).map(|(index, _)| *index).collect();
                if let Err(error) = vox_core::polls::check_choice(&poll, &choice) {
                    state.5.append(&gtk::Label::builder().label(format!("{error:?}")).css_classes(["error"]).build());
                    return;
                }
                let (client, token, poll_id) = (state.0.clone(), state.1.clone(), state.2);
                tasks::run(async move { client.vote_poll(&token, poll_id, &choice).await }, glib::clone!(
                    #[strong]
                    state,
                    move |result| match result {
                        Ok(poll) => draw(&state, &poll),
                        Err(error) => refused(&state, &format!("Cannot vote: {error}")),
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
    let dialog = adw::Dialog::builder().title("New Poll").content_width(420).build();
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::builder().title("Question").build();
    let question = adw::EntryRow::builder().title("Question").build();
    group.add(&question);
    page.add(&group);
    let options_group = adw::PreferencesGroup::builder().title("Options").build();
    let options: Rc<std::cell::RefCell<Vec<adw::EntryRow>>> = Rc::new(std::cell::RefCell::new(Vec::new()));
    fn add_option(group: &adw::PreferencesGroup, options: &Rc<std::cell::RefCell<Vec<adw::EntryRow>>>) {
        let row = adw::EntryRow::builder().title(format!("Option {}", options.borrow().len() + 1)).build();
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
    let multiple = adw::SwitchRow::builder().title("Allow Several Choices").build();
    let hidden = adw::SwitchRow::builder().title("Hide Results Until It Ends").build();
    settings.add(&multiple);
    settings.add(&hidden);
    page.add(&settings);
    let create = gtk::Button::builder().label("Create Poll").css_classes(["suggested-action", "pill"]).halign(gtk::Align::Center).margin_bottom(18).build();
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
            let texts: Vec<String> = options.borrow().iter().map(|row| row.text().trim().to_string()).filter(|text| !text.is_empty()).collect();
            if question.text().trim().is_empty() || texts.len() < 2 {
                return;
            }
            let poll = NewPoll {
                question: question.text().trim().to_string(),
                options: texts,
                result_mode: if hidden.is_active() { PollResultMode::Hidden } else { PollResultMode::Public },
                max_votes: if multiple.is_active() { 0 } else { 1 },
                ..Default::default()
            };
            let (client, token, done) = (client.clone(), token.clone(), done.clone());
            tasks::run(async move { client.create_poll(&token, &poll).await }, move |_| done());
            dialog.close();
        }
    ));
    dialog.present(parent.as_ref());
}
