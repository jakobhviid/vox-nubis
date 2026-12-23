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
//!
//! **Finding whom to add** is Nextcloud's autocomplete (`core/autocomplete/get`, not Talk's API), asked as Talk's web
//! client asks it for a conversation: `itemType=call`, the conversation's token as `itemId` (`new` while it is being
//! made), and the share types wanted. An empty search answers a first page of everyone. It leaves out the account
//! itself and, given a conversation's token, those in it already, and answers an email address that is typed as an
//! `emails` suggestion of its own.

use crate::conversations::{ParticipantType, BASE};
use crate::serde_lenient::EachOrSkip;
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
        Ok(ocs::send::<EachOrSkip<_>>(request, "the participants").await?.data.0)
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

    /// People, groups, teams and email addresses that could be added to a conversation, matching `search`:
    /// Nextcloud's autocomplete, `item` the conversation's token or `new` ([module docs](self)). Only the `sources`
    /// that the autocomplete knows are asked for (phones are not).
    pub async fn people_search(&self, search: &str, item: &str, sources: &[ParticipantSource], limit: u32) -> Result<Vec<PersonSuggestion>> {
        let mut query = vec![("search", search.to_string()), ("itemType", "call".into()), ("itemId", item.to_string()), ("limit", limit.to_string())];
        query.extend(sources.iter().filter_map(|source| source.share_type()).map(|share_type| ("shareTypes[]", share_type.to_string())));
        let request = self.request(reqwest::Method::GET, "ocs/v2.php/core/autocomplete/get")?.query(&query);
        Ok(ocs::send::<EachOrSkip<_>>(request, "finding people").await?.data.0)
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
        Ok(ocs::send::<EachOrSkip<_>>(request, "the bans").await?.data.0)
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

    /// Nextcloud's share type for the source, which the autocomplete asks by; phones have none.
    pub fn share_type(self) -> Option<u8> {
        match self {
            Self::Users => Some(0),
            Self::Groups => Some(1),
            Self::Emails => Some(4),
            Self::FederatedUsers => Some(6),
            Self::Teams => Some(7),
            Self::Phones => None,
        }
    }

    /// The source an attendee was added from, by their `actorType`; `None` for guests who came by link.
    pub fn from_actor_type(actor_type: &str) -> Option<Self> {
        match actor_type {
            "users" => Some(Self::Users),
            "groups" => Some(Self::Groups),
            "emails" => Some(Self::Emails),
            "circles" => Some(Self::Teams),
            "federated_users" => Some(Self::FederatedUsers),
            "phones" => Some(Self::Phones),
            _ => None,
        }
    }

    /// The source of an autocomplete suggestion, by the name the autocomplete gives it (`remotes` for federated
    /// users).
    pub fn from_autocomplete(source: &str) -> Option<Self> {
        match source {
            "users" => Some(Self::Users),
            "groups" => Some(Self::Groups),
            "emails" => Some(Self::Emails),
            "circles" => Some(Self::Teams),
            "remotes" => Some(Self::FederatedUsers),
            _ => None,
        }
    }
}

impl crate::capabilities::TalkCapabilities {
    /// Whether users of other servers can be invited: the API (`federation-v1`) and the server's switches for
    /// federation and for invitations going out (`config => federation => enabled`, `outgoing-enabled`), which are
    /// off until an administrator turns them on.
    pub fn invites_federated_users(&self) -> bool {
        let on = |path: &str| self.config.pointer(path).and_then(serde_json::Value::as_bool).unwrap_or(false);
        self.has("federation-v1") && on("/federation/enabled") && on("/federation/outgoing-enabled")
    }

    /// Whether this account can add phone numbers, to call them from a call: the API (`sip-support-dialout`), SIP set
    /// up, dial-out turned on, and the account among those who may use SIP (`config => call => sip-enabled`,
    /// `sip-dialout-enabled`, `can-enable-sip`).
    pub fn adds_phone_numbers(&self) -> bool {
        let on = |path: &str| self.config.pointer(path).and_then(serde_json::Value::as_bool).unwrap_or(false);
        self.has("sip-support-dialout") && on("/call/sip-enabled") && on("/call/sip-dialout-enabled") && on("/call/can-enable-sip")
    }
}

/// Marks a text the app translates where it shows it (`vox_core::i18n::tr`), for `po/i18n.py`, which finds it here.
/// This crate holds no translations: the core and the apps do (ARCHITECTURE.md, "Translations").
pub const fn to_translate(text: &'static str) -> &'static str {
    text
}

/// Why someone was not added ([`Client::add_participant`]), in plain words: Talk answers a refusal with a key
/// (`ban`, `reach-remote`, ...), said here as the person would understand it, in English, marked for translation
/// ([`to_translate`]), which the app looks up as it shows it; any other error as it is.
pub fn not_added_because(error: &crate::Error) -> String {
    let crate::Error::Status { message: Some(key), .. } = error else { return error.to_string() };
    match key.as_str() {
        // Translators: why the server did not add a person to a conversation, after "Could not add Bob:".
        "ban" => to_translate("they are banned from this conversation"),
        "cloud-id" => to_translate("that is not a user of another server"),
        "federation" => to_translate("this server does not invite users of other servers"),
        "outgoing" => to_translate("this server does not send invitations to other servers"),
        "trusted-servers" => to_translate("their server is not among this server's trusted servers"),
        "reach-remote" => to_translate("their server did not take the invitation"),
        "sip" => to_translate("this conversation cannot call phone numbers"),
        "room-type" => to_translate("this kind of conversation takes no one else"),
        _ => return error.to_string(),
    }
    .into()
}

/// One answer of [`Client::people_search`].
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PersonSuggestion {
    /// What to add them by: a user, group or team id, an email address, a cloud id.
    #[serde(deserialize_with = "crate::serde_lenient::string_or_number")]
    pub id: String,
    /// The name to show; for an email from the address book, "Name (address)".
    #[serde(default)]
    pub label: String,
    /// `users`, `groups`, `circles`, `emails` or `remotes` ([`ParticipantSource::from_autocomplete`]).
    pub source: String,
    /// A user's status (`online`, `away`, ...), when they have one: Nextcloud sends an object, or `""` without.
    #[serde(default, deserialize_with = "status_or_empty")]
    pub status: Option<String>,
    /// A line Nextcloud adds about them (a team's description, say), often empty.
    #[serde(default)]
    pub subline: String,
    /// What tells a user apart from others of the same name (their id, or their email address), often empty.
    #[serde(default)]
    pub share_with_display_name_unique: String,
}

impl PersonSuggestion {
    pub fn participant_source(&self) -> Option<ParticipantSource> {
        ParticipantSource::from_autocomplete(&self.source)
    }
}

fn status_or_empty<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<String>, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.get("status").and_then(|status| status.as_str()).filter(|status| !status.is_empty()).map(str::to_string))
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
        assert_eq!(ParticipantSource::Teams.share_type(), Some(7));
        assert_eq!(ParticipantSource::Phones.share_type(), None);
        assert_eq!(ParticipantSource::from_autocomplete("circles"), Some(ParticipantSource::Teams));
        assert_eq!(ParticipantSource::from_autocomplete("remotes"), Some(ParticipantSource::FederatedUsers));
        assert_eq!(ParticipantSource::from_autocomplete("lookup"), None);
        assert_eq!(ParticipantSource::from_actor_type("federated_users"), Some(ParticipantSource::FederatedUsers));
        assert_eq!(ParticipantSource::from_actor_type("guests"), None);
    }

    #[test]
    fn a_refusal_to_add_is_said_in_plain_words() {
        let refused = |key: &str| crate::Error::Status { what: "adding a participant", status: 404, message: Some(key.into()) };
        assert_eq!(not_added_because(&refused("reach-remote")), "their server did not take the invitation");
        assert_eq!(not_added_because(&refused("sip")), "this conversation cannot call phone numbers");
        assert_eq!(not_added_because(&refused("something-new")), "the server answered 404 for adding a participant: something-new");
    }

    #[test]
    fn federated_users_and_phone_numbers_need_the_server_switched_on() {
        let talk = |features: &str, config: &str| {
            let body = format!(r#"{{"features":[{features}],"config":{config}}}"#);
            crate::capabilities::TalkCapabilities::from_talk_json(serde_json::from_str(&body).unwrap()).unwrap().unwrap()
        };
        let lab = talk(
            r#""federation-v1","sip-support-dialout""#,
            r#"{"federation":{"enabled":false,"outgoing-enabled":false},"call":{"sip-enabled":false,"sip-dialout-enabled":false,"can-enable-sip":true}}"#,
        );
        assert!(!lab.invites_federated_users() && !lab.adds_phone_numbers(), "the API alone is not enough");
        let on = talk(
            r#""federation-v1","sip-support-dialout""#,
            r#"{"federation":{"enabled":true,"outgoing-enabled":true},"call":{"sip-enabled":true,"sip-dialout-enabled":true,"can-enable-sip":true}}"#,
        );
        assert!(on.invites_federated_users() && on.adds_phone_numbers());
        let incoming_only = talk(r#""federation-v1""#, r#"{"federation":{"enabled":true,"outgoing-enabled":false}}"#);
        assert!(!incoming_only.invites_federated_users());
        let not_this_account = talk(
            r#""sip-support-dialout""#,
            r#"{"call":{"sip-enabled":true,"sip-dialout-enabled":true,"can-enable-sip":false}}"#,
        );
        assert!(!not_this_account.adds_phone_numbers());
    }

    #[test]
    fn reads_people_suggestions_as_nextcloud_sends_them() {
        let body = r#"[{"id":"admin","label":"admin","icon":"icon-user","source":"users","status":"","subline":"",
            "shareWithDisplayNameUnique":"admin"},
            {"id":"bob","label":"Bob","icon":"icon-user","source":"users","status":{"status":"away","message":null,
            "icon":null,"clearAt":null},"subline":"","shareWithDisplayNameUnique":"bob"},
            {"id":"admin","label":"admin","icon":"","source":"groups","status":"","subline":"","shareWithDisplayNameUnique":""},
            {"id":"leon@example.com","label":"Leon Green (leon@example.com)","icon":"","source":"emails","status":"",
            "subline":"","shareWithDisplayNameUnique":""},
            {"id":42,"label":"Team","source":"circles"}]"#;
        let list: Vec<PersonSuggestion> = serde_json::from_str(body).unwrap();
        assert_eq!(list[0].status, None);
        assert_eq!(list[1].status.as_deref(), Some("away"));
        assert_eq!(list[2].participant_source(), Some(ParticipantSource::Groups));
        assert_eq!(list[3].participant_source(), Some(ParticipantSource::Emails));
        assert_eq!((list[4].id.as_str(), list[4].participant_source()), ("42", Some(ParticipantSource::Teams)));
    }

    #[test]
    fn reads_talk_25s_participants_with_a_null_name() {
        // As the lab's Talk 25 lists them (the session shortened); a guest's `displayName` may be `null`.
        let body = r#"[{"roomToken":"64ud3q23","inCall":0,"lastPing":1797963371,"sessionIds":["lhwgjklx"],"participantType":3,
            "attendeeId":11,"actorId":"bob","actorType":"users","displayName":"Bob","permissions":502,"attendeePermissions":0,
            "attendeePin":"","phoneNumber":"","callId":"","status":"online","statusIcon":null,"statusMessage":null,"statusClearAt":null},
            {"inCall":0,"lastPing":0,"sessionIds":[],"participantType":4,"attendeeId":12,"actorId":"a1b2","actorType":"guests",
            "displayName":null,"permissions":0,"attendeePermissions":0}]"#;
        let list: crate::serde_lenient::EachOrSkip<Participant> = serde_json::from_str(body).unwrap();
        assert_eq!(list.0.len(), 2);
        assert_eq!(list.0[0].status.as_deref(), Some("online"));
        assert_eq!(list.0[1].display_name, "");
    }
}
