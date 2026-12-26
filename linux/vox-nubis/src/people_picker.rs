//! The people picker (DESIGN.md, "The people picker"): a search that asks the server as one types, its results as
//! rows, and what is chosen as chips above them. Its state is `vox_core::people::Picker`; this is the widget.
//!
//! Embedding it: [`PeoplePicker::new`] with [`Options`], put [`PeoplePicker::widget`] where it goes, and listen:
//! [`Mode::Collect`] gathers choices and reports them through [`PeoplePicker::connect_changed`] (a new conversation);
//! [`Mode::AddAtOnce`] hands each one over through [`PeoplePicker::connect_picked`] and hides it from then on
//! (adding participants). [`PeoplePicker::hide_person`] keeps someone out (those already in the conversation).
//! The widget's handlers hold the picker weakly, so the host keeps the `Rc` for as long as the widget shows (in its
//! own struct, or until its dialog's `closed`).

use crate::tasks;
use crate::util;
use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use vox_core::people::{Person, Picker, Plan};
use vox_core::talk_api::capabilities::TalkCapabilities;
use vox_core::talk_api::participants::ParticipantSource;
use vox_core::talk_api::Client;
use vox_core::i18n::{fill, tr};

/// How many answers to ask for.
const LIMIT: u32 = 20;
/// How long typing pauses before the server is asked.
const DELAY_MS: u32 = 250;

/// What a pick does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Gathers choices as chips, to act on together.
    Collect,
    /// Hands each choice over at once; it is then hidden.
    AddAtOnce,
}

pub struct Options {
    /// The conversation's token, or `new` for one being made (Nextcloud sorts the answers by it).
    pub item: String,
    pub mode: Mode,
    /// Whether an empty search shows a first page of everyone (a new conversation), or nothing (adding participants).
    pub suggest_when_empty: bool,
    /// Whether the results scroll in a box of their own that fills the space (a dialog page), rather than growing
    /// inside a page that scrolls itself (a preferences page).
    pub fill: bool,
}

/// The longest placeholder the search shows whole in New Conversation's dialog.
const PLACEHOLDER_FITS: usize = 47;

/// The search's placeholder: what it finds, in the sources' words ("Search people, groups or email addresses"), or in
/// short words where that would be cut ("Search people, groups, teams, emails or phones").
fn placeholder(sources: &[ParticipantSource]) -> String {
    let said = |short: bool| {
        let words: Vec<&str> = [
            // Translators: the kinds of participants the people picker searches, put in its placeholder (Search
            // people, groups or teams). The second of each pair is a short form, used where the whole does not fit.
            (ParticipantSource::Users, tr("people"), tr("people")),
            (ParticipantSource::Groups, tr("groups"), tr("groups")),
            (ParticipantSource::Teams, tr("teams"), tr("teams")),
            (ParticipantSource::Emails, tr("email addresses"), tr("emails")),
            (ParticipantSource::Phones, tr("phone numbers"), tr("phones")),
        ]
        .into_iter()
        .filter(|(source, _, _)| sources.contains(source))
        .map(|(_, long, brief)| if short { brief } else { long })
        .collect();
        match words.split_last() {
            // Translators: the people picker's placeholder: {kinds} is one of the kinds above (Search people).
            Some((last, [])) => fill(tr("Search {kinds}"), &[("kinds", last)]),
            // Translators: the people picker's placeholder: {kinds} is kinds of participants apart by commas, {last}
            // the last kind (Search people, groups or teams).
            Some((last, rest)) => fill(tr("Search {kinds} or {last}"), &[("kinds", &rest.join(", ")), ("last", last)]),
            None => tr("Search").into(),
        }
    };
    let long = said(false);
    if long.chars().count() <= PLACEHOLDER_FITS { long } else { said(true) }
}

type Callback<T> = RefCell<Option<Box<dyn Fn(T)>>>;

pub struct PeoplePicker {
    root: gtk::Box,
    entry: gtk::SearchEntry,
    chips: adw::WrapBox,
    /// The host's own widget above the results (`set_extra`), shown while nothing is typed.
    extra: gtk::Box,
    heading: gtk::Label,
    results: gtk::ListBox,
    status: gtk::Label,
    client: Client,
    sources: Vec<ParticipantSource>,
    options: Options,
    state: RefCell<Picker>,
    avatars: RefCell<HashMap<String, gdk::Texture>>,
    on_changed: Callback<Vec<Person>>,
    on_picked: Callback<Person>,
    on_activate: Callback<()>,
}

impl PeoplePicker {
    pub fn new(client: Client, talk: &TalkCapabilities, options: Options) -> Rc<Self> {
        let sources = vox_core::people::sources(talk);
        let placeholder = placeholder(&sources);
        let mut state = Picker::new();
        if sources.contains(&ParticipantSource::Phones) {
            state.offer_phone_numbers();
        }
        let this = Rc::new(PeoplePicker {
            root: gtk::Box::new(gtk::Orientation::Vertical, 12),
            entry: gtk::SearchEntry::builder().placeholder_text(&placeholder).search_delay(DELAY_MS).hexpand(true).build(),
            chips: adw::WrapBox::builder().child_spacing(6).line_spacing(6).visible(false).build(),
            extra: gtk::Box::builder().orientation(gtk::Orientation::Vertical).visible(false).build(),
            // Translators: the heading over the people found in the people picker.
            heading: gtk::Label::builder().label(tr("People")).xalign(0.0).css_classes(["heading"]).visible(false).build(),
            results: gtk::ListBox::builder().css_classes(["boxed-list"]).selection_mode(gtk::SelectionMode::Single).valign(gtk::Align::Start).visible(false).build(),
            status: gtk::Label::builder().wrap(true).css_classes(["dim-label"]).margin_top(12).visible(false).build(),
            client,
            sources,
            options,
            state: RefCell::new(state),
            avatars: RefCell::new(HashMap::new()),
            on_changed: RefCell::new(None),
            on_picked: RefCell::new(None),
            on_activate: RefCell::new(None),
        });
        this.build();
        this
    }

    fn build(self: &Rc<Self>) {
        self.entry.update_property(&[gtk::accessible::Property::Label(tr("Search people"))]);
        self.root.append(&self.entry);
        self.root.append(&self.chips);
        let below = gtk::Box::new(gtk::Orientation::Vertical, 12);
        below.append(&self.extra);
        below.append(&self.heading);
        below.append(&self.results);
        below.append(&self.status);
        if self.options.fill {
            let scrolled = gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).child(&below).build();
            self.root.append(&scrolled);
        } else {
            self.root.append(&below);
        }

        crate::util::back_or_close_on_escape(&self.entry);
        self.entry.connect_search_changed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| this.search()
        ));
        // Enter picks the highlighted result (the first, once something is typed); with none highlighted and nothing
        // typed, it is the host's action (Talk, Next).
        self.entry.connect_activate(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |entry| {
                if let Some(row) = this.results.selected_row().filter(|_| this.results.is_visible()) {
                    this.pick(row.index().max(0) as usize);
                } else if entry.text().trim().is_empty() {
                    if let Some(activate) = this.on_activate.borrow().as_ref() {
                        activate(());
                    }
                }
            }
        ));
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| this.on_entry_key(key)
        ));
        self.entry.add_controller(keys);
        self.results.connect_row_activated(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_, row| this.pick(row.index().max(0) as usize)
        ));
        // Up from the first result goes back to the search.
        self.results.connect_keynav_failed(glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, direction| {
                if direction == gtk::DirectionType::Up {
                    this.entry.grab_focus();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
    }

    pub fn widget(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }

    /// A widget of the host's, above the results while nothing is typed (other ways to start a conversation).
    pub fn set_extra(&self, widget: &impl IsA<gtk::Widget>) {
        self.extra.append(widget);
    }

    /// Reports the choices whenever they change ([`Mode::Collect`]).
    pub fn connect_changed(&self, callback: impl Fn(Vec<Person>) + 'static) {
        *self.on_changed.borrow_mut() = Some(Box::new(callback));
    }

    /// Hands over each choice ([`Mode::AddAtOnce`]).
    pub fn connect_picked(&self, callback: impl Fn(Person) + 'static) {
        *self.on_picked.borrow_mut() = Some(Box::new(callback));
    }

    /// Enter in the empty search: the host's main action.
    pub fn connect_activate(&self, callback: impl Fn() + 'static) {
        *self.on_activate.borrow_mut() = Some(Box::new(move |()| callback()));
    }

    /// Never offers this one: someone already in the conversation.
    pub fn hide_person(self: &Rc<Self>, source: ParticipantSource, id: &str) {
        self.state.borrow_mut().hide(source, id);
        self.render_results();
    }

    /// Offers this one again: taken to add, but not added.
    pub fn unhide_person(&self, source: ParticipantSource, id: &str) {
        self.state.borrow_mut().unhide(source, id);
    }

    pub fn selected(&self) -> Vec<Person> {
        self.state.borrow().selected().to_vec()
    }

    pub fn plan(&self) -> Option<Plan> {
        self.state.borrow().plan()
    }

    /// Focuses the search, and asks for the first suggestions where there are any.
    pub fn start(self: &Rc<Self>) {
        self.entry.grab_focus();
        self.search();
    }

    fn on_entry_key(self: &Rc<Self>, key: gdk::Key) -> glib::Propagation {
        match key {
            // Up and Down move the highlight, the focus staying in the search.
            gdk::Key::Down | gdk::Key::KP_Down | gdk::Key::Up | gdk::Key::KP_Up => {
                let by = if matches!(key, gdk::Key::Down | gdk::Key::KP_Down) { 1 } else { -1 };
                if util::move_highlight(&self.results, by, self.entry.text().trim().is_empty(), &self.entry) {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
            // Backspace in the empty search takes the last choice back, as in a mail's address field.
            gdk::Key::BackSpace if self.entry.text().is_empty() && self.options.mode == Mode::Collect => {
                if self.state.borrow_mut().remove_last().is_some() {
                    self.changed();
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
            _ => glib::Propagation::Proceed,
        }
    }

    fn search(self: &Rc<Self>) {
        let term = self.entry.text().to_string();
        if term.trim().is_empty() && !self.options.suggest_when_empty {
            self.state.borrow_mut().clear_results();
            self.render_results();
            return;
        }
        let search = self.state.borrow_mut().search(&term);
        let (client, sources, item) = (self.client.clone(), self.sources.clone(), self.options.item.clone());
        let term = search.term.clone();
        tasks::run(async move { client.people_search(&term, &item, &sources, LIMIT).await }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |result| match result {
                Ok(found) => {
                    if this.state.borrow_mut().answer(search.number, found) {
                        this.render_results();
                    }
                }
                Err(error) => {
                    // Only the newest search's failure is worth showing.
                    if this.state.borrow().is_current(search.number) {
                        this.status.set_label(&vox_core::failure::say(vox_core::failure::Action::Search, &error));
                        this.status.set_visible(true);
                    }
                }
            }
        ));
    }

    fn pick(self: &Rc<Self>, index: usize) {
        match self.options.mode {
            Mode::Collect => {
                if self.state.borrow_mut().pick(index).is_some() {
                    self.entry.set_text("");
                    self.changed();
                }
            }
            Mode::AddAtOnce => {
                let taken = self.state.borrow_mut().take(index);
                if let Some(person) = taken {
                    self.entry.set_text("");
                    self.render_results();
                    if let Some(picked) = self.on_picked.borrow().as_ref() {
                        picked(person);
                    }
                }
            }
        }
        self.entry.grab_focus();
    }

    /// The choices changed: the chips, the results without them, and the host told.
    fn changed(self: &Rc<Self>) {
        self.render_chips();
        self.render_results();
        let selected = self.selected();
        if let Some(changed) = self.on_changed.borrow().as_ref() {
            changed(selected);
        }
    }

    fn render_results(self: &Rc<Self>) {
        while let Some(child) = self.results.first_child() {
            self.results.remove(&child);
        }
        let typed = !self.entry.text().trim().is_empty();
        let state = self.state.borrow();
        let results = state.results();
        for person in &results {
            self.results.append(&self.row(person));
        }
        self.results.set_visible(!results.is_empty());
        let has_extra = self.extra.first_child().is_some();
        self.heading.set_visible(!results.is_empty() && has_extra);
        self.extra.set_visible(has_extra && !typed && state.selected().is_empty());
        let nobody = typed && results.is_empty();
        drop(results);
        drop(state);
        // What is typed highlights the first result, which Enter takes; with nothing typed none is, until Down.
        let first = self.results.row_at_index(0).filter(|_| typed);
        util::highlight(&self.results, first.as_ref(), &self.entry);
        if nobody {
            // Translators: {term} is what was typed in the people picker.
            self.status.set_label(&fill(tr("No one found for “{term}”"), &[("term", &self.entry.text().trim())]));
        }
        self.status.set_visible(nobody);
    }

    fn row(self: &Rc<Self>, person: &Person) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&person.name))
            .subtitle(glib::markup_escape_text(person.detail()))
            .activatable(true)
            .build();
        // A user's presence on their picture, as the participants have it; the subtitle's words carry it for a screen
        // reader.
        let (avatar, dot) = util::avatar_with_status(&self.avatar(person, 32));
        util::show_status(&dot, person.status.as_deref().filter(|_| person.is_user()));
        if let Some(presence) = vox_core::statuses::dot(person.status.as_deref().filter(|_| person.is_user())) {
            row.upcast_ref::<gtk::Widget>().update_property(&[gtk::accessible::Property::Description(&format!("{}, {}", person.detail(), presence.words()))]);
        }
        row.add_prefix(&avatar);
        row
    }

    fn render_chips(self: &Rc<Self>) {
        self.chips.remove_all();
        let selected = self.selected();
        for person in &selected {
            self.chips.append(&self.chip(person));
        }
        self.chips.set_visible(!selected.is_empty());
    }

    /// A choice as a chip: the avatar, the name, and a button that takes it back.
    fn chip(self: &Rc<Self>, person: &Person) -> gtk::Box {
        let content = gtk::Box::builder().spacing(6).css_classes(["card"]).build();
        let avatar = self.avatar(person, 24);
        avatar.set_margin_start(4);
        avatar.set_margin_top(4);
        avatar.set_margin_bottom(4);
        content.append(&avatar);
        content.append(&gtk::Label::builder().label(&person.name).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(24).build());
        let remove = gtk::Button::builder()
            .icon_name("window-close-symbolic")
            // Translators: the tooltip of the button that takes a chosen person out of the people picker's choice.
            .tooltip_text(fill(tr("Remove {name}"), &[("name", &person.name)]))
            .valign(gtk::Align::Center)
            .css_classes(["flat", "circular"])
            .margin_end(2)
            .build();
        let (source, id) = (person.source, person.id.clone());
        remove.connect_clicked(glib::clone!(
            #[weak(rename_to = this)]
            self,
            move |_| {
                if this.state.borrow_mut().remove(source, &id) {
                    this.changed();
                    this.entry.grab_focus();
                }
            }
        ));
        content.append(&remove);
        content
    }

    /// A user's picture (fetched once per picker), or an icon for a group, a team, an address, a user of another
    /// server or a phone number.
    pub fn avatar(self: &Rc<Self>, person: &Person, size: i32) -> adw::Avatar {
        let avatar = adw::Avatar::new(size, Some(&person.name), person.is_user());
        let icon = match person.source {
            ParticipantSource::Users => None,
            ParticipantSource::Groups => Some("system-users-symbolic"),
            ParticipantSource::Teams => Some("emoji-people-symbolic"),
            ParticipantSource::Emails => Some("mail-unread-symbolic"),
            ParticipantSource::FederatedUsers => Some("avatar-default-symbolic"),
            ParticipantSource::Phones => Some("call-start-symbolic"),
        };
        if let Some(icon) = icon {
            avatar.set_icon_name(Some(icon));
            return avatar;
        }
        if let Some(texture) = self.avatars.borrow().get(&person.id) {
            avatar.set_custom_image(Some(texture));
            return avatar;
        }
        let (client, user) = (self.client.clone(), person.id.clone());
        let dark = adw::StyleManager::default().is_dark();
        tasks::run(async move { client.user_avatar(&user, 64, dark).await.ok().map(|bytes| (user, bytes)) }, glib::clone!(
            #[weak(rename_to = this)]
            self,
            #[weak]
            avatar,
            move |answer: Option<(String, Vec<u8>)>| {
                if let Some((user, texture)) = answer.and_then(|(user, bytes)| util::texture(&bytes).map(|texture| (user, texture))) {
                    avatar.set_custom_image(Some(&texture));
                    this.avatars.borrow_mut().insert(user, texture);
                }
            }
        ));
        avatar
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_placeholder_names_what_the_search_finds() {
        use ParticipantSource::*;
        assert_eq!(placeholder(&[Users]), "Search people");
        assert_eq!(placeholder(&[Users, Groups, Emails]), "Search people, groups or email addresses");
        assert_eq!(placeholder(&[Users, Groups, Emails, Teams, FederatedUsers]), "Search people, groups, teams or email addresses");
        assert_eq!(placeholder(&[Users, FederatedUsers, Phones]), "Search people or phone numbers");
        assert_eq!(placeholder(&[Users, Groups, Emails, Teams, Phones]), "Search people, groups, teams, emails or phones");
    }
}
