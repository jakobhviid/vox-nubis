//! Breakout rooms (Talk's breakout room API, v1; capability `breakout-rooms-v1`, and `config => call =>
//! breakout-rooms` on): a group or public conversation's moderators split its participants into smaller
//! conversations for a while, then bring them back.
//!
//! **What a breakout room is.** An ordinary group conversation with `objectType` `room` and the parent's token as
//! `objectId` ([`Conversation::breakout_parent`]). The parent carries the configuration: `breakoutRoomMode`
//! ([`BreakoutRoomMode`]) and `breakoutRoomStatus` ([`BreakoutRoomStatus`]: stopped or started). A breakout room's
//! own status is 2 while its participants ask for help, else 0. Moderators of the parent are moderators of every
//! breakout room; everyone else is in at most one.
//!
//! **Starting and stopping** opens and closes the breakout rooms' lobbies. With the High Performance Backend, Talk
//! then tells each session to move with a `switchto` event ([`crate::hpb::HpbEvent::SwitchTo`]): on start, the
//! non-moderators' sessions in the parent to their room; on stop, every session in a breakout room to the parent.
//! The internal signaling has no such message, so a client on it sees the change in the conversations instead.
//!
//! **The attendee map** says who goes where: the parent's attendee ids to room numbers, counted from 0 in the order
//! the rooms were made (their `id`). Only users can be placed (not guests, groups or teams), never moderators.
//! Applying a map moves the attendees it names and leaves everyone else where they are.
//!
//! **No room is added or taken away one by one.** Talk's documentation describes one more room as a new
//! conversation with the parent as its object, but Talk 25 refuses that object type from clients (400
//! `object-type`); the number of rooms changes by removing them and configuring again.

use crate::IntentTicket;
use crate::capabilities::TalkCapabilities;
use crate::serde_lenient::EachOrSkip;
use crate::chat::BASE as V1;
use crate::conversations::{Conversation, BASE as V4};
use crate::ocs;
use crate::participants::Participant;
use crate::{Client, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// `objectType` of a breakout room; its `objectId` is the parent's token.
pub const PARENT_OBJECT_TYPE: &str = "room";

/// How many breakout rooms a conversation may have.
pub const MIN_ROOMS: u32 = 1;
pub const MAX_ROOMS: u32 = 20;

/// The parent's attendee ids to room numbers (from 0).
pub type AttendeeMap = BTreeMap<i64, u32>;

/// The attendee map as Talk takes it: a JSON object in a string field, `{"59":0,"60":1}`.
pub fn attendee_map_json(map: &AttendeeMap) -> String {
    let object: serde_json::Map<String, serde_json::Value> = map.iter().map(|(attendee, room)| (attendee.to_string(), (*room).into())).collect();
    serde_json::Value::Object(object).to_string()
}

impl Client {
    /// Makes `amount` breakout rooms ([`MIN_ROOMS`] to [`MAX_ROOMS`]) for a group or public conversation
    /// (moderators only). `Automatic` spreads the users evenly at random, `Manual` places them by `attendee_map`
    /// (ignored otherwise), `Free` lets each pick a room once they are started. Answers the rooms and the parent.
    /// Refused (400) when breakout rooms are already configured or the conversation is a breakout room itself.
    pub async fn configure_breakout_rooms(&self, ticket: &IntentTicket, token: &str, mode: BreakoutRoomMode, amount: u32, attendee_map: &AttendeeMap) -> Result<Vec<Conversation>> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{V1}/breakout-rooms/{token}"))?
            .json(&serde_json::json!({ "mode": u8::from(mode), "amount": amount, "attendeeMap": attendee_map_json(attendee_map) }));
        Ok(ocs::send::<EachOrSkip<_>>(request, "configuring breakout rooms").await?.data.0)
    }

    /// Deletes the breakout rooms and their configuration (moderators only). Answers the parent.
    pub async fn remove_breakout_rooms(&self, ticket: &IntentTicket, token: &str) -> Result<Conversation> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{V1}/breakout-rooms/{token}"))?;
        Ok(ocs::send(request, "removing breakout rooms").await?.data)
    }

    /// Opens the breakout rooms (moderators only): their lobbies go, and with the HPB their participants are moved.
    pub async fn start_breakout_rooms(&self, ticket: &IntentTicket, token: &str) -> Result<Vec<Conversation>> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::POST, &format!("{V1}/breakout-rooms/{token}/rooms"))?;
        Ok(ocs::send::<EachOrSkip<_>>(request, "starting breakout rooms").await?.data.0)
    }

    /// Closes the breakout rooms (moderators only): their lobbies come back, and with the HPB everyone is moved back.
    pub async fn stop_breakout_rooms(&self, ticket: &IntentTicket, token: &str) -> Result<Vec<Conversation>> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{V1}/breakout-rooms/{token}/rooms"))?;
        Ok(ocs::send::<EachOrSkip<_>>(request, "stopping breakout rooms").await?.data.0)
    }

    /// Posts a message in every breakout room, as the moderator (moderators only; `config => chat => max-length`).
    pub async fn broadcast_to_breakout_rooms(&self, ticket: &IntentTicket, token: &str, message: &str) -> Result<Vec<Conversation>> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{V1}/breakout-rooms/{token}/broadcast"))?
            .json(&serde_json::json!({ "message": message }));
        Ok(ocs::send::<EachOrSkip<_>>(request, "broadcasting to breakout rooms").await?.data.0)
    }

    /// Moves the attendees the map names to those rooms, in any mode, started or not (moderators only). Naming a
    /// moderator is refused (400 `moderator`), and so is a room number past the last (400 `attendeeMap`).
    pub async fn apply_breakout_assignments(&self, ticket: &IntentTicket, token: &str, attendee_map: &AttendeeMap) -> Result<Vec<Conversation>> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{V1}/breakout-rooms/{token}/attendees"))?
            .json(&serde_json::json!({ "attendeeMap": attendee_map_json(attendee_map) }));
        Ok(ocs::send::<EachOrSkip<_>>(request, "assigning breakout rooms").await?.data.0)
    }

    /// Asks the moderators for help in a started breakout room (its token, not the parent's). Answers the room,
    /// whose status is then [`BreakoutRoomStatus::AssistanceRequested`].
    pub async fn request_assistance(&self, ticket: &IntentTicket, breakout_token: &str) -> Result<Conversation> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::POST, &format!("{V1}/breakout-rooms/{breakout_token}/request-assistance"))?;
        Ok(ocs::send(request, "asking for help").await?.data)
    }

    /// Withdraws a request for help, or dismisses it as a moderator. Answers the room.
    pub async fn reset_assistance(&self, ticket: &IntentTicket, breakout_token: &str) -> Result<Conversation> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{V1}/breakout-rooms/{breakout_token}/request-assistance"))?;
        Ok(ocs::send(request, "withdrawing the request for help").await?.data)
    }

    /// Moves the account into another breakout room of `parent`, as a participant picking freely (mode `Free`,
    /// started; a moderator is refused with 400 `moderator`, as moderators are in every room already). Answers the
    /// target room.
    pub async fn switch_breakout_room(&self, ticket: &IntentTicket, parent: &str, target: &str) -> Result<Conversation> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{V1}/breakout-rooms/{parent}/switch"))?
            .json(&serde_json::json!({ "target": target }));
        Ok(ocs::send(request, "switching breakout rooms").await?.data)
    }

    /// The parent's breakout rooms: all of them for a moderator, and for anyone in mode `Free`; else the account's
    /// own. Refused (400) when none are configured, or to a participant while they are stopped.
    pub async fn breakout_rooms(&self, parent: &str) -> Result<Vec<Conversation>> {
        let request = self.request(reqwest::Method::GET, &format!("{V4}/room/{parent}/breakout-rooms"))?;
        Ok(ocs::send::<EachOrSkip<_>>(request, "the breakout rooms").await?.data.0)
    }

    /// Everyone in the parent and in its breakout rooms, one entry per attendee in each, with the conversation's
    /// token as [`Participant::room_token`]. Moderators always; participants once the rooms are started.
    pub async fn breakout_room_participants(&self, parent: &str) -> Result<Vec<Participant>> {
        let request = self.request(reqwest::Method::GET, &format!("{V4}/room/{parent}/breakout-rooms/participants"))?;
        Ok(ocs::send::<EachOrSkip<_>>(request, "the breakout rooms' participants").await?.data.0)
    }
}

/// How participants are put into the breakout rooms (`breakoutRoomMode`, the parent's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum BreakoutRoomMode {
    /// None configured; a breakout room itself also says this.
    #[default]
    NotConfigured,
    /// Users spread evenly at random.
    Automatic,
    /// Placed by the moderator's attendee map.
    Manual,
    /// Each picks a room.
    Free,
    Other(u8),
}

impl From<u8> for BreakoutRoomMode {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::NotConfigured,
            1 => Self::Automatic,
            2 => Self::Manual,
            3 => Self::Free,
            other => Self::Other(other),
        }
    }
}

impl From<BreakoutRoomMode> for u8 {
    fn from(value: BreakoutRoomMode) -> Self {
        match value {
            BreakoutRoomMode::NotConfigured => 0,
            BreakoutRoomMode::Automatic => 1,
            BreakoutRoomMode::Manual => 2,
            BreakoutRoomMode::Free => 3,
            BreakoutRoomMode::Other(other) => other,
        }
    }
}

/// `breakoutRoomStatus`: on the parent, whether the rooms are open; on a breakout room, whether its participants
/// ask for help.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum BreakoutRoomStatus {
    /// The parent's rooms are closed (their lobbies on), or a breakout room asks for nothing.
    #[default]
    Stopped,
    /// The parent's rooms are open.
    Started,
    /// A breakout room's participants ask a moderator for help.
    AssistanceRequested,
    Other(u8),
}

impl From<u8> for BreakoutRoomStatus {
    fn from(value: u8) -> Self {
        match value {
            0 => Self::Stopped,
            1 => Self::Started,
            2 => Self::AssistanceRequested,
            other => Self::Other(other),
        }
    }
}

impl From<BreakoutRoomStatus> for u8 {
    fn from(value: BreakoutRoomStatus) -> Self {
        match value {
            BreakoutRoomStatus::Stopped => 0,
            BreakoutRoomStatus::Started => 1,
            BreakoutRoomStatus::AssistanceRequested => 2,
            BreakoutRoomStatus::Other(other) => other,
        }
    }
}

impl TalkCapabilities {
    /// Whether breakout rooms can be used: the API (`breakout-rooms-v1`) and the server's switch for them
    /// (`config => call => breakout-rooms`), which an administrator can turn off.
    pub fn breakout_rooms(&self) -> bool {
        self.has("breakout-rooms-v1") && self.config.pointer("/call/breakout-rooms").and_then(serde_json::Value::as_bool).unwrap_or(false)
    }
}

impl Conversation {
    /// The parent's token, when this conversation is a breakout room.
    pub fn breakout_parent(&self) -> Option<&str> {
        (self.object_type == PARENT_OBJECT_TYPE && !self.object_id.is_empty()).then_some(self.object_id.as_str())
    }

    /// Whether this conversation has breakout rooms configured.
    pub fn has_breakout_rooms(&self) -> bool {
        self.breakout_room_mode != BreakoutRoomMode::NotConfigured
    }

    /// Whether this parent's breakout rooms are open.
    pub fn breakout_rooms_started(&self) -> bool {
        self.has_breakout_rooms() && self.breakout_room_status == BreakoutRoomStatus::Started
    }

    /// Whether this breakout room's participants ask for help.
    pub fn assistance_requested(&self) -> bool {
        self.breakout_parent().is_some() && self.breakout_room_status == BreakoutRoomStatus::AssistanceRequested
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_attendee_map_is_a_json_object_in_a_string() {
        let map: AttendeeMap = [(60, 1), (59, 0)].into_iter().collect();
        assert_eq!(attendee_map_json(&map), r#"{"59":0,"60":1}"#);
        assert_eq!(attendee_map_json(&AttendeeMap::new()), "{}");
    }

    #[test]
    fn reads_a_parent_and_its_rooms_as_talk_sends_them() {
        let parent: Conversation = serde_json::from_str(
            r#"{"id":40,"token":"pswdasgb","type":2,"displayName":"BR probe","participantType":1,"lastActivity":1,
                "objectType":"","objectId":"","breakoutRoomMode":2,"breakoutRoomStatus":1,"lobbyState":0}"#,
        )
        .unwrap();
        assert!(parent.has_breakout_rooms() && parent.breakout_rooms_started() && parent.breakout_parent().is_none());
        assert_eq!(parent.breakout_room_mode, BreakoutRoomMode::Manual);
        let room: Conversation = serde_json::from_str(
            r#"{"id":41,"token":"qq95d89o","type":2,"displayName":"Room 1","participantType":3,"lastActivity":1,
                "objectType":"room","objectId":"pswdasgb","breakoutRoomMode":0,"breakoutRoomStatus":2,"lobbyState":0}"#,
        )
        .unwrap();
        assert_eq!(room.breakout_parent(), Some("pswdasgb"));
        assert!(room.assistance_requested() && !room.has_breakout_rooms());
    }

    #[test]
    fn breakout_rooms_need_the_feature_and_the_switch() {
        let talk = |features: &[&str], config: serde_json::Value| {
            TalkCapabilities::from_talk_json(serde_json::json!({ "features": features, "config": config, "version": "25" })).unwrap().unwrap()
        };
        assert!(talk(&["breakout-rooms-v1"], serde_json::json!({"call": {"breakout-rooms": true}})).breakout_rooms());
        assert!(!talk(&["breakout-rooms-v1"], serde_json::json!({"call": {"breakout-rooms": false}})).breakout_rooms());
        assert!(!talk(&[], serde_json::json!({"call": {"breakout-rooms": true}})).breakout_rooms());
    }

    #[test]
    fn a_server_without_breakout_rooms_reads_as_none() {
        let plain: Conversation = serde_json::from_str(r#"{"id":1,"token":"t","type":2,"displayName":"x","participantType":3,"lastActivity":1}"#).unwrap();
        assert_eq!((plain.breakout_room_mode, plain.breakout_room_status), (BreakoutRoomMode::NotConfigured, BreakoutRoomStatus::Stopped));
        assert!(!plain.has_breakout_rooms() && plain.breakout_parent().is_none() && !plain.assistance_requested());
        assert_eq!(BreakoutRoomMode::from(9), BreakoutRoomMode::Other(9));
        assert_eq!(u8::from(BreakoutRoomMode::Free), 3);
    }
}
