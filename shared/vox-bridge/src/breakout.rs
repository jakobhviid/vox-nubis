//! Breakout rooms on the Mac (ROADMAP.md, M3, step 8; docs/mac-design.md, "Breakout Rooms"): the moderator's
//! sheet (make the rooms, place people, open and close them, message them all, see who asks for help, rename and
//! remove them) and the participant's bar (go to one's room, back to the main room, ask for help), as Linux's dialog
//! and banner have them.
//!
//! **The rules are the core's** (`vox_core::breakout`): who can be placed, the draft and what applying it takes, the
//! modes, what the account's place offers and the bar's words; who may manage them is `vox_core::allowed::Here`. Each
//! change is followed by the list's fetch, so the rows and the bar follow; a failure comes back in the core's words.
//! Calls moving with the rooms come with the Mac's calls (step 12).

use talk_api::IntentTicket;
use std::collections::HashMap;

use talk_api::breakout::{BreakoutRoomMode, MAX_ROOMS, MIN_ROOMS};
use talk_api::conversations::Conversation as Room;
use vox_core::breakout::{self, BreakoutRooms, Draft, Place, MODES};
use vox_core::failure::Action;
use vox_core::i18n::tr;

use crate::account::Account;
use crate::details::ready_session;
use crate::failure::worded;
use crate::{cancellable, BridgeError};

/// How the rooms are filled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum RoomMode {
    /// Spread evenly at random.
    Automatic,
    /// The moderator places each person.
    Manual,
    /// Each participant picks a room.
    Free,
}

impl From<RoomMode> for BreakoutRoomMode {
    fn from(mode: RoomMode) -> Self {
        match mode {
            RoomMode::Automatic => BreakoutRoomMode::Automatic,
            RoomMode::Manual => BreakoutRoomMode::Manual,
            RoomMode::Free => BreakoutRoomMode::Free,
        }
    }
}

impl RoomMode {
    fn of(mode: BreakoutRoomMode) -> Self {
        match mode {
            BreakoutRoomMode::Manual => RoomMode::Manual,
            BreakoutRoomMode::Free => RoomMode::Free,
            _ => RoomMode::Automatic,
        }
    }
}

/// A mode as the sheet offers it: its name and a line on what it does.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ModeChoice {
    pub mode: RoomMode,
    pub label: String,
    pub about: String,
}

/// The modes, in the order the sheet lists them (`vox_core::breakout::MODES`).
#[uniffi::export]
pub fn breakout_modes() -> Vec<ModeChoice> {
    MODES.iter().map(|(mode, label, about)| ModeChoice { mode: RoomMode::of(*mode), label: tr(label).to_string(), about: tr(about).to_string() }).collect()
}

/// How many rooms may be made, at least and at most.
#[uniffi::export]
pub fn breakout_room_limits() -> Vec<u32> {
    vec![MIN_ROOMS, MAX_ROOMS]
}

/// A room's name before the rooms are made: Room 1, Room 2 (`number` from 1).
#[uniffi::export]
pub fn breakout_draft_room_name(number: u32) -> String {
    breakout::draft_room_name(number)
}

/// One breakout room.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BreakoutRoom {
    pub token: String,
    pub name: String,
    /// Who is in it, moderators aside, by name.
    pub members: Vec<String>,
    pub asking_for_help: bool,
}

/// Someone who can be placed in a room: a user who is not a moderator.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BreakoutPerson {
    pub attendee_id: i64,
    pub name: String,
    /// The room they are in, by its place in `rooms` (from 0); none for none.
    pub room: Option<u32>,
}

/// A parent's breakout rooms as the moderator's sheet shows them.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BreakoutState {
    pub parent: String,
    /// Rooms are made; before, `people` alone is known, for a draft.
    pub configured: bool,
    /// The rooms are open: participants are in them.
    pub started: bool,
    pub mode: RoomMode,
    pub mode_label: String,
    pub rooms: Vec<BreakoutRoom>,
    pub people: Vec<BreakoutPerson>,
}

impl BreakoutState {
    fn of(rooms: &BreakoutRooms) -> Self {
        let draft = rooms.draft();
        BreakoutState {
            parent: rooms.parent.clone(),
            configured: rooms.configured(),
            started: rooms.started(),
            mode: RoomMode::of(rooms.mode),
            mode_label: breakout::mode_label(rooms.mode).to_string(),
            rooms: rooms
                .rooms
                .iter()
                .map(|room| BreakoutRoom {
                    token: room.token.clone(),
                    name: room.name.clone(),
                    members: rooms.members(&room.token).iter().map(|person| person.name.clone()).collect(),
                    asking_for_help: room.assistance_requested,
                })
                .collect(),
            people: rooms
                .people
                .iter()
                .filter(|person| person.placeable())
                .map(|person| BreakoutPerson { attendee_id: person.attendee_id, name: person.name.clone(), room: draft.room_of(person.attendee_id) })
                .collect(),
        }
    }
}

/// Where the bar's go button takes the account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum BreakoutGo {
    /// Back to the main room.
    Parent { token: String },
    /// To the account's own room.
    Room { token: String },
    /// A room to pick among the parent's (picking freely).
    Choose { parent: String },
}

/// The bar over a breakout room, or over a main room whose rooms are open (`vox_core::breakout::Place`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BreakoutBanner {
    pub title: String,
    /// Ask for Help or Withdraw Request: a participant in a room.
    pub help: Option<String>,
    pub asking_for_help: bool,
    pub go: Option<String>,
    pub go_to: Option<BreakoutGo>,
}

impl BreakoutBanner {
    fn of(token: &str, place: &Place) -> Option<Self> {
        let banner = place.banner()?;
        let go_to = match place {
            Place::InRoom { parent, .. } => Some(BreakoutGo::Parent { token: parent.clone() }),
            Place::ParentOpen { own_room: Some(room), .. } => Some(BreakoutGo::Room { token: room.clone() }),
            Place::ParentOpen { own_room: None, free: true } => Some(BreakoutGo::Choose { parent: token.to_string() }),
            Place::ParentOpen { .. } | Place::Elsewhere => None,
        };
        Some(BreakoutBanner {
            title: banner.title.to_string(),
            help: banner.help.map(str::to_string),
            asking_for_help: matches!(place, Place::InRoom { asking_for_help: true, .. }),
            go: banner.go.map(str::to_string),
            go_to,
        })
    }
}

impl Account {
    /// After a change to the rooms: the list fetched, so its rows and the bars follow.
    fn rooms_changed(&self) {
        self.driver.list_touched();
        self.driver.refresh();
    }

    /// A conversation the server answered with, held in the list until its next fetch brings it, so it can be opened
    /// at once (a breakout room the list does not have yet).
    fn hold(&self, conversation: Room) {
        self.driver.answer(conversation);
    }

    /// The account's place for `conversation`, against the list.
    fn place_of(&self, conversation: &Room) -> Place {
        let list = self.driver.list();
        breakout::place(conversation, list.all().filter(|known| known.token != conversation.token).chain([conversation]))
    }

    /// Runs a moderator's change of `parent`'s rooms, then fetches the list.
    async fn change_rooms<Output: Send + 'static>(
        &self,
        work: impl std::future::Future<Output = talk_api::Result<Output>> + Send + 'static,
    ) -> Result<Output, BridgeError> {
        let result = cancellable(None, async move { work.await.map_err(|error| worded(Action::BreakoutRooms, error)) }).await;
        self.rooms_changed();
        result
    }
}

#[uniffi::export]
impl Account {
    // The participant's bar.

    /// The bar for the account's place in a conversation, from the list; none where it shows nothing. A participant
    /// picking a room freely has no room in the list to tell when the rooms open, and the list's update does not
    /// bring the main room again when they do, so for them the conversation is fetched first (as Linux's bar does).
    pub async fn breakout_banner(&self, token: String) -> Result<Option<BreakoutBanner>, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.breakout_banner(token)).await,
        };
        let Some(mut conversation) = self.driver.conversation(&token) else { return Ok(None) };
        let free = conversation.breakout_room_mode == BreakoutRoomMode::Free && !conversation.participant_type.is_moderator();
        if free {
            let session = ready_session(&self.driver).await?;
            let asked = token.clone();
            if let Ok(fresh) = cancellable(None, async move { Ok(session.client.conversation(&asked).await?) }).await {
                conversation = fresh;
            }
        }
        Ok(BreakoutBanner::of(&token, &self.place_of(&conversation)))
    }

    /// Asks a moderator to come to the breakout room, or takes the request back.
    pub async fn set_asking_for_help(&self, token: String, asking: bool) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.set_asking_for_help(token, asking)).await,
        };
        let session = ready_session(&self.driver).await?;
        let room = cancellable(None, async move {
            let answer = if asking { session.client.request_assistance(&IntentTicket::person(), &token).await } else { session.client.reset_assistance(&IntentTicket::person(), &token).await };
            answer.map_err(|error| worded(Action::AskForHelp, error))
        })
        .await?;
        self.hold(room);
        Ok(())
    }

    /// The rooms of `parent` to pick from, picking freely.
    pub async fn breakout_room_choices(&self, parent: String) -> Result<Vec<BreakoutRoom>, BridgeError> {
        let session = ready_session(&self.driver).await?;
        let rooms = cancellable(None, async move {
            session.client.breakout_rooms(&parent).await.map_err(|error| worded(Action::BreakoutRooms, error))
        })
        .await?;
        Ok(rooms
            .into_iter()
            .map(|room| BreakoutRoom { asking_for_help: room.assistance_requested(), token: room.token, name: room.display_name, members: Vec::new() })
            .collect())
    }

    /// Picking freely: moves the account into `target`, one of `parent`'s rooms. The room's token, to open.
    pub async fn switch_breakout_room(&self, parent: String, target: String) -> Result<String, BridgeError> {
        let session = ready_session(&self.driver).await?;
        let joined = cancellable(None, async move {
            session.client.switch_breakout_room(&IntentTicket::person(), &parent, &target).await.map_err(|error| worded(Action::JoinRoom, error))
        })
        .await?;
        let token = joined.token.clone();
        self.hold(joined);
        Ok(token)
    }

    /// Makes sure the list has a conversation the account is in (a breakout room it was just put in), fetching it
    /// where the list does not have it yet, so it can be opened.
    pub async fn hold_conversation(&self, token: String) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.hold_conversation(token)).await,
        };
        if self.driver.conversation(&token).is_some() {
            return Ok(());
        }
        let session = ready_session(&self.driver).await?;
        let conversation = cancellable(None, async move {
            session.client.conversation(&token).await.map_err(|error| worded(Action::OpenConversation, error))
        })
        .await?;
        self.hold(conversation);
        Ok(())
    }

    // The moderator's sheet.

    /// `parent`'s rooms and who is where, as the server has them now.
    pub async fn breakout_rooms(&self, parent: String) -> Result<BreakoutState, BridgeError> {
        let session = ready_session(&self.driver).await?;
        let rooms = cancellable(None, async move {
            breakout::fetch(&session.client, &parent).await.map_err(|error| worded(Action::BreakoutRooms, error))
        })
        .await?;
        Ok(BreakoutState::of(&rooms))
    }

    /// Makes `amount` rooms filled by `mode`; in manual mode `placed` says who goes where (attendee id to a room's
    /// place, from 0), the rest staying in no room. The amount is kept within Talk's limits.
    pub async fn configure_breakout_rooms(&self, parent: String, mode: RoomMode, amount: u32, placed: HashMap<i64, u32>) -> Result<(), BridgeError> {
        let session = ready_session(&self.driver).await?;
        let mut draft = Draft::new(mode.into(), amount);
        for (attendee_id, room) in placed {
            draft.assign(attendee_id, Some(room));
        }
        log::info!("breakout rooms: making {} rooms", draft.amount());
        self.change_rooms(async move { session.client.configure_breakout_rooms(&IntentTicket::person(), &parent, draft.mode(), draft.amount(), &draft.attendee_map()).await.map(|_| ()) }).await
    }

    /// Moves people between the rooms so they are where `placed` says (attendee id to a room's place, from 0; those
    /// not named go to no room), against the rooms as they are now (`vox_core::breakout::BreakoutRooms::changes`).
    pub async fn place_in_breakout_rooms(&self, parent: String, placed: HashMap<i64, u32>) -> Result<(), BridgeError> {
        let session = ready_session(&self.driver).await?;
        self.change_rooms(async move {
            let rooms = breakout::fetch(&session.client, &parent).await?;
            let mut draft = Draft::new(rooms.mode, rooms.rooms.len() as u32);
            for (attendee_id, room) in placed {
                draft.assign(attendee_id, Some(room));
            }
            let changes = rooms.changes(&draft);
            log::info!("breakout rooms: moving {} and taking out {}", changes.assignments.len(), changes.removals.len());
            breakout::apply(&session.client, &parent, &changes).await
        })
        .await
    }

    /// Opens the rooms: participants go to theirs.
    pub async fn start_breakout_rooms(&self, parent: String) -> Result<(), BridgeError> {
        let session = ready_session(&self.driver).await?;
        self.change_rooms(async move { session.client.start_breakout_rooms(&IntentTicket::person(), &parent).await.map(|_| ()) }).await
    }

    /// Closes the rooms: everyone is back in the main room.
    pub async fn stop_breakout_rooms(&self, parent: String) -> Result<(), BridgeError> {
        let session = ready_session(&self.driver).await?;
        self.change_rooms(async move { session.client.stop_breakout_rooms(&IntentTicket::person(), &parent).await.map(|_| ()) }).await
    }

    /// Sends a message to every room.
    pub async fn broadcast_to_breakout_rooms(&self, parent: String, text: String) -> Result<(), BridgeError> {
        let text = text.trim().to_string();
        if text.is_empty() {
            return Ok(());
        }
        let session = ready_session(&self.driver).await?;
        self.change_rooms(async move { session.client.broadcast_to_breakout_rooms(&IntentTicket::person(), &parent, &text).await.map(|_| ()) }).await
    }

    /// Removes the rooms, with their messages (closed first: Talk ends the calls in open ones).
    pub async fn remove_breakout_rooms(&self, parent: String) -> Result<(), BridgeError> {
        let session = ready_session(&self.driver).await?;
        self.change_rooms(async move { session.client.remove_breakout_rooms(&IntentTicket::person(), &parent).await.map(|_| ()) }).await
    }

    /// Renames a room (a breakout room is a conversation, renamed as any other).
    pub async fn rename_breakout_room(&self, room: String, name: String) -> Result<(), BridgeError> {
        let name = name.trim().to_string();
        let session = ready_session(&self.driver).await?;
        self.change_rooms(async move { session.client.rename_conversation(&IntentTicket::person(), &room, &name).await.map(|_| ()) }).await
    }

    /// Takes a room's request for help as seen.
    pub async fn dismiss_help(&self, room: String) -> Result<(), BridgeError> {
        let session = ready_session(&self.driver).await?;
        self.change_rooms(async move { session.client.reset_assistance(&IntentTicket::person(), &room).await.map(|_| ()) }).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conversation(token: &str, participant_type: u8, extra: serde_json::Value) -> Room {
        let mut value = json!({"id": 1, "token": token, "type": 2, "displayName": token, "participantType": participant_type, "lastActivity": 1});
        for (key, field) in extra.as_object().unwrap() {
            value[key] = field.clone();
        }
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn the_modes_are_the_cores_in_order() {
        let modes = breakout_modes();
        assert_eq!(modes.iter().map(|mode| mode.mode).collect::<Vec<_>>(), vec![RoomMode::Automatic, RoomMode::Manual, RoomMode::Free]);
        assert_eq!(modes[1].about, "You choose who goes where");
        assert_eq!(breakout_room_limits(), vec![MIN_ROOMS, MAX_ROOMS]);
        assert_eq!(breakout_draft_room_name(1), "Room 1");
    }

    #[test]
    fn the_state_places_only_who_can_be_placed() {
        let parent = conversation("parent", 1, json!({"breakoutRoomMode": 2, "breakoutRoomStatus": 0}));
        let room = conversation("one", 1, json!({"objectType": "room", "objectId": "parent", "lobbyState": 1}));
        let participants: Vec<talk_api::participants::Participant> = serde_json::from_value(json!([
            {"attendeeId": 1, "actorType": "users", "actorId": "mod", "displayName": "Mod", "participantType": 1, "roomToken": "parent"},
            {"attendeeId": 2, "actorType": "users", "actorId": "bob", "displayName": "Bob", "participantType": 3, "roomToken": "parent"},
            {"attendeeId": 12, "actorType": "users", "actorId": "bob", "displayName": "Bob", "participantType": 3, "roomToken": "one"},
            {"attendeeId": 3, "actorType": "guests", "actorId": "g", "displayName": "Guest", "participantType": 4, "roomToken": "parent"}
        ]))
        .unwrap();
        let state = BreakoutState::of(&BreakoutRooms::new(&parent, &[room], &participants));
        assert!(state.configured && !state.started);
        assert_eq!(state.mode, RoomMode::Manual);
        assert_eq!(state.people, vec![BreakoutPerson { attendee_id: 2, name: "Bob".into(), room: Some(0) }]);
        assert_eq!(state.rooms[0].members, vec!["Bob"]);
    }

    #[test]
    fn the_bar_goes_where_the_place_says() {
        let in_room = BreakoutBanner::of("one", &Place::InRoom { parent: "parent".into(), moderator: false, asking_for_help: true }).unwrap();
        assert_eq!(in_room.go_to, Some(BreakoutGo::Parent { token: "parent".into() }));
        assert!(in_room.asking_for_help);
        assert_eq!(in_room.help.as_deref(), Some("Withdraw Request"));
        let free = BreakoutBanner::of("parent", &Place::ParentOpen { own_room: None, free: true }).unwrap();
        assert_eq!(free.go_to, Some(BreakoutGo::Choose { parent: "parent".into() }));
        assert_eq!(BreakoutBanner::of("parent", &Place::Elsewhere), None);
    }
}
