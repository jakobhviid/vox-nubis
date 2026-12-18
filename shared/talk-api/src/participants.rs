//! Who is in a conversation (Talk's participant API, v4): the list with statuses, adding and removing, leaving,
//! roles and permissions, invitations sent again, and bans (v1, capability `ban-v1`).
//!
//! Joining and leaving the conversation's session (`participants/active`) belongs to calls ([`crate::signaling`]),
//! not here.
//!
//! **Attendees, not users.** Each entry is an attendee, with an `attendeeId` that every moderation call takes. A group
//! or a team added to a conversation is an attendee of its own (`actorType` `groups`, `circles`) beside its members,
//! who are added one by one. A guest invited by email is an `emails` attendee whose `actorId` is a hash; the address
//! is its `invitedActorId`.

use crate::conversations::{ParticipantType, BASE};
use crate::chat::BASE as V1;
use crate::ocs;
use crate::{Client, Result};
use serde::{Deserialize, Serialize};

impl Client {
    /// The conversation's participants. With `include_status`, users' statuses come along (Talk sends them only
    /// below 100 participants). A guest is refused (403), and so is anyone but a moderator while the lobby is on (412).
    pub async fn participants(&self, token: &str, include_status: bool) -> Result<Vec<Participant>> {
        let request = self
            .request(reqwest::Method::GET, &format!("{BASE}/room/{token}/participants"))?
            .query(&[("includeStatus", include_status)]);
        Ok(ocs::send(request, "the participants").await?.data)
    }

    /// Adds a user, a group, an email guest, a team or a federated user (moderators only). Answers the
    /// conversation's new type when adding changed it (a one-to-one becomes a group), else `None`.
    pub async fn add_participant(&self, token: &str, new: &str, source: ParticipantSource) -> Result<Option<u8>> {
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/room/{token}/participants"))?
            .json(&serde_json::json!({ "newParticipant": new, "source": source.as_str() }));
        let answer = ocs::send::<serde_json::Value>(request, "adding a participant").await?;
        Ok(answer.data.get("type").and_then(|kind| kind.as_u64()).map(|kind| kind as u8))
    }

    /// Removes an attendee (moderators only; an owner cannot be removed, nor the last moderator).
    pub async fn remove_attendee(&self, token: &str, attendee_id: i64) -> Result<()> {
        let request = self
            .request(reqwest::Method::DELETE, &format!("{BASE}/room/{token}/attendees"))?
            .json(&serde_json::json!({ "attendeeId": attendee_id }));
        ocs::send::<serde_json::Value>(request, "removing a participant").await.map(|_| ())
    }

    /// Leaves the conversation for good, as a participant (`canLeaveConversation`; the last moderator cannot). A
    /// one-to-one is left this way too, as it cannot be deleted. Leaving the conversation's session is
    /// [`Client::leave_conversation`], in [`crate::signaling`].
    pub async fn remove_self(&self, token: &str) -> Result<()> {
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/room/{token}/participants/self"))?;
        ocs::send::<serde_json::Value>(request, "leaving the conversation").await.map(|_| ())
    }

    /// Makes an attendee a moderator (a user or a guest; moderators only).
    pub async fn promote_moderator(&self, token: &str, attendee_id: i64) -> Result<()> {
        self.moderator(reqwest::Method::POST, token, attendee_id, "promoting a moderator").await
    }

    /// Makes a moderator an ordinary attendee again (not oneself).
    pub async fn demote_moderator(&self, token: &str, attendee_id: i64) -> Result<()> {
        self.moderator(reqwest::Method::DELETE, token, attendee_id, "demoting a moderator").await
    }

    async fn moderator(&self, method: reqwest::Method, token: &str, attendee_id: i64, what: &'static str) -> Result<()> {
        let request = self
            .request(method, &format!("{BASE}/room/{token}/moderators"))?
            .json(&serde_json::json!({ "attendeeId": attendee_id }));
        ocs::send::<serde_json::Value>(request, what).await.map(|_| ())
    }

    /// Changes one attendee's permissions ([`crate::conversations::permissions`]): sets them, or adds or removes
    /// bits. Anything but `0` (the default) gets the custom bit added by the server.
    pub async fn set_attendee_permissions(
        &self,
        token: &str,
        attendee_id: i64,
        method: PermissionMethod,
        permissions: u32,
    ) -> Result<()> {
        let request = self
            .request(reqwest::Method::PUT, &format!("{BASE}/room/{token}/attendees/permissions"))?
            .json(&serde_json::json!({ "attendeeId": attendee_id, "method": method.as_str(), "permissions": permissions }));
        ocs::send::<serde_json::Value>(request, "setting permissions").await.map(|_| ())
    }

    /// Sends invitation emails again: to one attendee, or to every guest invited by email (moderators only).
    pub async fn resend_invitations(&self, token: &str, attendee_id: Option<i64>) -> Result<()> {
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/room/{token}/participants/resend-invitations"))?
            .json(&serde_json::json!({ "attendeeId": attendee_id }));
        ocs::send::<serde_json::Value>(request, "sending invitations again").await.map(|_| ())
    }

    /// Who is banned from the conversation (capability `ban-v1`; moderators only).
    pub async fn bans(&self, token: &str) -> Result<Vec<Ban>> {
        let request = self.request(reqwest::Method::GET, &format!("{V1}/ban/{token}"))?;
        Ok(ocs::send(request, "the bans").await?.data)
    }

    /// Bans an actor (`users`, `guests`, `emails`, or `ip` with an address) and removes them; `note` is for the
    /// moderators alone.
    pub async fn ban(&self, token: &str, actor_type: &str, actor_id: &str, note: &str) -> Result<Ban> {
        let request = self
            .request(reqwest::Method::POST, &format!("{V1}/ban/{token}"))?
            .json(&serde_json::json!({ "actorType": actor_type, "actorId": actor_id, "internalNote": note }));
        Ok(ocs::send(request, "banning").await?.data)
    }

    /// Lifts a ban.
    pub async fn unban(&self, token: &str, ban_id: i64) -> Result<()> {
        let request = self.request(reqwest::Method::DELETE, &format!("{V1}/ban/{token}/{ban_id}"))?;
        ocs::send::<serde_json::Value>(request, "lifting a ban").await.map(|_| ())
    }
}

/// Where a new participant comes from, as Talk's autocomplete names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticipantSource {
    Users,
    Groups,
    /// A guest invited by email address.
    Emails,
    /// A team (the Circles app; capability `circles-support`).
    Teams,
    /// A user on another server, by cloud id (capability `federation-v1`, and federation enabled).
    FederatedUsers,
    /// A phone number (SIP dial-out).
    Phones,
}

impl ParticipantSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Users => "users",
            Self::Groups => "groups",
            Self::Emails => "emails",
            Self::Teams => "circles",
            Self::FederatedUsers => "federated_users",
            Self::Phones => "phones",
        }
    }
}

/// How permissions change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PermissionMethod {
    Set,
    Add,
    Remove,
}

impl PermissionMethod {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Set => "set",
            Self::Add => "add",
            Self::Remove => "remove",
        }
    }
}

/// One attendee of a conversation.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Participant {
    pub attendee_id: i64,
    /// `users`, `groups`, `circles`, `guests`, `emails`, `federated_users`, `phones`.
    pub actor_type: String,
    pub actor_id: String,
    /// An email guest's address, or a federated user's cloud id as invited.
    #[serde(default)]
    pub invited_actor_id: Option<String>,
    /// May be empty for guests.
    #[serde(default)]
    pub display_name: String,
    pub participant_type: ParticipantType,
    /// The permissions in force, after the attendee's, the call's and the conversation's defaults.
    #[serde(default)]
    pub permissions: u32,
    /// The attendee's own, when custom; `0` when they follow the defaults.
    #[serde(default)]
    pub attendee_permissions: u32,
    /// Call flags while in the call; `0` when not.
    #[serde(default)]
    pub in_call: u32,
    /// The last ping of their session, seconds since the epoch.
    #[serde(default)]
    pub last_ping: i64,
    /// Their sessions in the conversation: none when they are not in it right now.
    #[serde(default)]
    pub session_ids: Vec<String>,
    /// `online`, `away`, `dnd`, `busy`, `invisible` or `offline`, when asked for and set.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub status_icon: Option<String>,
    #[serde(default)]
    pub status_message: Option<String>,
    #[serde(default)]
    pub status_clear_at: Option<i64>,
    /// The conversation this entry is for: in the list of a parent and its breakout rooms, which of them
    /// (capability `breakout-rooms-v1`).
    #[serde(default)]
    pub room_token: String,
}

impl Participant {
    /// Whether this attendee is a group or a team, rather than a person.
    pub fn is_collective(&self) -> bool {
        matches!(self.actor_type.as_str(), "groups" | "circles")
    }

    pub fn is_guest(&self) -> bool {
        matches!(self.actor_type.as_str(), "guests" | "emails")
    }

    /// Whether they have a session in the conversation now.
    pub fn is_present(&self) -> bool {
        !self.session_ids.is_empty()
    }

    pub fn in_call(&self) -> bool {
        self.in_call & 1 != 0
    }

    /// The name to show: the display name, else an email guest's address, else the id.
    pub fn name(&self) -> &str {
        if !self.display_name.is_empty() {
            &self.display_name
        } else {
            self.invited_actor_id.as_deref().unwrap_or(&self.actor_id)
        }
    }
}

/// A ban.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ban {
    pub id: i64,
    pub moderator_actor_type: String,
    pub moderator_actor_id: String,
    #[serde(default)]
    pub moderator_display_name: String,
    pub banned_actor_type: String,
    pub banned_actor_id: String,
    #[serde(default)]
    pub banned_display_name: String,
    pub banned_time: i64,
    #[serde(default)]
    pub internal_note: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_participants_as_talk_sends_them() {
        let body = r#"[{"roomToken":"t","inCall":0,"lastPing":0,"sessionIds":[],"participantType":1,"attendeeId":16,
            "actorId":"alice","actorType":"users","displayName":"Alice","permissions":510,"attendeePermissions":0,
            "attendeePin":"","phoneNumber":"","callId":"","status":"offline","statusIcon":null,"statusMessage":null,
            "statusClearAt":null},
            {"roomToken":"t","inCall":0,"lastPing":0,"sessionIds":[],"participantType":4,"attendeeId":19,
            "actorId":"01da","actorType":"emails","displayName":"","permissions":502,"attendeePermissions":0,
            "attendeePin":"","invitedActorId":"probe@example.com"},
            {"roomToken":"t","inCall":7,"lastPing":5,"sessionIds":["s"],"participantType":3,"attendeeId":20,
            "actorId":"admin","actorType":"groups","displayName":"admin","permissions":502,"attendeePermissions":0}]"#;
        let list: Vec<Participant> = serde_json::from_str(body).unwrap();
        assert!(list[0].participant_type.is_moderator() && list[0].status.as_deref() == Some("offline"));
        assert!(list[1].is_guest() && list[1].name() == "probe@example.com");
        assert!(list[2].is_collective() && list[2].in_call() && list[2].is_present());
    }

    #[test]
    fn sources_are_named_as_talk_names_them() {
        assert_eq!(ParticipantSource::Teams.as_str(), "circles");
        assert_eq!(ParticipantSource::FederatedUsers.as_str(), "federated_users");
        assert_eq!(PermissionMethod::Remove.as_str(), "remove");
    }
}
