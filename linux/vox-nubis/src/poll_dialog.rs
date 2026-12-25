//! Polls (DESIGN.md, "The timeline"): a poll's dialog, to vote and see the results as Talk lets them show, and the
//! dialog that makes one.
//!
//! **The poll's dialog** reads the poll again every 10 seconds while it shows and the poll is open, so others' votes
//! and an end by someone else come in (one timer, started as the dialog is mapped and stopped as it is unmapped: the
//! window closed into the background reads nothing). When only the counts changed, the results are updated where
//! they are; otherwise the dialog draws again, keeping a choice being changed. The focus stays where it was as it draws
//! again: on Vote after voting, on the same option; after End Poll, whose button goes, on the poll's question.
//! A refusal (the core's check before Vote, or the server's) is one line under the poll, said by a screen reader
//! each time; it stays until a vote or the end goes through. End Poll… asks first, as it cannot be taken back.
//!
//! **Under a screen reader** the dialog shows once the poll is read (or after [`SHOW_WITHIN_MS`], for a slow
//! server), with the focus on its first control, so Orca says the dialog, then its text in order (the question, the
//! byline, the anonymous note), then the control, each once. A dialog shown empty would have the focus on its content
//! itself, which Orca reads out as well. With no control left (an ended poll), the focus is on the question, which
//! Orca says once, after the byline and the results.

use vox_core::talk_api::IntentTicket;
use crate::tasks;
use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use vox_core::polls::PollView;
use vox_core::talk_api::polls::{Poll, PollStatus};
use vox_core::talk_api::Client;
use vox_core::i18n::{fill, tr, tr_n};

/// How often the open poll is read again while its dialog shows, as the Mac's sheet does.
const READ_EVERY_SECONDS: u32 = 10;

/// The dialog shows at the latest this long after it is asked for, the poll read or not.
const SHOW_WITHIN_MS: u64 = 1000;

pub fn show(client: Client, token: String, poll_id: i64, moderator: bool, own_user: String, parent: Option<gtk::Widget>) {
    // Translators: the title of the dialog that shows a poll, to vote in it.
    let dialog = adw::Dialog::builder().title(tr("Poll")).content_width(420).build();
    let content = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
    let why = gtk::Label::builder().wrap(true).xalign(0.0).css_classes(["error"]).visible(false).build();
    let column = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(18).margin_end(18).margin_top(6).margin_bottom(18).build();
    column.append(&content);
    column.append(&why);
    let view = adw::ToolbarView::new();
    view.add_top_bar(&adw::HeaderBar::new());
    view.set_content(Some(&column));
    dialog.set_child(Some(&view));
    let state = Rc::new(PollDialog {
        client,
        token,
        poll_id,
        moderator,
        own_user,
        dialog: dialog.clone(),
        content,
        why,
        shown: RefCell::new(None),
        drawn: RefCell::new(Drawn::default()),
        busy: Cell::new(false),
        reading: Cell::new(false),
        timer: RefCell::new(None),
        parent: RefCell::new(Some(parent)),
    });
    // The dialog holds the state while it is open; every handler holds it weakly, so closing frees both.
    let keep = RefCell::new(Some(state.clone()));
    dialog.connect_closed(move |_| {
        if let Some(state) = keep.take() {
            state.stop_reading();
        }
    });
    dialog.connect_map(glib::clone!(
        #[weak]
        state,
        move |_| state.start_reading()
    ));
    dialog.connect_unmap(glib::clone!(
        #[weak]
        state,
        move |_| state.stop_reading()
    ));
    state.load();
    let weak = Rc::downgrade(&state);
    glib::timeout_add_local_once(std::time::Duration::from_millis(SHOW_WITHIN_MS), move || {
        if let Some(state) = weak.upgrade() {
            state.present();
        }
    });
}

/// Where the focus was among the poll's controls, found again among the new ones after the dialog draws again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    Option(u32),
    Vote,
    End,
}

/// The results of one option as drawn, updated where they are when only the counts change.
struct DrawnResult {
    bar: gtk::LevelBar,
    line: gtk::Label,
}

/// The controls and labels the dialog drew last.
#[derive(Default)]
struct Drawn {
    checks: Vec<(u32, gtk::CheckButton)>,
    results: Vec<DrawnResult>,
    /// The question: the focus goes there when no control is left.
    question: Option<gtk::Label>,
    byline: Option<gtk::Label>,
    voters: Option<gtk::Label>,
    vote: Option<gtk::Button>,
    end: Option<gtk::Button>,
}

struct PollDialog {
    client: Client,
    token: String,
    poll_id: i64,
    moderator: bool,
    own_user: String,
    dialog: adw::Dialog,
    /// What is drawn again: the question, the options and their results, the buttons.
    content: gtk::Box,
    /// Why a vote or the end was refused, kept as the content draws again.
    why: gtk::Label,
    /// The poll as drawn.
    shown: RefCell<Option<Poll>>,
    drawn: RefCell<Drawn>,
    /// A vote or the end is under way: reading again waits.
    busy: Cell<bool>,
    /// A reading is under way: the next tick does not start another.
    reading: Cell<bool>,
    timer: RefCell<Option<glib::SourceId>>,
    /// Where the dialog shows, until it does ([module docs](self)).
    parent: RefCell<Option<Option<gtk::Widget>>>,
}

/// What decides the dialog's controls: while it stays the same, only the counts change, in place.
fn shape(poll: &Poll, view: &PollView) -> impl PartialEq {
    let options: Vec<(u32, String, bool, bool)> = view.options.iter().map(|option| (option.index, option.text.clone(), option.voted_self, option.voters.is_empty())).collect();
    (poll.question.clone(), options, view.results_visible, view.can_vote, view.can_close, view.max_choices, view.voters.is_some())
}

impl PollDialog {
    fn view(&self, poll: &Poll) -> PollView {
        let author = poll.actor_type == "users" && poll.actor_id == self.own_user;
        vox_core::polls::view(poll, author || self.moderator)
    }

    fn closed(&self) -> bool {
        self.shown.borrow().as_ref().is_some_and(|poll| poll.status == PollStatus::Closed)
    }

    /// The one timer, while the dialog shows and the poll is open.
    fn start_reading(self: &Rc<Self>) {
        if self.timer.borrow().is_some() || self.closed() {
            return;
        }
        let weak = Rc::downgrade(self);
        let source = glib::timeout_add_seconds_local(READ_EVERY_SECONDS, move || {
            let Some(state) = weak.upgrade() else { return glib::ControlFlow::Break };
            if state.closed() {
                // Ending the source by returning Break: it is forgotten, not removed.
                state.timer.take();
                return glib::ControlFlow::Break;
            }
            state.read_again();
            glib::ControlFlow::Continue
        });
        *self.timer.borrow_mut() = Some(source);
    }

    fn stop_reading(&self) {
        if let Some(source) = self.timer.take() {
            source.remove();
        }
    }

    fn load(self: &Rc<Self>) {
        let (client, token, poll_id) = (self.client.clone(), self.token.clone(), self.poll_id);
        tasks::run(async move { client.poll(&token, poll_id).await }, glib::clone!(
            #[strong(rename_to = state)]
            self,
            move |result| {
                match result {
                    Ok(poll) => {
                        state.draw(&poll, false);
                        // The first control takes the focus, as nothing of the poll's had it.
                        if state.focused().is_none() {
                            state.focus_again(Focus::Option(0));
                        }
                    }
                    Err(error) => {
                        clear(&state.content);
                        state.content.append(&gtk::Label::builder().label(vox_core::failure::say(vox_core::failure::Action::ShowPoll, &error)).wrap(true).build());
                    }
                }
                state.present();
            }
        ));
    }

    /// Shows the dialog, once.
    fn present(&self) {
        if let Some(parent) = self.parent.take() {
            self.dialog.present(parent.as_ref());
        }
    }

    /// The poll read again by the timer: what changed shows, a failure keeps what is shown.
    fn read_again(self: &Rc<Self>) {
        if self.busy.get() || self.reading.get() || self.shown.borrow().is_none() {
            return;
        }
        self.reading.set(true);
        let (client, token, poll_id) = (self.client.clone(), self.token.clone(), self.poll_id);
        let weak = Rc::downgrade(self);
        tasks::run(async move { client.poll(&token, poll_id).await }, move |result| {
            let Some(state) = weak.upgrade() else { return };
            state.reading.set(false);
            if let (Ok(poll), false) = (result, state.busy.get()) {
                state.show_poll(&poll);
            }
        });
    }

    /// Shows `poll` as read again: nothing when it is as shown, the counts in place when only they changed, else the
    /// dialog drawn again, keeping a choice being changed.
    fn show_poll(self: &Rc<Self>, poll: &Poll) {
        let Some(shown) = self.shown.borrow().clone() else { return };
        if shown == *poll {
            return;
        }
        let view = self.view(poll);
        if shape(&shown, &self.view(&shown)) == shape(poll, &view) {
            self.update_counts(poll, &view);
        } else {
            self.draw(poll, true);
        }
        if poll.status == PollStatus::Closed {
            self.stop_reading();
        }
    }

    fn update_counts(&self, poll: &Poll, view: &PollView) {
        {
            let drawn = self.drawn.borrow();
            if let Some(byline) = &drawn.byline {
                byline.set_label(&vox_core::polls::byline(poll, view));
            }
            for (option, result) in view.options.iter().zip(&drawn.results) {
                result.bar.set_value(f64::from(option.share));
                result.line.set_label(&vox_core::polls::result_line(option));
            }
            if let (Some(label), Some(voters)) = (&drawn.voters, view.voters) {
                label.set_label(&vox_core::polls::voters_line(voters));
            }
        }
        *self.shown.borrow_mut() = Some(poll.clone());
    }

    /// Which of the poll's controls has the focus, if one has.
    fn focused(&self) -> Option<Focus> {
        let focus = self.dialog.root()?.focus()?;
        let holds = |widget: &gtk::Widget| focus == *widget || focus.is_ancestor(widget);
        let drawn = self.drawn.borrow();
        if drawn.vote.as_ref().is_some_and(|button| holds(button.upcast_ref())) {
            return Some(Focus::Vote);
        }
        if drawn.end.as_ref().is_some_and(|button| holds(button.upcast_ref())) {
            return Some(Focus::End);
        }
        drawn.checks.iter().find(|(_, check)| holds(check.upcast_ref())).map(|(index, _)| Focus::Option(*index))
    }

    /// The focus back on the control that had it, or, where that one went, the nearest that is left.
    fn focus_again(&self, focus: Focus) {
        let drawn = self.drawn.borrow();
        let option = |index: u32| drawn.checks.iter().find(|(known, check)| *known == index && check.is_sensitive()).map(|(_, check)| check.clone().upcast::<gtk::Widget>());
        let vote = drawn.vote.clone().map(|button| button.upcast::<gtk::Widget>());
        let end = drawn.end.clone().map(|button| button.upcast::<gtk::Widget>());
        let found = match focus {
            Focus::Option(index) => option(index).or(vote),
            Focus::Vote => vote,
            Focus::End => end.or(vote),
        };
        // Ended, no control of the poll's is left (End Poll and Vote go, and the header bar's close button takes no
        // focus): the question, so the focus is not lost and a screen reader says the poll as it is now. The label
        // itself, as Orca says a focused group's own name only when nothing comes before it, and the dialog comes first.
        // A label takes the focus only when it is selectable; GTK then selects its text, which is let go right after
        // (before a screen reader asks), as Orca would say "selected", and its menu is not told ("opens popup").
        let found = found.or_else(|| {
            drawn.question.as_ref().map(|question| {
                if !question.is_selectable() {
                    question.set_selectable(true);
                    question.update_property(&[gtk::accessible::Property::HasPopup(false)]);
                    question.connect_has_focus_notify(|label| {
                        if label.has_focus() {
                            let label = label.clone();
                            glib::idle_add_local_full(glib::Priority::HIGH, move || {
                                label.select_region(0, 0);
                                glib::ControlFlow::Break
                            });
                        }
                    });
                }
                question.clone().upcast::<gtk::Widget>()
            })
        });
        let Some(widget) = found else { return };
        if self.parent.borrow().is_some() {
            // Not shown yet: the dialog's own focus, which it takes as it shows (a grab before then is lost, and the
            // dialog shows with the focus on nothing).
            adw::prelude::AdwDialogExt::set_focus(&self.dialog, Some(&widget));
        } else {
            // On the next turn of the main loop: grabbed at once, as the control that had the focus goes, the
            // window's focus is empty again right after.
            glib::idle_add_local_once(move || {
                widget.grab_focus();
            });
        }
    }

    /// Why a vote or the end was refused: one line under the poll, said by a screen reader.
    fn refuse(&self, why: &str) {
        self.why.set_label(why);
        self.why.set_visible(true);
        self.content.announce(why, gtk::AccessibleAnnouncementPriority::Medium);
    }

    fn accepted(&self) {
        self.why.set_visible(false);
        self.why.set_label("");
    }

    /// The poll fetched again after a refusal, drawn as it is, then why: said after the focus has found its place
    /// again, which a screen reader says first and would cut it short.
    fn refused(self: &Rc<Self>, why: &str) {
        let (client, token, poll_id, why) = (self.client.clone(), self.token.clone(), self.poll_id, why.to_string());
        tasks::run(async move { client.poll(&token, poll_id).await }, glib::clone!(
            #[strong(rename_to = state)]
            self,
            move |result| {
                state.busy.set(false);
                if let Ok(poll) = result {
                    state.draw(&poll, false);
                }
                // After the focus, which `draw` puts back on the next turn of the main loop.
                let weak = Rc::downgrade(&state);
                glib::idle_add_local_once(move || {
                    if let Some(state) = weak.upgrade() {
                        state.refuse(&why);
                    }
                });
            }
        ));
    }

    fn vote(self: &Rc<Self>) {
        let Some(poll) = self.shown.borrow().clone() else { return };
        let choice: Vec<u32> = self.drawn.borrow().checks.iter().filter(|(_, check)| check.is_active()).map(|(index, _)| *index).collect();
        if let Err(error) = vox_core::polls::check_choice(&poll, &choice) {
            self.refuse(&error.words());
            return;
        }
        self.busy.set(true);
        let (client, token, poll_id) = (self.client.clone(), self.token.clone(), self.poll_id);
        tasks::run(async move { client.vote_poll(&IntentTicket::person(), &token, poll_id, &choice).await }, glib::clone!(
            #[strong(rename_to = state)]
            self,
            move |result| match result {
                Ok(poll) => {
                    state.busy.set(false);
                    state.accepted();
                    state.draw(&poll, false);
                }
                Err(error) => state.refused(&vox_core::failure::say(vox_core::failure::Action::Vote, &error)),
            }
        ));
    }

    /// End Poll…: asked first (it cannot be taken back), then ended.
    fn ask_to_end(self: &Rc<Self>) {
        // Translators: the question before a poll is ended, its line, and its buttons.
        let confirm = adw::AlertDialog::new(Some(tr("End Poll?")), Some(tr("Nobody can vote after it ends, and everyone sees the results.")));
        confirm.add_responses(&[("cancel", tr("Cancel")), ("end", tr("End Poll"))]);
        confirm.set_response_appearance("end", adw::ResponseAppearance::Destructive);
        confirm.set_default_response(Some("cancel"));
        confirm.set_close_response("cancel");
        confirm.connect_response(Some("end"), glib::clone!(
            #[weak(rename_to = state)]
            self,
            move |_, _| state.end()
        ));
        confirm.present(Some(&self.dialog));
    }

    fn end(self: &Rc<Self>) {
        self.busy.set(true);
        let (client, token, poll_id) = (self.client.clone(), self.token.clone(), self.poll_id);
        // The ended poll from the server's answer at once; refused, why, the poll as it is.
        tasks::run(async move { client.close_poll(&IntentTicket::person(), &token, poll_id).await }, glib::clone!(
            #[strong(rename_to = state)]
            self,
            move |result| match result {
                Ok(Some(poll)) => {
                    state.busy.set(false);
                    state.accepted();
                    state.draw(&poll, false);
                    state.stop_reading();
                }
                Ok(None) => {
                    state.busy.set(false);
                    state.accepted();
                    state.load();
                }
                Err(error) => state.refused(&vox_core::failure::say(vox_core::failure::Action::EndPoll, &error)),
            }
        ));
    }

    /// Draws `poll`, the focus kept where it was. `keep_choice`: a choice being changed (the options picked differ from
    /// the account's vote) stays picked, where one may still vote.
    fn draw(self: &Rc<Self>, poll: &Poll, keep_choice: bool) {
        let focus = self.focused();
        let changing: Option<Vec<u32>> = keep_choice
            .then(|| {
                let drawn = self.drawn.borrow();
                let picked: Vec<u32> = drawn.checks.iter().filter(|(_, check)| check.is_active()).map(|(index, _)| *index).collect();
                let own: Vec<u32> = self.shown.borrow().as_ref().map(|shown| self.view(shown).options.iter().filter(|option| option.voted_self).map(|option| option.index).collect()).unwrap_or_default();
                (picked != own).then_some(picked)
            })
            .flatten();
        let column = &self.content;
        clear(column);
        let view = self.view(poll);
        let mut drawn = Drawn::default();
        let byline_text = vox_core::polls::byline(poll, &view);
        // Not a group named by the question: Orca leaves a label out of the dialog's text when its parent has the
        // same name, and the question went unsaid.
        let heading = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).build();
        let question = gtk::Label::builder().label(&poll.question).wrap(true).xalign(0.0).css_classes(["title-3"]).build();
        heading.append(&question);
        let byline = gtk::Label::builder().label(&byline_text).xalign(0.0).css_classes(["dim-label"]).build();
        heading.append(&byline);
        // Said before one votes, as Talk's own clients and the Mac's sheet do: no results until it ends, and no names.
        if view.anonymous && !view.closed {
            // Translators: under an open anonymous poll's question, in the poll's window.
            let note = tr("Anonymous: the results show when the poll ends, without who voted.");
            heading.append(&gtk::Label::builder().label(note).wrap(true).xalign(0.0).css_classes(["dim-label", "caption"]).build());
        }
        column.append(&heading);
        drawn.question = Some(question);
        drawn.byline = Some(byline);
        let mut group: Option<gtk::CheckButton> = None;
        for option in &view.options {
            let row = gtk::Box::new(gtk::Orientation::Vertical, 4);
            let active = match (&changing, view.can_vote) {
                (Some(picked), true) => picked.contains(&option.index),
                _ => option.voted_self,
            };
            let check = gtk::CheckButton::builder().label(&option.text).active(active).sensitive(view.can_vote).build();
            if view.max_choices == Some(1) {
                match &group {
                    Some(first) => check.set_group(Some(first)),
                    None => group = Some(check.clone()),
                }
            }
            row.append(&check);
            if view.results_visible {
                let bar = gtk::LevelBar::builder().value(f64::from(option.share)).build();
                row.append(&bar);
                let line = gtk::Label::builder().label(vox_core::polls::result_line(option)).xalign(0.0).css_classes(["dim-label", "caption"]).build();
                row.append(&line);
                drawn.results.push(DrawnResult { bar, line });
                // Who picked it, where Talk tells it (a public poll once it has ended: `polls::OptionView::voters`).
                if !option.voters.is_empty() {
                    let names = option.voters.join(", ");
                    let voters = gtk::Label::builder().label(&names).wrap(true).xalign(0.0).css_classes(["dim-label", "caption"]).build();
                    // Translators: what a screen reader says for the names under a poll's answer: {names} picked it.
                    voters.update_property(&[gtk::accessible::Property::Label(&fill(tr("Voted for it: {names}"), &[("names", &names)]))]);
                    row.append(&voters);
                }
            }
            drawn.checks.push((option.index, check));
            column.append(&row);
        }
        if let Some(voters) = view.voters {
            let label = gtk::Label::builder().label(vox_core::polls::voters_line(voters)).xalign(0.0).css_classes(["dim-label"]).build();
            column.append(&label);
            drawn.voters = Some(label);
        }
        let buttons = gtk::Box::builder().spacing(8).halign(gtk::Align::End).build();
        if view.can_close {
            // Translators: a button that closes a poll, so nobody votes any more; it asks first.
            let close = gtk::Button::builder().label(tr("End Poll…")).css_classes(["destructive-action"]).build();
            close.connect_clicked(glib::clone!(
                #[weak(rename_to = state)]
                self,
                move |_| state.ask_to_end()
            ));
            buttons.append(&close);
            drawn.end = Some(close);
        }
        if view.can_vote {
            let vote = gtk::Button::builder().label(tr("Vote")).css_classes(["suggested-action"]).build();
            vote.connect_clicked(glib::clone!(
                #[weak(rename_to = state)]
                self,
                move |_| state.vote()
            ));
            buttons.append(&vote);
            drawn.vote = Some(vote);
        }
        column.append(&buttons);
        *self.drawn.borrow_mut() = drawn;
        *self.shown.borrow_mut() = Some(poll.clone());
        if let Some(focus) = focus {
            self.focus_again(focus);
        }
    }
}

fn clear(column: &gtk::Box) {
    while let Some(child) = column.first_child() {
        column.remove(&child);
    }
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
            tasks::run(async move { client.create_poll(&IntentTicket::person(), &token, &poll).await }, glib::clone!(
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
