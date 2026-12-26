//! Go To's places (docs/palette.md, "People and conversations"): conversations and people, as entries for the engine.
//!
//! 1. **The pattern of message mode:** local conversations and people match at once; the server's people are appended
//!    below after a pause ([`server_people`]), nothing moving under the selection. A row that matched by its members
//!    says why on its second line ([`why_line`]).
//! 2. **One person, one row:** a person and their one-to-one are one row, the one-to-one's; someone the app knows (a
//!    member of a conversation it has seen) without a one-to-one is a row of their own ([`person_id`]), whose Enter
//!    opens an empty composer for them.
//! 3. **No flood:** a person's row does not bring their groups; a single name never matches by members.
//! 4. **Two names find both:** a group's members it has seen ([`Members`]) are matched for two words or more.
//! 5. **Same names told apart:** rows with the same name show the user id on their second line.
//! 6. **Archived lower and marked:** an archived conversation ranks a tier lower.
//!
//! Breakout rooms are reached from their main conversation and have no row, as in the list.

use super::{conversation_id, person_id};
use crate::i18n::{fill, tr};
use crate::people::Person;
use crate::settings_rows::{SettingId, SettingRow};
use quickpick::{fold, Entry, Hit, Kind, Why};
use std::collections::{HashMap, HashSet};
use talk_api::conversations::{Conversation, ConversationType};
use talk_api::participants::{Participant, ParticipantSource};

/// Someone with an account here, seen in a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    pub user: String,
    pub name: String,
    /// Their status as the participants were fetched with (`online`, `away`, ...), for the presence dot.
    pub status: Option<String>,
}

/// The members of the conversations the app has seen this session (opened, or their details shown), by account and
/// token: two accounts may have a conversation of one token (a federated pair), each with its own members. The app
/// does not fetch participants to search, so a group whose members it has not seen matches by its name alone.
#[derive(Clone, Debug, Default)]
pub struct Members {
    by_conversation: HashMap<(String, String), Vec<Member>>,
    /// The statuses the server's people search told last, by account and user: newer than a conversation's
    /// participants.
    found: HashMap<(String, String), Option<String>>,
}

impl Members {
    /// The participants of `token` on `account` as just fetched: the users among them, the account itself left out.
    pub fn remember(&mut self, account: &str, token: &str, participants: &[Participant], own_user: &str) {
        let members = participants
            .iter()
            .filter(|participant| participant.actor_type == "users" && participant.actor_id != own_user)
            .map(|participant| Member {
                user: participant.actor_id.clone(),
                name: if participant.display_name.is_empty() { participant.actor_id.clone() } else { participant.display_name.clone() },
                status: participant.status.clone(),
            })
            .collect();
        self.by_conversation.insert((account.to_string(), token.to_string()), members);
    }

    /// The members seen of `account`'s conversation `token`.
    pub fn of(&self, account: &str, token: &str) -> &[Member] {
        self.by_conversation.get(&(account.to_string(), token.to_string())).map_or(&[], Vec::as_slice)
    }

    /// Everyone seen on `account`, each once, by user id.
    pub fn people(&self, account: &str) -> Vec<&Member> {
        let mut seen = HashSet::new();
        let mut people: Vec<&Member> = self.by_conversation.iter().filter(|((kept, _), _)| kept == account).flat_map(|(_, members)| members).collect();
        people.sort_by(|left, right| left.user.cmp(&right.user));
        people.retain(|member| seen.insert(member.user.as_str()));
        people
    }

    /// The users `account`'s server's people search found, with their statuses as it told them.
    pub fn found(&mut self, account: &str, people: &[Person]) {
        for person in people.iter().filter(|person| person.source == ParticipantSource::Users) {
            self.found.insert((account.to_string(), person.id.clone()), person.status.clone());
        }
    }

    /// Someone's status on `account`, as last told (the server's search, else a conversation's participants), for
    /// the presence dot on their row in Go To.
    pub fn status_of(&self, account: &str, user: &str) -> Option<&str> {
        if let Some(status) = self.found.get(&(account.to_string(), user.to_string())) {
            return status.as_deref();
        }
        self.by_conversation.iter().filter(|((kept, _), _)| kept == account).flat_map(|(_, members)| members).find(|member| member.user == user).and_then(|member| member.status.as_deref())
    }

    pub fn clear(&mut self) {
        self.by_conversation.clear();
        self.found.clear();
    }
}

/// The places: each conversation with a row of its own, and each person seen without a one-to-one.
#[derive(Clone, Debug, Default)]
pub struct Places {
    pub entries: Vec<Entry>,
    /// The people who have a row (a one-to-one or their own), by their id (`person_id`, the account and the user),
    /// so the server's people do not add them again.
    pub users: HashSet<String>,
    /// Each row that is one person's (a one-to-one, or someone seen) with their user id, by entry id: what tells
    /// it apart from a same name found later on the server ([`told_apart`]).
    pub owners: HashMap<String, String>,
}

/// Whether a conversation has a row: breakout rooms do not.
fn listed(conversation: &Conversation) -> bool {
    conversation.breakout_parent().is_none()
}

/// A conversation's entry. Its members are matched for two words or more; archived, it ranks a tier lower.
pub fn conversation_entry(account: &str, conversation: &Conversation, members: &[Member]) -> Entry {
    let terms: Vec<&str> = if conversation.kind == ConversationType::OneToOne { Vec::new() } else { members.iter().map(|member| member.name.as_str()).collect() };
    Entry::new(conversation_id(account, &conversation.token), Kind::Place, conversation.display_name.clone()).terms(terms).rank_offset(u8::from(conversation.is_archived))
}

/// The places for `conversations` (module docs).
pub fn places<'a>(account: &str, conversations: impl IntoIterator<Item = &'a Conversation>, own_user: &str, members: &Members) -> Places {
    let mut entries = Vec::new();
    // Each entry's user, where it is one person's: for telling same names apart.
    let mut users_of: Vec<Option<String>> = Vec::new();
    let mut users = HashSet::new();
    for conversation in conversations.into_iter().filter(|conversation| listed(conversation)) {
        let user = (conversation.kind == ConversationType::OneToOne).then(|| conversation.name.clone());
        if let Some(user) = &user {
            users.insert(user.clone());
        }
        entries.push(conversation_entry(account, conversation, members.of(account, &conversation.token)));
        users_of.push(user);
    }
    for member in members.people(account) {
        if member.user == own_user || users.contains(&member.user) {
            continue;
        }
        users.insert(member.user.clone());
        entries.push(Entry::new(person_id(account, &member.user), Kind::Place, member.name.clone()));
        users_of.push(Some(member.user.clone()));
    }
    tell_apart(&mut entries, &users_of);
    let owners = entries.iter().zip(users_of).filter_map(|(entry, user)| Some((entry.id.clone(), user?))).collect();
    let users = users.iter().map(|user| person_id(account, user)).collect();
    Places { entries, users, owners }
}

/// Rows with the same name show the user id on their second line, where they are one person's.
fn tell_apart(entries: &mut [Entry], users: &[Option<String>]) {
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        by_name.entry(fold(&entry.title).as_string()).or_default().push(index);
    }
    for indices in by_name.values().filter(|indices| indices.len() > 1) {
        for index in indices {
            if let Some(user) = &users[*index] {
                entries[*index].detail = Some(user.clone());
            }
        }
    }
}

/// The rows shown that a person found later on the server shares a name with (the server's Jens Hansen under the
/// one-to-one's), with the user id each shows from now on, so the two are told apart at once rather than at the next
/// opening. Only rows that are one person's and show no line yet.
pub fn told_apart(shown: &[&Entry], late: &[Entry], owners: &HashMap<String, String>) -> Vec<(String, String)> {
    let names: HashSet<String> = late.iter().map(|entry| fold(&entry.title).as_string()).collect();
    shown
        .iter()
        .filter(|entry| entry.detail.is_none() && names.contains(&fold(&entry.title).as_string()))
        .filter_map(|entry| Some((entry.id.clone(), owners.get(&entry.id)?.clone())))
        .collect()
}

/// What → or Tab offers on a row (docs/palette.md, "Actions on a picked row"), five at most, Enter's first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    /// A conversation: Open.
    Open,
    /// A person: Chat, their one-to-one, or an empty composer where there is none.
    Chat,
    Call,
    VideoCall,
    Details,
    /// Message mode narrowed to the conversation.
    SearchHere,
    /// The conversations both are in, in the same window.
    ConversationsWith,
    /// Message mode narrowed to the person's messages.
    MessagesFrom,
}

/// A row's actions: a conversation's, or a person's for a one-to-one (the person's row, point 2) and for someone
/// without one. Calls only where one can be started or joined now (`allowed::call`: not in a read-only conversation
/// or the lobby), so a person without a one-to-one has none: the conversation is made with the first message, never
/// from the list. Commands and settings have none.
pub fn row_actions(conversation: Option<&Conversation>, person: bool) -> Vec<RowAction> {
    let calls = |conversation: &Conversation| {
        if crate::allowed::call(conversation).usable() {
            vec![RowAction::Call, RowAction::VideoCall]
        } else {
            Vec::new()
        }
    };
    match conversation {
        Some(conversation) if conversation.kind == ConversationType::OneToOne => {
            [vec![RowAction::Chat], calls(conversation), vec![RowAction::ConversationsWith, RowAction::MessagesFrom]].concat()
        }
        Some(conversation) => [vec![RowAction::Open], calls(conversation), vec![RowAction::Details, RowAction::SearchHere]].concat(),
        None if person => vec![RowAction::Chat, RowAction::ConversationsWith, RowAction::MessagesFrom],
        None => Vec::new(),
    }
}

/// The conversations `user` is in with `account`, as far as the app knows: their one-to-one, and each listed
/// conversation whose members it has seen this session holding them. In the list's order.
pub fn conversations_with<'a>(account: &str, user: &str, conversations: impl IntoIterator<Item = &'a Conversation>, members: &Members) -> Vec<&'a Conversation> {
    conversations
        .into_iter()
        .filter(|conversation| listed(conversation))
        .filter(|conversation| {
            if conversation.kind == ConversationType::OneToOne {
                conversation.name == user
            } else {
                members.of(account, &conversation.token).iter().any(|member| member.user == user)
            }
        })
        .collect()
}

/// The groups whose members the app has not seen, the most recently active first, `limit` at most: those Conversations
/// with Anna asks about.
pub fn members_unseen<'a>(account: &str, conversations: impl IntoIterator<Item = &'a Conversation>, members: &Members, limit: usize) -> Vec<&'a Conversation> {
    let mut unseen: Vec<&Conversation> = conversations
        .into_iter()
        .filter(|conversation| listed(conversation) && matches!(conversation.kind, ConversationType::Group | ConversationType::Public))
        .filter(|conversation| members.of(account, &conversation.token).is_empty())
        .collect();
    unseen.sort_by(|left, right| right.last_activity.cmp(&left.last_activity).then(left.token.cmp(&right.token)));
    unseen.truncate(limit);
    unseen
}

/// The settings Go To finds (`settings_rows`): each row the app shows now (`shown`, which only the app can tell), its
/// title as the row has it on this desktop, the English title matched too, its keywords, and its page as the line
/// under it, after its group where the title says little alone ("Colour" says "Top Bar Icon · Appearance").
pub fn settings<'a>(rows: impl IntoIterator<Item = &'a SettingRow>, on_plasma: bool, shown: impl Fn(SettingId) -> bool) -> Vec<Entry> {
    rows.into_iter()
        .filter(|row| shown(row.id))
        .map(|row| {
            let detail = match row.group(on_plasma) {
                Some(group) => format!("{group} · {}", row.page.title()),
                None => row.page.title().to_string(),
            };
            Entry::new(super::setting_id(row.id.key()), Kind::Setting, row.title(on_plasma)).other_title(row.english(on_plasma)).keywords(row.keywords()).detail(detail)
        })
        .collect()
}

/// `account`'s server's people for a search, as entries to append: users only (a group or a team is not somewhere to
/// go), without those already shown (by `person_id`). Each says who they are on the second line, as the people
/// picker does.
pub fn server_people(account: &str, found: &[Person], shown: &HashSet<String>) -> Vec<Entry> {
    found
        .iter()
        .filter(|person| person.source == ParticipantSource::Users && !shown.contains(&person_id(account, &person.id)))
        .map(|person| Entry::new(person_id(account, &person.id), Kind::Place, person.name.clone()).detail(person.detail()))
        .collect()
}

/// Why a row matched, where not by its name: "Anna Berg is in it".
pub fn why_line(hit: &Hit) -> Option<String> {
    let Some(Why::Terms(indices)) = hit.matched.as_ref().map(|matched| &matched.why) else { return None };
    let names: Vec<&str> = indices.iter().filter_map(|index| hit.entry.terms.get(*index)).map(String::as_str).collect();
    match names.as_slice() {
        [] => None,
        // Translators: the second line of a conversation found in Go To by a member's name. {name} is the member.
        [name] => Some(fill(tr("{name} is in it"), &[("name", name)])),
        // Translators: the second line of a conversation found in Go To by two members' names.
        [name, other, ..] => Some(fill(tr("{name} and {other} are in it"), &[("name", name), ("other", other)])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use quickpick::{Candidate, Query, Ranker, Store};

    fn conversation(token: &str, kind: u8, name: &str, display: &str, archived: bool) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": kind, "name": name, "displayName": display, "participantType": 3,
            "lastActivity": 1, "isArchived": archived, "permissions": 502
        }))
        .unwrap()
    }

    fn participant(user: &str, name: &str) -> Participant {
        serde_json::from_value(serde_json::json!({
            "attendeeId": 1, "actorType": "users", "actorId": user, "displayName": name, "participantType": 3
        }))
        .unwrap()
    }

    #[test]
    fn a_persons_status_is_the_newest_told() {
        let mut members = Members::default();
        let away: Participant = serde_json::from_value(serde_json::json!({
            "attendeeId": 1, "actorType": "users", "actorId": "anna", "displayName": "Anna", "participantType": 3, "status": "away"
        }))
        .unwrap();
        members.remember("me@cloud", "plan", &[away, participant("bo", "Bo")], "me");
        assert_eq!(members.status_of("me@cloud", "anna"), Some("away"));
        assert_eq!(members.status_of("me@cloud", "bo"), None);
        let found = Person::from_suggestion(serde_json::from_value(serde_json::json!({"id": "anna", "label": "Anna", "source": "users", "status": {"status": "dnd"}})).unwrap()).unwrap();
        members.found("me@cloud", &[found]);
        assert_eq!(members.status_of("me@cloud", "anna"), Some("dnd"), "the server's search is newer");
        // Another account's anna is someone else.
        assert_eq!(members.status_of("me@work", "anna"), None);
        members.clear();
        assert_eq!(members.status_of("me@cloud", "anna"), None);
    }

    fn ranked(places: &Places, text: &str) -> Vec<(String, Option<String>)> {
        let candidates: Vec<Candidate> = places.entries.iter().cloned().map(Candidate::new).collect();
        let store = Store::new();
        Ranker::new(&store, std::time::SystemTime::UNIX_EPOCH).rank(&Query::parse(text), &candidates).iter().map(|hit| (hit.entry.title.clone(), why_line(hit))).collect()
    }

    #[test]
    fn rows_offer_their_actions() {
        let mut group = conversation("plan", 2, "", "Planning", false);
        let mut one_to_one = conversation("anna", 1, "anna", "Anna Berg", false);
        group.can_start_call = true;
        one_to_one.can_start_call = true;
        let note = conversation("note", 6, "", "Note to self", false);
        use RowAction::*;
        assert_eq!(row_actions(Some(&group), false), [Open, Call, VideoCall, Details, SearchHere]);
        assert_eq!(row_actions(Some(&one_to_one), false), [Chat, Call, VideoCall, ConversationsWith, MessagesFrom]);
        // Where no call can be started (Note to self), no calls.
        assert_eq!(row_actions(Some(&note), false), [Open, Details, SearchHere]);
        // Where the call cannot be joined now or ever: a read-only conversation, the lobby.
        let mut read_only = group.clone();
        read_only.read_only = 1;
        assert_eq!(row_actions(Some(&read_only), false), [Open, Details, SearchHere]);
        let mut lobby = group.clone();
        lobby.lobby_state = 1;
        assert_eq!(row_actions(Some(&lobby), false), [Open, Details, SearchHere]);
        // Someone without a one-to-one: no calls, as nothing is made from the list.
        assert_eq!(row_actions(None, true), [Chat, ConversationsWith, MessagesFrom]);
        assert!(row_actions(None, false).is_empty());
    }

    #[test]
    fn conversations_with_someone_are_their_one_to_one_and_the_groups_seen_with_them() {
        let list = [
            conversation("anna", 1, "anna", "Anna Berg", false),
            conversation("bo", 1, "bo", "Bo Ågård", false),
            conversation("plan", 2, "", "Planning", false),
            conversation("lunch", 3, "", "Lunch", false),
        ];
        let mut members = Members::default();
        members.remember("me@cloud", "plan", &[participant("anna", "Anna Berg"), participant("bo", "Bo Ågård")], "me");
        members.remember("me@cloud", "lunch", &[participant("bo", "Bo Ågård")], "me");
        // The same token on another account, with its own members: not these.
        members.remember("me@work", "lunch", &[participant("anna", "Anna Holm")], "me");
        let tokens = |user: &str| conversations_with("me@cloud", user, &list, &members).iter().map(|conversation| conversation.token.clone()).collect::<Vec<_>>();
        assert_eq!(tokens("anna"), ["anna", "plan"]);
        assert_eq!(tokens("bo"), ["bo", "plan", "lunch"]);
        assert!(tokens("cy").is_empty());
        // The groups not seen yet are asked about; one-to-ones never.
        let mut more = list.to_vec();
        more.push(conversation("team", 2, "", "Team", false));
        let unseen: Vec<&str> = members_unseen("me@cloud", &more, &members, 5).iter().map(|conversation| conversation.token.as_str()).collect();
        assert_eq!(unseen, ["team"]);
        assert!(members_unseen("me@cloud", &more, &members, 0).is_empty());
    }

    fn fixture() -> Places {
        let list = [
            conversation("anna", 1, "anna", "Anna Berg", false),
            conversation("plan", 2, "", "Planning", false),
            conversation("old", 2, "", "Old planning", true),
            conversation("lunch", 3, "", "Lunch", false),
        ];
        let mut members = Members::default();
        members.remember("me@cloud", "plan", &[participant("anna", "Anna Berg"), participant("bo", "Bo Ågård"), participant("me", "Me")], "me");
        members.remember("me@cloud", "lunch", &[participant("carl", "Carl Holm"), participant("anna2", "Anna Berg")], "me");
        places("me@cloud", &list, "me", &members)
    }

    #[test]
    fn one_person_is_one_row() {
        let places = fixture();
        let titles: Vec<&str> = places.entries.iter().map(|entry| entry.title.as_str()).collect();
        assert_eq!(titles, ["Anna Berg", "Planning", "Old planning", "Lunch", "Anna Berg", "Bo Ågård", "Carl Holm"], "Anna's one-to-one is her row; the other Anna is someone else");
        assert!(places.entries[4].id.starts_with("person:"));
        assert!(places.users.contains(&person_id("me@cloud", "anna")) && places.users.contains(&person_id("me@cloud", "bo")));
        assert!(!places.entries.iter().any(|entry| entry.title == "Me"));
    }

    #[test]
    fn same_names_are_told_apart_by_user_id() {
        let places = fixture();
        assert_eq!(places.entries[0].detail.as_deref(), Some("anna"));
        assert_eq!(places.entries[4].detail.as_deref(), Some("anna2"));
        assert_eq!(places.entries[5].detail, None);
    }

    #[test]
    fn a_name_alone_does_not_bring_the_groups_but_two_names_do() {
        let places = fixture();
        assert_eq!(ranked(&places, "anna").iter().map(|(title, _)| title.as_str()).collect::<Vec<_>>(), ["Anna Berg", "Anna Berg"]);
        let found = ranked(&places, "anna bo");
        assert_eq!(found, [("Planning".to_string(), Some("Anna Berg and Bo Ågård are in it".to_string()))]);
        assert_eq!(ranked(&places, "aagaard"), [("Bo Ågård".to_string(), None)], "the Danish letters both ways");
    }

    #[test]
    fn archived_is_a_tier_lower() {
        let places = fixture();
        assert_eq!(ranked(&places, "plan").iter().map(|(title, _)| title.as_str()).collect::<Vec<_>>(), ["Planning", "Old planning"]);
        assert_eq!(places.entries[2].rank_offset, 1);
    }

    #[test]
    fn a_same_name_found_on_the_server_tells_the_row_shown_apart() {
        let list = [conversation("jens", 1, "jens", "Jens Hansen", false), conversation("bo", 1, "bo", "Bo Ågård", false)];
        let places = places("me@cloud", &list, "me", &Members::default());
        let suggestion = Person::from_suggestion(serde_json::from_value(serde_json::json!({"id": "jens2", "label": "Jens Hansen", "source": "users"})).unwrap()).unwrap();
        let late = server_people("me@cloud", &[suggestion], &places.users);
        let shown: Vec<&Entry> = places.entries.iter().collect();
        // The one-to-one gets its user id; Bo's name is another.
        assert_eq!(told_apart(&shown, &late, &places.owners), [(conversation_id("me@cloud", "jens"), "jens".to_string())]);
        assert!(told_apart(&shown, &[], &places.owners).is_empty());
    }

    #[test]
    fn the_servers_people_are_users_not_shown_yet() {
        let suggestion = |id: &str, label: &str, source: &str| -> Person {
            Person::from_suggestion(serde_json::from_value(serde_json::json!({"id": id, "label": label, "source": source})).unwrap()).unwrap()
        };
        let found = [suggestion("anna", "Anna Berg", "users"), suggestion("dora", "Dora Lund", "users"), suggestion("staff", "Staff", "groups")];
        let entries = server_people("me@cloud", &found, &fixture().users);
        assert_eq!(entries.iter().map(|entry| entry.title.as_str()).collect::<Vec<_>>(), ["Dora Lund"]);
        assert_eq!(entries[0].id, person_id("me@cloud", "dora"));
    }

    #[test]
    fn settings_carry_their_page_and_keywords() {
        use crate::settings_rows::{rows_on, Platform};
        let all = settings(rows_on(Platform::Linux), false, |_| true);
        assert_eq!(all.len(), rows_on(Platform::Linux).count());
        let sign_out = all.iter().find(|entry| entry.id == "set:sign-out").expect("Sign Out is a setting");
        assert_eq!(sign_out.kind, Kind::Setting);
        assert_eq!(sign_out.title, "Sign Out…");
        assert_eq!(sign_out.detail.as_deref(), Some("Account"));
        assert!(sign_out.keywords.iter().any(|keyword| keyword == "log out"));
        let detail = |key: &str, plasma: bool| settings(rows_on(Platform::Linux), plasma, |_| true).into_iter().find(|entry| entry.id == key).and_then(|entry| entry.detail);
        assert_eq!(detail("set:top-bar-icon-colour", false).as_deref(), Some("Top Bar Icon · Appearance"), "a title that says little alone has its group");
        assert_eq!(detail("set:top-bar-icon-colour", true).as_deref(), Some("System Tray Icon · Appearance"));
        assert_eq!(detail("set:call-sound", false).as_deref(), Some("Sounds · Notifications"));
        let none = settings(rows_on(Platform::Linux), false, |id| id.key() != "sign-out");
        assert!(none.iter().all(|entry| entry.id != "set:sign-out"), "a row that does not show now is left out");
    }
}
