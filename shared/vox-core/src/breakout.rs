//! A conversation's breakout rooms as the apps show them (SPEC.md, "Breakout rooms"): who is where, whether they
//! are open, which rooms ask for help, the moderator's draft of who goes where, what the account's place offers, and
//! when a call follows the rooms opening and closing.
//!
//! **Who can be placed:** users who are not moderators. Moderators are in every room already, and Talk places
//! nobody else (guests, groups and teams stay in the parent). The draft follows the same rule, so the apps never
//! send an assignment the server refuses.
//!
//! **Whether the rooms are open** is read from the rooms themselves where the list has one: a breakout room's lobby is
//! on exactly while its rooms are closed (Talk refuses to change it by hand), and opening or closing posts a message
//! in each room, so an incremental list brings the rooms. It does not bring the parent, whose status changes without
//! any activity there; the parent's own status counts only where the list has none of its rooms ([`rooms_open`]).
//!
//! **Following the rooms.** With the High Performance Backend, Talk moves calls itself (`switchto`). The internal
//! signaling has nothing of the kind, so [`Follower`] reads the same moves off the conversation list: a
//! participant's call in a parent whose rooms just opened goes to their room, and a call in a breakout room whose
//! rooms just closed goes back. Only the change counts, as with `switchto`: a call joined while the rooms are open
//! stays where it was joined, and a moderator is never moved into a room. Closing turns each room's lobby on, which
//! takes everyone but its moderators out of the room's call before the list shows the rooms closed: a call that
//! ended so, without this client leaving ([`Follower::ended`]), still goes back to the parent when the next lists
//! show the close, for a minute and while no other call has begun.

use talk_api::IntentTicket;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};
use talk_api::breakout::{AttendeeMap, BreakoutRoomMode, BreakoutRoomStatus, MAX_ROOMS, MIN_ROOMS};
use talk_api::conversations::Conversation;
use talk_api::participants::Participant;
use talk_api::Client;

use crate::i18n::{fill, to_translate, tr};

/// The ways a moderator fills the rooms, in the order the apps list them: each with its name and a line on what it
/// does.
pub const MODES: [(BreakoutRoomMode, &str, &str); 3] = [
    // Translators: how participants are put in breakout rooms, with a line under each: at random, by the moderator,
    // or each picks one.
    (BreakoutRoomMode::Automatic, to_translate("Automatic"), to_translate("Spread evenly at random")),
    (BreakoutRoomMode::Manual, to_translate("Manual"), to_translate("You choose who goes where")),
    (BreakoutRoomMode::Free, to_translate("Free"), to_translate("Each participant picks a room")),
];

/// A mode's name, translated.
pub fn mode_label(mode: BreakoutRoomMode) -> &'static str {
    MODES.iter().find(|(known, _, _)| *known == mode).map(|(_, label, _)| tr(label)).unwrap_or(tr("Unknown mode"))
}

/// A room's name before the rooms are made (Room 1, Room 2), counted from 1.
pub fn draft_room_name(number: u32) -> String {
    // Translators: a breakout room's name before the rooms are made: Room 1, Room 2.
    fill(tr("Room {number}"), &[("number", &number)])
}

/// The parent, its rooms and everyone in them as the server has them now; before rooms are configured, the parent's
/// participants alone, for a draft.
pub async fn fetch(client: &Client, parent: &str) -> talk_api::Result<BreakoutRooms> {
    let conversation = client.conversation(parent).await?;
    if conversation.has_breakout_rooms() {
        let rooms = client.breakout_rooms(parent).await?;
        let participants = client.breakout_room_participants(parent).await?;
        Ok(BreakoutRooms::new(&conversation, &rooms, &participants))
    } else {
        let participants = client.participants(parent, false).await?;
        Ok(BreakoutRooms::new(&conversation, &[], &participants))
    }
}

/// Makes the rooms look like the draft's changes ([`BreakoutRooms::changes`]): the moves in one attendee map, then
/// each removal from a room.
pub async fn apply(client: &Client, parent: &str, changes: &Changes) -> talk_api::Result<()> {
    if !changes.assignments.is_empty() {
        client.apply_breakout_assignments(&IntentTicket::person(), parent, &changes.assignments).await?;
    }
    for (room, attendee_id) in &changes.removals {
        client.remove_attendee(&IntentTicket::person(), room, *attendee_id).await?;
    }
    Ok(())
}

/// One breakout room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Room {
    pub token: String,
    pub name: String,
    pub assistance_requested: bool,
}

/// Someone in the parent, and the room they are in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Person {
    /// Their attendee id in the parent: what the attendee map takes.
    pub attendee_id: i64,
    pub actor_type: String,
    pub actor_id: String,
    pub name: String,
    pub moderator: bool,
    /// The breakout room they are in, and their attendee id there; `None` in none. Always `None` for moderators,
    /// who are in every room.
    pub room: Option<(String, i64)>,
}

impl Person {
    /// Whether they can be put into a room ([module docs](self)).
    pub fn placeable(&self) -> bool {
        !self.moderator && self.actor_type == "users"
    }

    pub fn room_token(&self) -> Option<&str> {
        self.room.as_ref().map(|(token, _)| token.as_str())
    }
}

/// A parent's breakout rooms and who is where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BreakoutRooms {
    pub parent: String,
    pub mode: BreakoutRoomMode,
    pub status: BreakoutRoomStatus,
    /// In the order they were made, which is the order the attendee map counts them in.
    pub rooms: Vec<Room>,
    /// Everyone in the parent but groups and teams, by name.
    pub people: Vec<Person>,
}

impl BreakoutRooms {
    /// From the parent, its rooms (`Client::breakout_rooms`) and everyone in them (`Client::breakout_room_participants`).
    /// Rooms of another parent are left out.
    pub fn new(parent: &Conversation, rooms: &[Conversation], participants: &[Participant]) -> Self {
        let mut own_rooms: Vec<&Conversation> = rooms.iter().filter(|room| room.breakout_parent() == Some(parent.token.as_str())).collect();
        own_rooms.sort_by_key(|room| room.id);
        let rooms: Vec<Room> = own_rooms
            .iter()
            .map(|room| Room { token: room.token.clone(), name: room.display_name.clone(), assistance_requested: room.assistance_requested() })
            .collect();
        let in_parent = |participant: &&Participant| participant.room_token.is_empty() || participant.room_token == parent.token;
        let mut people: Vec<Person> = participants
            .iter()
            .filter(in_parent)
            .filter(|participant| !participant.is_collective())
            .map(|participant| {
                let moderator = participant.participant_type.is_moderator();
                let room = (!moderator)
                    .then(|| {
                        participants.iter().find(|entry| {
                            entry.actor_type == participant.actor_type
                                && entry.actor_id == participant.actor_id
                                && rooms.iter().any(|room| room.token == entry.room_token)
                        })
                    })
                    .flatten()
                    .map(|entry| (entry.room_token.clone(), entry.attendee_id));
                Person {
                    attendee_id: participant.attendee_id,
                    actor_type: participant.actor_type.clone(),
                    actor_id: participant.actor_id.clone(),
                    name: participant.name().to_string(),
                    moderator,
                    room,
                }
            })
            .collect();
        people.sort_by(|left, right| left.name.to_lowercase().cmp(&right.name.to_lowercase()).then(left.attendee_id.cmp(&right.attendee_id)));
        BreakoutRooms { parent: parent.token.clone(), mode: parent.breakout_room_mode, status: parent.breakout_room_status, rooms, people }
    }

    /// Whether the parent has rooms configured; before, the people alone are known, for a draft.
    pub fn configured(&self) -> bool {
        self.mode != BreakoutRoomMode::NotConfigured
    }

    pub fn started(&self) -> bool {
        self.configured() && self.status == BreakoutRoomStatus::Started
    }

    /// A room's number in the attendee map.
    pub fn index_of(&self, token: &str) -> Option<u32> {
        self.rooms.iter().position(|room| room.token == token).map(|index| index as u32)
    }

    /// Who is in a room, moderators aside.
    pub fn members(&self, token: &str) -> Vec<&Person> {
        self.people.iter().filter(|person| person.room_token() == Some(token)).collect()
    }

    /// Who could be in a room and is in none.
    pub fn unplaced(&self) -> Vec<&Person> {
        self.people.iter().filter(|person| person.placeable() && person.room.is_none()).collect()
    }

    /// The rooms asking a moderator for help.
    pub fn asking_for_help(&self) -> Vec<&Room> {
        self.rooms.iter().filter(|room| room.assistance_requested).collect()
    }

    /// Who is where now, as a draft to change.
    pub fn draft(&self) -> Draft {
        let mut draft = Draft::new(self.mode, self.rooms.len() as u32);
        for person in self.people.iter().filter(|person| person.placeable()) {
            if let Some(index) = person.room_token().and_then(|token| self.index_of(token)) {
                draft.assign(person.attendee_id, Some(index));
            }
        }
        draft
    }

    /// What it takes to make the rooms look like `draft`: an attendee map for those it moves (Talk leaves out whom
    /// the map does not name), and the room and attendee id of each person it takes out of a room, as a map cannot.
    pub fn changes(&self, draft: &Draft) -> Changes {
        let mut changes = Changes::default();
        for person in self.people.iter().filter(|person| person.placeable()) {
            let now = person.room_token().and_then(|token| self.index_of(token));
            match (now, draft.room_of(person.attendee_id)) {
                (now, Some(wanted)) if now != Some(wanted) => {
                    changes.assignments.insert(person.attendee_id, wanted);
                }
                (Some(_), None) => {
                    if let Some((token, attendee_id)) = &person.room {
                        changes.removals.push((token.clone(), *attendee_id));
                    }
                }
                _ => {}
            }
        }
        changes
    }
}

/// What applying a draft takes ([`BreakoutRooms::changes`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Changes {
    pub assignments: AttendeeMap,
    /// A breakout room's token, and the attendee id to remove from it.
    pub removals: Vec<(String, i64)>,
}

impl Changes {
    pub fn is_empty(&self) -> bool {
        self.assignments.is_empty() && self.removals.is_empty()
    }
}

/// The moderator's plan: how many rooms, how they are filled, and who goes where.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    mode: BreakoutRoomMode,
    amount: u32,
    assignments: BTreeMap<i64, u32>,
}

impl Draft {
    /// `amount` is kept between [`MIN_ROOMS`] and [`MAX_ROOMS`].
    pub fn new(mode: BreakoutRoomMode, amount: u32) -> Self {
        Draft { mode, amount: amount.clamp(MIN_ROOMS, MAX_ROOMS), assignments: BTreeMap::new() }
    }

    pub fn mode(&self) -> BreakoutRoomMode {
        self.mode
    }

    pub fn amount(&self) -> u32 {
        self.amount
    }

    pub fn set_mode(&mut self, mode: BreakoutRoomMode) {
        self.mode = mode;
    }

    /// Fewer rooms drop the assignments to those that go.
    pub fn set_amount(&mut self, amount: u32) {
        self.amount = amount.clamp(MIN_ROOMS, MAX_ROOMS);
        let amount = self.amount;
        self.assignments.retain(|_, room| *room < amount);
    }

    /// Puts an attendee (by their attendee id in the parent) into a room, or into none. A room past the last is
    /// ignored.
    pub fn assign(&mut self, attendee_id: i64, room: Option<u32>) {
        match room {
            Some(room) if room < self.amount => {
                self.assignments.insert(attendee_id, room);
            }
            Some(_) => {}
            None => {
                self.assignments.remove(&attendee_id);
            }
        }
    }

    pub fn room_of(&self, attendee_id: i64) -> Option<u32> {
        self.assignments.get(&attendee_id).copied()
    }

    /// How many are assigned to a room.
    pub fn count(&self, room: u32) -> usize {
        self.assignments.values().filter(|assigned| **assigned == room).count()
    }

    /// The attendee map to configure the rooms with: the assignments in manual mode, else none (Talk ignores it).
    pub fn attendee_map(&self) -> AttendeeMap {
        if self.mode == BreakoutRoomMode::Manual {
            self.assignments.clone()
        } else {
            AttendeeMap::new()
        }
    }
}

/// What the account's place offers, for a banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    /// In a breakout room while its parent's rooms are open: ask for help (participants), go back to the parent.
    InRoom { parent: String, moderator: bool, asking_for_help: bool },
    /// A participant in a parent whose rooms are open: their own room, or, picking freely, none until they choose.
    ParentOpen { own_room: Option<String>, free: bool },
    /// Nothing to show.
    Elsewhere,
}

/// What the bar over a conversation says and offers for the account's place ([`Place::banner`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Banner {
    pub title: &'static str,
    /// Asking a moderator for help, or taking the request back: a participant in a room.
    pub help: Option<&'static str>,
    /// Going on: back to the main room, to one's own room, or choosing one.
    pub go: Option<&'static str>,
}

impl Place {
    /// The bar's words and buttons; none where the place shows nothing.
    pub fn banner(&self) -> Option<Banner> {
        match self {
            Place::InRoom { moderator, asking_for_help, .. } => Some(Banner {
                title: if *asking_for_help { tr("You asked a moderator for help") } else { tr("You are in a breakout room") },
                // Translators: the bar in a breakout room: asking for help calls a moderator to the room.
                help: (!moderator).then(|| if *asking_for_help { tr("Withdraw Request") } else { tr("Ask for Help") }),
                go: Some(tr("Back to Main Room")),
            }),
            Place::ParentOpen { own_room, free } => Some(if own_room.is_some() || *free {
                Banner {
                    // Translators: the bar in the main conversation while its breakout rooms are open.
                    title: tr("Breakout rooms are open"),
                    help: None,
                    go: Some(if own_room.is_some() { tr("Go to Your Room") } else { tr("Choose a Room") }),
                }
            } else {
                Banner { title: tr("Breakout rooms are open; you stay in the main room"), help: None, go: None }
            }),
            Place::Elsewhere => None,
        }
    }
}

/// Whether `parent`'s rooms are open, as the list tells ([module docs](self)): by the lobby of its newest room in the
/// list, else by its own status; `None` when the list knows of no rooms there.
pub fn rooms_open(parent: &str, list: &[&Conversation]) -> Option<bool> {
    let newest_room = list.iter().filter(|room| room.breakout_parent() == Some(parent)).max_by_key(|room| room.last_activity);
    match newest_room {
        Some(room) => Some(!room.lobby_on()),
        None => list.iter().find(|candidate| candidate.token == parent).filter(|parent| parent.has_breakout_rooms()).map(|parent| parent.breakout_rooms_started()),
    }
}

/// Where `conversation` puts the account, given every conversation it is in (the list, `conversation` among them).
pub fn place<'a>(conversation: &Conversation, conversations: impl IntoIterator<Item = &'a Conversation>) -> Place {
    let list: Vec<&Conversation> = conversations.into_iter().collect();
    if let Some(parent) = conversation.breakout_parent() {
        return if !conversation.lobby_on() {
            Place::InRoom {
                parent: parent.to_string(),
                moderator: conversation.participant_type.is_moderator(),
                asking_for_help: conversation.assistance_requested(),
            }
        } else {
            Place::Elsewhere
        };
    }
    let open = conversation.has_breakout_rooms() && rooms_open(&conversation.token, &list).unwrap_or(false);
    if open && !conversation.participant_type.is_moderator() {
        return Place::ParentOpen {
            own_room: own_room(&conversation.token, &list).map(str::to_string),
            free: conversation.breakout_room_mode == BreakoutRoomMode::Free,
        };
    }
    Place::Elsewhere
}

/// The breakout room of `parent` the account is in as a participant (moderators are in all of them, as moderators).
fn own_room<'a>(parent: &str, list: &[&'a Conversation]) -> Option<&'a str> {
    let mut rooms = list.iter().filter(|room| room.breakout_parent() == Some(parent) && !room.participant_type.is_moderator());
    let room = rooms.next()?;
    rooms.next().is_none().then_some(room.token.as_str())
}

/// A call to move: leave `from`'s, join `to`'s.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    pub from: String,
    pub to: String,
}

/// Reads the moves `switchto` would make off successive conversation lists ([module docs](self)).
#[derive(Clone, Debug, Default)]
pub struct Follower {
    /// Each parent's rooms open or not, as last seen.
    open: HashMap<String, bool>,
    /// The call that ended without this client leaving, and when: a breakout room's, as its lobby came on.
    ended: Option<(String, Instant)>,
}

/// How long a call ended by the server still follows its rooms closing ([module docs](self)): the list that shows
/// the close comes with Client Push at once, and without it within a poll.
const ENDED_FOLLOWS: Duration = Duration::from_secs(60);

impl Follower {
    /// `token`'s call ended without this client leaving ([module docs](self)).
    pub fn ended(&mut self, token: &str) {
        self.ended = Some((token.to_string(), Instant::now()));
    }

    /// The calls to move, given the list as it is now and the conversations whose call the account is in.
    pub fn observe<'a>(&mut self, conversations: impl IntoIterator<Item = &'a Conversation>, calls: &[String]) -> Vec<Move> {
        let ended = self.ended.take().filter(|(_, at)| at.elapsed() < ENDED_FOLLOWS && calls.is_empty());
        let calls: Vec<String> = match &ended {
            Some((token, _)) => vec![token.clone()],
            None => calls.to_vec(),
        };
        let list: Vec<&Conversation> = conversations.into_iter().collect();
        let mut opened = Vec::new();
        let mut closed = Vec::new();
        let mut parents: Vec<&str> = list
            .iter()
            .filter_map(|conversation| conversation.breakout_parent().or(conversation.has_breakout_rooms().then_some(conversation.token.as_str())))
            .collect();
        parents.sort_unstable();
        parents.dedup();
        for parent in parents {
            let Some(now) = rooms_open(parent, &list) else { continue };
            match (self.open.insert(parent.to_string(), now), now) {
                (Some(false), true) => opened.push(parent),
                (Some(true), false) => closed.push(parent),
                _ => {}
            }
        }
        let mut moves = Vec::new();
        for call in &calls {
            let Some(conversation) = list.iter().find(|conversation| &conversation.token == call) else { continue };
            if opened.contains(&call.as_str()) && !conversation.participant_type.is_moderator() && ended.is_none() {
                if let Some(room) = own_room(call, &list) {
                    moves.push(Move { from: call.clone(), to: room.to_string() });
                }
            } else if let Some(parent) = conversation.breakout_parent().filter(|parent| closed.contains(parent)) {
                moves.push(Move { from: call.clone(), to: parent.to_string() });
            }
        }
        // Kept until a list shows its room's rooms closed, or its minute is over.
        if moves.is_empty() {
            self.ended = ended;
        }
        moves
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conversation(id: i64, token: &str, participant_type: u8, extra: serde_json::Value) -> Conversation {
        let mut value = json!({"id": id, "token": token, "type": 2, "displayName": token, "participantType": participant_type, "lastActivity": 1});
        for (key, field) in extra.as_object().unwrap() {
            value[key] = field.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    fn parent(participant_type: u8, mode: u8, status: u8) -> Conversation {
        conversation(10, "parent", participant_type, json!({"breakoutRoomMode": mode, "breakoutRoomStatus": status}))
    }

    /// A breakout room of "parent": its status (2 asks for help), and its lobby on unless `open`.
    fn room(id: i64, token: &str, participant_type: u8, status: u8) -> Conversation {
        open_room(id, token, participant_type, status, false)
    }

    fn open_room(id: i64, token: &str, participant_type: u8, status: u8, open: bool) -> Conversation {
        conversation(id, token, participant_type, json!({"objectType": "room", "objectId": "parent", "breakoutRoomStatus": status, "lobbyState": if open { 0 } else { 1 }}))
    }

    fn participant(attendee_id: i64, actor_type: &str, actor_id: &str, participant_type: u8, room: &str) -> Participant {
        serde_json::from_value(json!({
            "attendeeId": attendee_id, "actorType": actor_type, "actorId": actor_id, "displayName": actor_id,
            "participantType": participant_type, "roomToken": room
        }))
        .unwrap()
    }

    /// Alice moderates; bob is in room one, carol in none, a group is in the parent, and a room of another parent
    /// came along.
    fn rooms() -> BreakoutRooms {
        let rooms = vec![room(12, "two", 1, 0), room(11, "one", 1, 2), conversation(13, "stray", 1, json!({"objectType": "room", "objectId": "other"}))];
        let participants = vec![
            participant(1, "users", "alice", 1, "parent"),
            participant(2, "users", "bob", 3, "parent"),
            participant(3, "users", "carol", 3, "parent"),
            participant(4, "groups", "staff", 3, "parent"),
            participant(5, "guests", "visitor", 4, "parent"),
            participant(21, "users", "alice", 1, "one"),
            participant(22, "users", "bob", 3, "one"),
            participant(31, "users", "alice", 1, "two"),
        ];
        BreakoutRooms::new(&parent(1, 2, 1), &rooms, &participants)
    }

    #[test]
    fn who_is_where() {
        let rooms = rooms();
        let tokens: Vec<&str> = rooms.rooms.iter().map(|room| room.token.as_str()).collect();
        assert_eq!(tokens, vec!["one", "two"], "in the order they were made, without the stray");
        assert!(rooms.configured() && rooms.started());
        assert_eq!(rooms.index_of("two"), Some(1));
        let names: Vec<&str> = rooms.people.iter().map(|person| person.name.as_str()).collect();
        assert_eq!(names, vec!["alice", "bob", "carol", "visitor"], "no group");
        assert_eq!(rooms.members("one").iter().map(|person| person.attendee_id).collect::<Vec<_>>(), vec![2]);
        assert!(rooms.members("two").is_empty(), "moderators are not counted as members");
        assert_eq!(rooms.unplaced().iter().map(|person| person.attendee_id).collect::<Vec<_>>(), vec![3], "the guest cannot be placed");
        assert_eq!(rooms.asking_for_help().iter().map(|room| room.token.as_str()).collect::<Vec<_>>(), vec!["one"]);
        assert_eq!(rooms.people[1].room, Some(("one".to_string(), 22)));
    }

    #[test]
    fn a_draft_starts_from_who_is_where_and_says_what_to_change() {
        let rooms = rooms();
        let mut draft = rooms.draft();
        assert_eq!((draft.mode(), draft.amount()), (BreakoutRoomMode::Manual, 2));
        assert_eq!(draft.room_of(2), Some(0));
        assert!(rooms.changes(&draft).is_empty(), "nothing changed yet");

        draft.assign(3, Some(1));
        draft.assign(2, Some(1));
        let changes = rooms.changes(&draft);
        assert_eq!(changes.assignments, [(2, 1), (3, 1)].into_iter().collect());
        assert!(changes.removals.is_empty());

        draft.assign(2, None);
        let changes = rooms.changes(&draft);
        assert_eq!(changes.assignments, [(3, 1)].into_iter().collect());
        assert_eq!(changes.removals, vec![("one".to_string(), 22)], "taken out of a room by its own attendee id");
    }

    #[test]
    fn a_draft_keeps_to_its_rooms() {
        let mut draft = Draft::new(BreakoutRoomMode::Manual, 0);
        assert_eq!(draft.amount(), MIN_ROOMS);
        draft.set_amount(99);
        assert_eq!(draft.amount(), MAX_ROOMS);
        draft.set_amount(3);
        draft.assign(7, Some(2));
        draft.assign(8, Some(0));
        draft.assign(9, Some(3));
        assert_eq!(draft.room_of(9), None, "no fourth room");
        assert_eq!((draft.count(0), draft.count(2)), (1, 1));
        draft.set_amount(2);
        assert_eq!(draft.room_of(7), None, "its room went");
        assert_eq!(draft.attendee_map(), [(8, 0)].into_iter().collect());
        draft.set_mode(BreakoutRoomMode::Automatic);
        assert!(draft.attendee_map().is_empty(), "only manual mode sends a map");
    }

    #[test]
    fn places() {
        let open = parent(3, 2, 1);
        let mine = open_room(11, "one", 3, 0, true);
        assert_eq!(place(&mine, [&open, &mine]), Place::InRoom { parent: "parent".into(), moderator: false, asking_for_help: false });
        let asking = open_room(11, "one", 3, 2, true);
        assert!(matches!(place(&asking, [&open, &asking]), Place::InRoom { asking_for_help: true, .. }));
        assert_eq!(place(&open, [&open, &mine]), Place::ParentOpen { own_room: Some("one".into()), free: false });
        let free = parent(3, 3, 1);
        assert_eq!(place(&free, [&free]), Place::ParentOpen { own_room: None, free: true }, "no room yet: the parent's status");
        let closed = room(11, "one", 3, 0);
        assert_eq!(place(&closed, [&open, &closed]), Place::Elsewhere, "a closed room offers nothing");
        assert_eq!(place(&open, [&open, &closed]), Place::Elsewhere, "the room's lobby outranks a parent the list has not brought again");
        assert_eq!(place(&parent(3, 2, 0), [&parent(3, 2, 0), &mine]), Place::ParentOpen { own_room: Some("one".into()), free: false });
        assert_eq!(place(&parent(1, 2, 1), [&mine]), Place::Elsewhere, "moderators manage, they are not sent");
    }

    #[test]
    fn calls_follow_the_rooms_opening_and_closing() {
        let mut follower = Follower::default();
        let calls = vec!["parent".to_string()];
        let closed = room(11, "one", 3, 0);
        let opened = open_room(11, "one", 3, 0, true);
        assert!(follower.observe([&parent(3, 2, 0), &closed], &calls).is_empty(), "the first list is the baseline");
        // An incremental list brings the room, whose lobby went, and not the parent, as it was.
        assert_eq!(follower.observe([&parent(3, 2, 0), &opened], &calls), vec![Move { from: "parent".into(), to: "one".into() }]);
        assert!(follower.observe([&parent(3, 2, 1), &opened], &calls).is_empty(), "once");

        let in_room = vec!["one".to_string()];
        assert_eq!(follower.observe([&parent(3, 2, 1), &closed], &in_room), vec![Move { from: "one".into(), to: "parent".into() }]);
        assert!(follower.observe([&parent(3, 2, 0), &closed], &in_room).is_empty(), "a closed room is not left twice");
    }

    #[test]
    fn a_call_the_rooms_closing_ended_still_goes_back() {
        let mut follower = Follower::default();
        let in_room = vec!["one".to_string()];
        let open = open_room(11, "one", 3, 0, true);
        follower.observe([&parent(3, 2, 1), &open], &in_room);
        // The room's lobby took this client out of its call before any list showed the rooms closed.
        follower.ended("one");
        assert!(follower.observe([&parent(3, 2, 1), &open], &[]).is_empty(), "a list from before the close");
        assert_eq!(follower.observe([&parent(3, 2, 0), &room(11, "one", 3, 0)], &[]), vec![Move { from: "one".into(), to: "parent".into() }]);
        assert!(follower.observe([&parent(3, 2, 0), &room(11, "one", 3, 0)], &[]).is_empty(), "once");

        // Another call begun since stays where it is.
        let mut busy = Follower::default();
        busy.observe([&parent(3, 2, 1), &open], &in_room);
        busy.ended("one");
        let other = vec!["elsewhere".to_string()];
        assert!(busy.observe([&parent(3, 2, 0), &room(11, "one", 3, 0)], &other).is_empty());

        // An ended call in the parent does not go into a room as the rooms open.
        let mut parent_call = Follower::default();
        parent_call.observe([&parent(3, 2, 0), &room(11, "one", 3, 0)], &["parent".to_string()]);
        parent_call.ended("parent");
        assert!(parent_call.observe([&parent(3, 2, 1), &open], &[]).is_empty());
    }

    #[test]
    fn some_calls_stay() {
        let mut follower = Follower::default();
        let calls = vec!["parent".to_string()];
        // Already open when first seen: joined while open, so it stays.
        assert!(follower.observe([&parent(3, 2, 1), &open_room(11, "one", 3, 0, true)], &calls).is_empty());
        // A moderator is in every room and goes to none.
        let mut moderator = Follower::default();
        moderator.observe([&parent(1, 2, 0), &room(11, "one", 1, 0)], &calls);
        assert!(moderator.observe([&parent(1, 2, 1), &open_room(11, "one", 1, 0, true)], &calls).is_empty());
        // Picking freely: no room yet, nowhere to go; the parent's own status is all there is.
        let mut free = Follower::default();
        free.observe([&parent(3, 3, 0)], &calls);
        assert!(free.observe([&parent(3, 3, 1)], &calls).is_empty());
        // Not in the call: nothing moves.
        let mut idle = Follower::default();
        idle.observe([&parent(3, 2, 0), &room(11, "one", 3, 0)], &[]);
        assert!(idle.observe([&parent(3, 2, 1), &open_room(11, "one", 3, 0, true)], &[]).is_empty());
    }

    #[test]
    fn the_newest_room_says_whether_they_are_open() {
        let stale = open_room(11, "one", 1, 0, true);
        let mut fresh = room(12, "two", 1, 0);
        fresh.last_activity = 5;
        assert_eq!(rooms_open("parent", &[&parent(1, 2, 1), &stale, &fresh]), Some(false));
        assert_eq!(rooms_open("parent", &[&parent(1, 2, 1)]), Some(true));
        assert_eq!(rooms_open("parent", &[&conversation(10, "parent", 1, json!({}))]), None, "no rooms configured");
    }

    #[test]
    fn the_banner_says_what_the_place_offers() {
        let room = Place::InRoom { parent: "parent".into(), moderator: false, asking_for_help: false }.banner().unwrap();
        assert_eq!((room.title, room.help, room.go), ("You are in a breakout room", Some("Ask for Help"), Some("Back to Main Room")));
        let asking = Place::InRoom { parent: "parent".into(), moderator: false, asking_for_help: true }.banner().unwrap();
        assert_eq!((asking.title, asking.help), ("You asked a moderator for help", Some("Withdraw Request")));
        assert_eq!(Place::InRoom { parent: "parent".into(), moderator: true, asking_for_help: false }.banner().unwrap().help, None, "moderators ask nobody");
        assert_eq!(Place::ParentOpen { own_room: Some("one".into()), free: false }.banner().unwrap().go, Some("Go to Your Room"));
        assert_eq!(Place::ParentOpen { own_room: None, free: true }.banner().unwrap().go, Some("Choose a Room"));
        let staying = Place::ParentOpen { own_room: None, free: false }.banner().unwrap();
        assert_eq!((staying.title, staying.go), ("Breakout rooms are open; you stay in the main room", None));
        assert_eq!(Place::Elsewhere.banner(), None);
        assert_eq!(mode_label(BreakoutRoomMode::Free), "Free");
        assert_eq!(draft_room_name(2), "Room 2");
    }
}
