//! Choosing people, for a new conversation or to add to one, and starting a conversation with them.
//!
//! **The picker** ([`Picker`]) holds what a search found and what is chosen. The apps ask Nextcloud's autocomplete as
//! the person types ([`talk_api::participants`]); each search has a number, and an answer to a search replaced since
//! is dropped, so a slow answer never overwrites a newer one. The answer is ranked by name as Go To ranks it
//! (`quickpick`), the server's order kept within a tier. An answer is cut down to what can be added: each person,
//! group, team or address once (a user and a group may share an id, `admin`, and are both kept), nothing of a source
//! the apps do not know, nothing hidden (the account itself, those already in the conversation), and, among the
//! results, nothing already chosen. Taking a choice back offers it among the results again. Where the server lets the
//! account add phone numbers ([`Picker::offer_phone_numbers`]), a search that reads as one (digits, with spaces,
//! dashes, dots, brackets and a leading `+`) is offered as a phone number after the answer; the autocomplete knows
//! none, and Talk puts the number in its standard form.
//!
//! **What a choice makes** ([`Plan`]): exactly one user is a one-to-one with them, which Talk answers with the one that
//! exists, if there is one; anything else (several, or a group, a team, an email address, a user of another server or
//! a phone number) is a group conversation,
//! made and then each of them added. Its name is the person's, or else the chosen names joined by commas
//! ([`group_name`]), at most 255 characters, as Talk allows.
//!
//! **Joining an open conversation** ([`join_open`]) is joining its session once, which makes the account a
//! participant for good, then leaving the session: the conversation's view joins its own.

use talk_api::IntentTicket;
use std::collections::HashSet;
use talk_api::capabilities::TalkCapabilities;
use talk_api::conversations::{Conversation, ConversationType, NewConversation};
use talk_api::participants::{ParticipantSource, PersonSuggestion};
use talk_api::Client;
use crate::i18n::{fill, tr};

/// The longest name Talk takes for a conversation, in characters.
pub const NAME_LIMIT: usize = 255;

/// Whether two are one: by source and id, a federated user by its cloud id, the scheme and case aside
/// (`store::identities::same_cloud_id`), as a participant has the invitation's and the autocomplete what was typed.
fn same(source: ParticipantSource, id: &str, other_source: ParticipantSource, other: &str) -> bool {
    source == other_source && (id == other || (source == ParticipantSource::FederatedUsers && crate::store::identities::same_cloud_id(id, other)))
}

/// Someone (or a group, a team, an address) who can be added.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    pub source: ParticipantSource,
    /// What they are added by: a user, group or team id, an email address, a cloud id.
    pub id: String,
    pub name: String,
    /// A user's status (`online`, `away`, ...), when they have one.
    pub status: Option<String>,
    /// The line under the name ([`Person::detail`]).
    detail: String,
}

impl Person {
    /// The person an autocomplete answer names, or `None` for a source the apps do not know.
    pub fn from_suggestion(suggestion: PersonSuggestion) -> Option<Self> {
        let source = suggestion.participant_source()?;
        if suggestion.id.is_empty() {
            return None;
        }
        let mut name = if suggestion.label.is_empty() { suggestion.id.clone() } else { suggestion.label.clone() };
        let detail = match source {
            ParticipantSource::Users => {
                if suggestion.share_with_display_name_unique.is_empty() { suggestion.id.clone() } else { suggestion.share_with_display_name_unique.clone() }
            }
            // Translators: the line under a group of the server's users, in the people picker.
            ParticipantSource::Groups => tr("Group").into(),
            // Translators: the line under a Nextcloud team (a circle of people), in the people picker.
            ParticipantSource::Teams if suggestion.subline.is_empty() => tr("Team").into(),
            // Translators: the line under a Nextcloud team in the people picker. {detail} is the server's own line.
            ParticipantSource::Teams => fill(tr("Team · {detail}"), &[("detail", &suggestion.subline)]),
            ParticipantSource::Emails => {
                // An address from the address book comes as "Name (address)": the name, with the address beneath.
                if let Some(bare) = name.strip_suffix(&format!(" ({})", suggestion.id)) {
                    name = bare.to_string();
                }
                // Translators: the line under a person to invite by email, in the people picker. {address} is the
                // address.
                if name == suggestion.id { tr("Email").into() } else { fill(tr("Email · {address}"), &[("address", &suggestion.id)]) }
            }
            ParticipantSource::FederatedUsers => suggestion.id.clone(),
            // Translators: the line under a phone number to add, in the people picker.
            ParticipantSource::Phones => tr("Phone number").into(),
        };
        Some(Person { source, id: suggestion.id, name, status: suggestion.status, detail })
    }

    /// A phone number as typed, or `None` where `term` does not read as one: at least three digits, and else only
    /// spaces, dashes, dots, brackets and a leading `+` ([module docs](self)).
    pub fn phone_number(term: &str) -> Option<Self> {
        let term = term.trim();
        let digits = term.chars().filter(char::is_ascii_digit).count();
        let rest = term.strip_prefix('+').unwrap_or(term);
        let readable = rest.chars().all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-' | '.' | '(' | ')' | '/'));
        (digits >= 3 && readable).then(|| Person {
            source: ParticipantSource::Phones,
            id: term.to_string(),
            name: term.to_string(),
            status: None,
            detail: tr("Phone number").into(),
        })
    }

    /// The line under the name: a user's id (or what else tells them apart), "Group", "Team", "Email" with the
    /// address where the name is not the address, a federated user's cloud id, "Phone number".
    pub fn detail(&self) -> &str {
        &self.detail
    }

    /// Whether this is one person with an account here, rather than a group, a team or an address.
    pub fn is_user(&self) -> bool {
        self.source == ParticipantSource::Users
    }

    fn is(&self, source: ParticipantSource, id: &str) -> bool {
        same(self.source, &self.id, source, id)
    }
}

/// The sources the server lets a conversation have: users always; groups and email addresses with
/// `invite-groups-and-mails`; teams with `circles-support`; users of other servers where federation invites
/// ([`TalkCapabilities::invites_federated_users`]); phone numbers where the account dials out
/// ([`TalkCapabilities::adds_phone_numbers`]), which the picker offers as typed.
pub fn sources(talk: &TalkCapabilities) -> Vec<ParticipantSource> {
    let mut sources = vec![ParticipantSource::Users];
    if talk.has("invite-groups-and-mails") {
        sources.extend([ParticipantSource::Groups, ParticipantSource::Emails]);
    }
    if talk.has("circles-support") {
        sources.push(ParticipantSource::Teams);
    }
    if talk.invites_federated_users() {
        sources.push(ParticipantSource::FederatedUsers);
    }
    if talk.adds_phone_numbers() {
        sources.push(ParticipantSource::Phones);
    }
    sources
}

/// A search to send: its number, to give back with the answer, and the term as typed, trimmed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    pub number: u64,
    pub term: String,
}

/// The picker's state ([module docs](self)).
#[derive(Clone, Debug, Default)]
pub struct Picker {
    /// The last answer, cut down, in the server's order.
    found: Vec<Person>,
    selected: Vec<Person>,
    hidden: HashSet<(ParticipantSource, String)>,
    searches: u64,
    /// Whether a search that reads as a phone number is offered as one.
    phones: bool,
    /// The newest search's term.
    term: String,
}

impl Picker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Offers a search that reads as a phone number as one ([module docs](self)).
    pub fn offer_phone_numbers(&mut self) {
        self.phones = true;
    }

    /// Never offers this one again: the account itself, or someone already in the conversation.
    pub fn hide(&mut self, source: ParticipantSource, id: &str) {
        self.hidden.insert((source, id.to_string()));
        self.found.retain(|person| !person.is(source, id));
    }

    /// Offers this one again: someone taken to add whom the server did not add (the next search finds them).
    pub fn unhide(&mut self, source: ParticipantSource, id: &str) {
        self.hidden.retain(|(hidden_source, hidden)| !same(*hidden_source, hidden, source, id));
    }

    fn is_hidden(&self, person: &Person) -> bool {
        self.hidden.iter().any(|(source, id)| person.is(*source, id))
    }

    /// A new search, replacing any before it: their answers are dropped from now on.
    pub fn search(&mut self, term: &str) -> Search {
        self.searches += 1;
        self.term = term.trim().to_string();
        Search { number: self.searches, term: self.term.clone() }
    }

    /// Whether search `number` is the newest, so its answer (or its failure) still counts.
    pub fn is_current(&self, number: u64) -> bool {
        number == self.searches
    }

    /// Takes the answer to search `number`; `false`, and nothing changes, when a newer search replaced it.
    pub fn answer(&mut self, number: u64, suggestions: Vec<PersonSuggestion>) -> bool {
        if !self.is_current(number) {
            return false;
        }
        let mut seen = HashSet::new();
        self.found = suggestions
            .into_iter()
            .filter_map(Person::from_suggestion)
            .chain(self.phones.then(|| Person::phone_number(&self.term)).flatten())
            .filter(|person| !self.is_hidden(person))
            .filter(|person| seen.insert((person.source, person.id.clone())))
            .collect();
        // Ranked as Go To ranks names (`quickpick`), so the same text finds people in the same order everywhere: the
        // whole name, its start or initials, a word's start, then the rest in the server's order (an address or a
        // phone number the server matched otherwise).
        let pattern = quickpick::Pattern::new(&self.term);
        if !pattern.is_empty() {
            self.found.sort_by_cached_key(|person| {
                let entry = quickpick::Entry::new(person.id.clone(), quickpick::Kind::Place, person.name.clone()).other_title(person.id.clone());
                // A phone number typed stays after the server's answer.
                (person.source == ParticipantSource::Phones, pattern.matches(&quickpick::Candidate::new(entry)).map_or(u8::MAX, |found| found.tier.rank()))
            });
        }
        true
    }

    /// Forgets the last answer (the search was emptied, and nothing is to be suggested).
    pub fn clear_results(&mut self) {
        self.searches += 1;
        self.term.clear();
        self.found.clear();
    }

    /// What to offer: the last answer without what is chosen.
    pub fn results(&self) -> Vec<&Person> {
        self.found.iter().filter(|person| !self.is_selected(person.source, &person.id)).collect()
    }

    pub fn selected(&self) -> &[Person] {
        &self.selected
    }

    pub fn is_selected(&self, source: ParticipantSource, id: &str) -> bool {
        self.selected.iter().any(|person| person.is(source, id))
    }

    /// Chooses the result at `index` (of [`Picker::results`]), and answers it.
    pub fn pick(&mut self, index: usize) -> Option<Person> {
        let person = self.results().get(index).map(|person| (*person).clone())?;
        self.selected.push(person.clone());
        Some(person)
    }

    /// Takes the result at `index` out for good, without choosing it: for adding someone at once, after which they
    /// are in the conversation and hidden.
    pub fn take(&mut self, index: usize) -> Option<Person> {
        let person = self.results().get(index).map(|person| (*person).clone())?;
        self.hide(person.source, &person.id);
        Some(person)
    }

    /// Takes a choice back; `false` if it was not chosen.
    pub fn remove(&mut self, source: ParticipantSource, id: &str) -> bool {
        let before = self.selected.len();
        self.selected.retain(|person| !person.is(source, id));
        self.selected.len() != before
    }

    /// Takes the last choice back (Backspace in an empty search).
    pub fn remove_last(&mut self) -> Option<Person> {
        self.selected.pop()
    }

    /// What the choice makes, or `None` while nothing is chosen.
    pub fn plan(&self) -> Option<Plan> {
        Plan::for_people(&self.selected)
    }
}

/// What a choice makes ([module docs](self)).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// A one-to-one with this user.
    OneToOne { user_id: String },
    /// A group conversation with these added.
    Group { members: Vec<Person> },
}

impl Plan {
    /// The plan for these people: `None` for nobody.
    pub fn for_people(people: &[Person]) -> Option<Self> {
        match people {
            [] => None,
            [only] if only.is_user() => Some(Plan::OneToOne { user_id: only.id.clone() }),
            many => Some(Plan::Group { members: many.to_vec() }),
        }
    }
}

/// A group conversation's name from its members: their names joined by commas, at most [`NAME_LIMIT`] characters
/// (cut at a name's end where one fits, else with an ellipsis).
pub fn group_name(people: &[Person]) -> String {
    let mut name = String::new();
    for person in people {
        let next = if name.is_empty() { person.name.clone() } else { format!("{name}, {}", person.name) };
        if next.chars().count() > NAME_LIMIT {
            if name.is_empty() {
                return next.chars().take(NAME_LIMIT - 1).chain(std::iter::once('…')).collect();
            }
            break;
        }
        name = next;
    }
    name
}

/// A conversation started, with those who could not be added and why.
#[derive(Debug)]
pub struct Started {
    pub conversation: Conversation,
    pub not_added: Vec<(Person, talk_api::Error)>,
}

/// Carries out a plan: the one-to-one, or the group conversation named `name` (else [`group_name`]) with each member
/// added. Making the conversation failing is the error; a member who cannot be added is in
/// [`Started::not_added`], and the rest are added all the same.
pub async fn start(client: &Client, plan: &Plan, name: &str) -> talk_api::Result<Started> {
    match plan {
        Plan::OneToOne { user_id } => {
            let new = NewConversation { room_type: ConversationType::OneToOne, invite: Some(user_id.clone()), room_name: None };
            Ok(Started { conversation: client.create_conversation(&IntentTicket::person(), &new).await?, not_added: Vec::new() })
        }
        Plan::Group { members } => {
            let conversation = new_group(client, name, members).await?;
            let mut not_added = Vec::new();
            for member in members {
                if let Err(error) = client.add_participant(&IntentTicket::person(), &conversation.token, &member.id, member.source).await {
                    not_added.push((member.clone(), error));
                }
            }
            // Fetched again, so it comes with its members (its participant count, its avatar).
            let conversation = client.conversation(&conversation.token).await.unwrap_or(conversation);
            Ok(Started { conversation, not_added })
        }
    }
}

async fn new_group(client: &Client, name: &str, members: &[Person]) -> talk_api::Result<Conversation> {
    let name = name.trim();
    let name = if name.is_empty() { group_name(members) } else { name.chars().take(NAME_LIMIT).collect() };
    let new = NewConversation { room_type: ConversationType::Group, invite: None, room_name: Some(name) };
    client.create_conversation(&IntentTicket::person(), &new).await
}

/// Joins an open conversation for good ([module docs](self)) and answers it as the account now sees it.
pub async fn join_open(client: &Client, token: &str) -> talk_api::Result<Conversation> {
    client.join_conversation(&IntentTicket::person(), token, true).await?;
    let _ = client.leave_conversation(&IntentTicket::person(), token).await;
    client.conversation(token).await
}

/// The line under an open conversation in Join Open Conversation: its description's first line, else what kind it
/// is.
pub fn open_line(conversation: &Conversation) -> String {
    let about = conversation.description.lines().next().unwrap_or_default().trim();
    if !about.is_empty() {
        return about.to_string();
    }
    if conversation.kind == ConversationType::Public {
        // Translators: under an open conversation without a description: public ones take guests with a link, group
        // ones only the server's users.
        tr("Public conversation").to_string()
    } else {
        tr("Group conversation").to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggestion(source: &str, id: &str, label: &str) -> PersonSuggestion {
        PersonSuggestion {
            id: id.into(),
            label: label.into(),
            source: source.into(),
            status: None,
            subline: String::new(),
            share_with_display_name_unique: String::new(),
        }
    }

    fn lab() -> Vec<PersonSuggestion> {
        vec![
            suggestion("users", "bob", "Bob"),
            suggestion("users", "carol", "Carol"),
            suggestion("groups", "admin", "admin"),
            suggestion("users", "admin", "admin"),
            suggestion("emails", "leon@example.com", "Leon Green (leon@example.com)"),
        ]
    }

    fn names(people: &[&Person]) -> Vec<String> {
        people.iter().map(|person| format!("{}:{}", person.source.as_str(), person.id)).collect()
    }

    #[test]
    fn people_are_read_with_the_line_under_their_name() {
        let mut bob = suggestion("users", "bob", "Bob");
        bob.share_with_display_name_unique = "bob@example.com".into();
        assert_eq!(Person::from_suggestion(bob).unwrap().detail(), "bob@example.com");
        assert_eq!(Person::from_suggestion(suggestion("users", "carol", "Carol")).unwrap().detail(), "carol");
        assert_eq!(Person::from_suggestion(suggestion("groups", "staff", "Staff")).unwrap().detail(), "Group");
        assert_eq!(Person::from_suggestion(suggestion("circles", "t1", "Team")).unwrap().detail(), "Team");
        let leon = Person::from_suggestion(suggestion("emails", "leon@example.com", "Leon Green (leon@example.com)")).unwrap();
        assert_eq!((leon.name.as_str(), leon.detail()), ("Leon Green", "Email · leon@example.com"));
        let typed = Person::from_suggestion(suggestion("emails", "new@example.org", "new@example.org")).unwrap();
        assert_eq!((typed.name.as_str(), typed.detail()), ("new@example.org", "Email"));
        assert_eq!(Person::from_suggestion(suggestion("lookup", "x", "X")), None);
        assert_eq!(Person::from_suggestion(suggestion("users", "", "Nobody")), None);
        assert_eq!(Person::from_suggestion(suggestion("users", "dave", "")).unwrap().name, "dave");
    }

    #[test]
    fn answers_are_cut_down_to_what_can_be_added() {
        let mut picker = Picker::new();
        picker.hide(ParticipantSource::Users, "carol");
        let search = picker.search("  a ");
        assert_eq!(search.term, "a");
        let mut answer = lab();
        answer.push(suggestion("users", "bob", "Bob again"));
        answer.push(suggestion("lookup", "someone", "Someone"));
        assert!(picker.answer(search.number, answer));
        // One letter matches only at the start of a word, so Bob and Leon (an "a" only inside "example") keep the
        // server's order after the names that start with it.
        assert_eq!(names(&picker.results()), ["groups:admin", "users:admin", "users:bob", "emails:leon@example.com"], "ranked by name as Go To ranks it, the server's order within a tier");
        assert_eq!(picker.results()[2].name, "Bob", "the first of a person's answers is kept");
        let search = picker.search("gr");
        assert!(picker.answer(search.number, vec![suggestion("users", "agnes", "Agnes Rask"), suggestion("users", "groe", "Grete Østergaard")]));
        assert_eq!(names(&picker.results()), ["users:groe", "users:agnes"], "the start of a name before initials elsewhere");
    }

    #[test]
    fn a_federated_participant_is_hidden_whatever_scheme_the_search_names() {
        // In the conversation as the invitation named them (with `http://`, the lab's); typed without it, the
        // autocomplete answers what was typed.
        let mut picker = Picker::new();
        picker.hide(ParticipantSource::FederatedUsers, "ann@http://home.example.org");
        let search = picker.search("ann@home");
        assert!(picker.answer(search.number, vec![suggestion("remotes", "Ann@home.example.org/", "ann"), suggestion("remotes", "bo@home.example.org", "bo")]));
        assert_eq!(names(&picker.results()), ["federated_users:bo@home.example.org"]);
        picker.unhide(ParticipantSource::FederatedUsers, "ann@home.example.org");
        let search = picker.search("ann@home");
        assert!(picker.answer(search.number, vec![suggestion("remotes", "ann@home.example.org", "ann")]));
        assert_eq!(names(&picker.results()), ["federated_users:ann@home.example.org"], "offered again");
    }

    #[test]
    fn a_search_that_reads_as_a_phone_number_is_offered_as_one_where_the_server_dials_out() {
        for number in ["+45 12 34 56 78", "(030) 123-4567", "112", "+1.555.0100"] {
            let phone = Person::phone_number(number).unwrap_or_else(|| panic!("{number} is a phone number"));
            assert_eq!((phone.source, phone.id.as_str(), phone.detail()), (ParticipantSource::Phones, number, "Phone number"));
        }
        for not in ["12", "bob", "+45 bob", "1+2+3", "", "45+"] {
            assert_eq!(Person::phone_number(not), None, "{not}");
        }

        let mut picker = Picker::new();
        let search = picker.search("+45 1234");
        assert!(picker.answer(search.number, Vec::new()));
        assert!(picker.results().is_empty(), "not without dial-out");

        picker.offer_phone_numbers();
        let search = picker.search(" +45 1234 ");
        assert!(picker.answer(search.number, vec![suggestion("users", "bob", "Bob")]));
        assert_eq!(names(&picker.results()), ["users:bob", "phones:+45 1234"], "after the server's answer");
        picker.pick(1);
        assert_eq!(picker.plan(), Some(Plan::Group { members: vec![Person::phone_number("+45 1234").unwrap()] }), "a phone is a group");
        let search = picker.search("bob");
        assert!(picker.answer(search.number, vec![suggestion("users", "bob", "Bob")]));
        assert_eq!(names(&picker.results()), ["users:bob"]);
    }

    #[test]
    fn a_federated_user_is_read_by_cloud_id_and_makes_a_group() {
        let alice = Person::from_suggestion(suggestion("remotes", "alice@other.example", "Alice")).unwrap();
        assert_eq!((alice.source, alice.detail()), (ParticipantSource::FederatedUsers, "alice@other.example"));
        assert!(!alice.is_user());
        assert!(matches!(Plan::for_people(std::slice::from_ref(&alice)), Some(Plan::Group { .. })));
    }

    #[test]
    fn a_stale_answer_is_dropped() {
        let mut picker = Picker::new();
        let first = picker.search("b");
        let second = picker.search("bo");
        assert!(picker.answer(second.number, vec![suggestion("users", "bob", "Bob")]));
        assert!(!picker.is_current(first.number) && picker.is_current(second.number));
        assert!(!picker.answer(first.number, lab()));
        assert_eq!(names(&picker.results()), ["users:bob"]);
        let emptied = picker.search("");
        picker.clear_results();
        assert!(!picker.answer(emptied.number, lab()), "clearing replaces the search on its way too");
        assert!(picker.results().is_empty());
    }

    #[test]
    fn choosing_moves_from_the_results_and_back() {
        let mut picker = Picker::new();
        let search = picker.search("");
        picker.answer(search.number, lab());
        assert_eq!(picker.pick(1).unwrap().id, "carol");
        assert_eq!(picker.pick(0).unwrap().id, "bob");
        assert_eq!(picker.pick(99), None);
        assert_eq!(names(&picker.results()), ["groups:admin", "users:admin", "emails:leon@example.com"]);
        assert_eq!(picker.selected().iter().map(|person| person.id.as_str()).collect::<Vec<_>>(), ["carol", "bob"]);
        // A new answer still leaves the chosen out of the results.
        let search = picker.search("o");
        picker.answer(search.number, lab());
        assert_eq!(picker.results().len(), 3);
        assert!(picker.remove(ParticipantSource::Users, "carol"));
        assert!(!picker.remove(ParticipantSource::Users, "carol"));
        assert_eq!(names(&picker.results())[0], "users:carol", "taken back, offered again in the answer's order");
        assert_eq!(picker.remove_last().unwrap().id, "bob");
        assert!(picker.selected().is_empty());
    }

    #[test]
    fn taking_hides_for_good() {
        let mut picker = Picker::new();
        let search = picker.search("");
        picker.answer(search.number, lab());
        assert_eq!(picker.take(0).unwrap().id, "bob");
        assert!(picker.selected().is_empty());
        let search = picker.search("");
        picker.answer(search.number, lab());
        assert_eq!(names(&picker.results())[0], "users:carol");
    }

    #[test]
    fn someone_not_added_is_offered_again() {
        let mut picker = Picker::new();
        let search = picker.search("");
        picker.answer(search.number, lab());
        let taken = picker.take(0).unwrap();
        picker.unhide(taken.source, &taken.id);
        let search = picker.search("");
        picker.answer(search.number, lab());
        assert_eq!(names(&picker.results())[0], "users:bob");
    }

    #[test]
    fn one_user_is_a_one_to_one_and_anything_else_a_group() {
        let person = |source: &str, id: &str| Person::from_suggestion(suggestion(source, id, id)).unwrap();
        assert_eq!(Plan::for_people(&[]), None);
        assert_eq!(Plan::for_people(&[person("users", "bob")]), Some(Plan::OneToOne { user_id: "bob".into() }));
        for alone in [person("groups", "staff"), person("circles", "t1"), person("emails", "a@example.org")] {
            assert!(matches!(Plan::for_people(std::slice::from_ref(&alone)), Some(Plan::Group { members }) if members == [alone.clone()]));
        }
        let two = [person("users", "bob"), person("users", "carol")];
        assert!(matches!(Plan::for_people(&two), Some(Plan::Group { members }) if members.len() == 2));
        let mut picker = Picker::new();
        let search = picker.search("");
        picker.answer(search.number, lab());
        picker.pick(0);
        assert_eq!(picker.plan(), Some(Plan::OneToOne { user_id: "bob".into() }));
    }

    #[test]
    fn a_groups_name_is_its_members_within_talks_limit() {
        let person = |name: &str| Person::from_suggestion(suggestion("users", name, name)).unwrap();
        assert_eq!(group_name(&[person("Bob"), person("Carol"), person("Leon")]), "Bob, Carol, Leon");
        assert_eq!(group_name(&[]), "");
        let long = "x".repeat(200);
        let name = group_name(&[person("Bob"), person(&long), person(&long)]);
        assert_eq!(name, format!("Bob, {long}"), "cut where a name ends");
        let longer = "é".repeat(300);
        let name = group_name(&[person(&longer)]);
        assert_eq!(name.chars().count(), NAME_LIMIT);
        assert!(name.ends_with('…'));
    }
}
