//! A conversation's details as both apps show them (Linux's panel, the Mac's inspector): which rows a person is
//! offered, the choices of the rows that choose, and the changes that take more than one request.
//!
//! **What is offered** ([`Offers`]) follows the account's role, the conversation's kind and the server's
//! capabilities, so neither app offers what Talk refuses (DESIGN.md, "What cannot be done"): the conversation's own
//! settings are for moderators of a group or public conversation; a note to self and Talk's updates have no
//! participants and no notifications to set; a breakout room keeps its guests' settings and its openness to its
//! parent, as Talk does; and each row whose feature a server may lack (`notification-levels`, `webinary-lobby`,
//! `ban-v1`, ...) is offered only where the capabilities name it. What may never be done here is not offered at all;
//! nothing in the details is only "for now". What a member may do sits on the details' first page (Linux) or Info tab
//! (the Mac): notifications, Archive beside Leave, the link while guests may join; the moderators' part has a page or
//! a tab of its own ([`Offers::moderation`]).
//!
//! **The choices** ([`EXPIRATIONS`], [`LEVELS`], [`LISTABLE`], [`PERMISSIONS`]) are tables of texts translated where
//! they show, so both apps offer the same few in the same order.

use talk_api::IntentTicket;
use crate::i18n::{to_translate, tr};
use talk_api::capabilities::TalkCapabilities;
use talk_api::conversations::{permissions, Conversation, ConversationType, Listable, NotificationLevel};
use talk_api::participants::{Participant, ParticipantSource};

/// Message expiration's choices, in seconds; 0 is off.
// Translators: a conversation's settings, Message Expiration: how long until messages disappear.
pub const EXPIRATIONS: [(&str, u64); 6] = [(to_translate("Off"), 0), (to_translate("1 hour"), 3600), (to_translate("8 hours"), 8 * 3600), (to_translate("1 day"), 86_400), (to_translate("1 week"), 7 * 86_400), (to_translate("4 weeks"), 28 * 86_400)];

/// The notification levels the details offer, in their order.
// Translators: a conversation's notifications: which messages notify.
pub const LEVELS: [(&str, NotificationLevel); 3] = [(to_translate("All Messages"), NotificationLevel::Always), (to_translate("Mentions Only"), NotificationLevel::Mention), (to_translate("Off"), NotificationLevel::Never)];

/// Who can find the conversation and join without an invitation (Talk's "open conversation"): short, for a narrow
/// panel. Everyone is users and guest accounts (the Guests app's).
// Translators: a conversation's settings, Open Conversation: who can join without an invitation. Users: people with
// an account on the server. Keep them short.
pub const LISTABLE: [(&str, Listable); 3] = [(to_translate("No One"), Listable::None), (to_translate("Users"), Listable::Users), (to_translate("Everyone"), Listable::Everyone)];

/// The permissions a moderator turns on and off, each with its name. Reacting is left out: before Nextcloud 34 it
/// goes with sending messages, so its bit is kept as it is rather than shown.
pub const PERMISSIONS: [(u32, &str); 7] = [
    // Translators: a conversation's permissions, each a switch: what participants may do.
    (permissions::START_CALL, to_translate("Start a Call")),
    (permissions::JOIN_CALL, to_translate("Join a Call")),
    (permissions::IGNORE_LOBBY, to_translate("Skip the Lobby")),
    (permissions::PUBLISH_AUDIO, to_translate("Use the Microphone")),
    (permissions::PUBLISH_VIDEO, to_translate("Use the Camera")),
    (permissions::PUBLISH_SCREEN, to_translate("Share the Screen")),
    (permissions::CHAT, to_translate("Send Messages")),
];

/// The conversation's default permissions as their switches show them: the server's default (0) lets everyone do
/// everything, so every switch is on.
pub fn shown_defaults(default_permissions: u32) -> u32 {
    if default_permissions == permissions::DEFAULT {
        PERMISSIONS.iter().fold(permissions::REACT, |bits, (bit, _)| bits | bit)
    } else {
        default_permissions
    }
}

/// The permissions to send after one switch is turned: the bits shown, with `bit` on or off, and the custom mark
/// left out (the server adds it); `None` where nothing changes.
pub fn toggled(current: u32, bit: u32, on: bool) -> Option<u32> {
    let bits = current & !permissions::CUSTOM;
    let changed = if on { bits | bit } else { bits & !bit };
    (changed != bits).then_some(changed)
}

/// Which of [`EXPIRATIONS`] a conversation's expiration is; an expiration the table lacks shows as Off.
pub fn expiration_index(seconds: i64) -> usize {
    EXPIRATIONS.iter().position(|(_, choice)| *choice as i64 == seconds).unwrap_or(0)
}

/// Which of [`LEVELS`] a conversation notifies at: the level in effect, the server's default for its kind read.
pub fn level_index(conversation: &Conversation) -> usize {
    let effective = conversation.notifications().effective(conversation.kind);
    LEVELS.iter().position(|(_, level)| *level == effective).unwrap_or(1)
}

/// What the details offer the person in a conversation ([module docs](self)).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Offers {
    /// Edit…: the name and the description.
    pub edit: bool,
    /// Changing the picture (an image, an emoji on a colour, or back to the generated one).
    pub picture: bool,
    /// Participants to list (not a note to self or Talk's updates).
    pub people: bool,
    /// Add People….
    pub add_people: bool,
    /// The bans, listed after the participants, each with Unban.
    pub bans: bool,
    /// Notifications' rows: the level, calls, important, sensitive.
    pub level: bool,
    pub calls: bool,
    pub important: bool,
    pub sensitive: bool,
    /// Archive Conversation or Unarchive Conversation, beside Leave.
    pub archive: bool,
    /// The conversation's settings, for moderators.
    pub read_only: bool,
    pub expiration: bool,
    pub lobby: bool,
    pub mentions: bool,
    pub listable: bool,
    pub permissions: bool,
    /// Allow Guests and the password.
    pub guests: bool,
    /// Copy Link, in the Guests group: while guests may join, or for moderators.
    pub link: bool,
    /// The server wants every public conversation to have a password: Allow Guests asks for one first, and the
    /// password cannot be removed.
    pub passwords_forced: bool,
    /// The foot's red rows.
    pub clear_history: bool,
    pub leave: bool,
    pub delete: bool,
}

impl Offers {
    /// What `conversation` offers on a server with `talk`'s capabilities.
    pub fn of(conversation: &Conversation, talk: &TalkCapabilities) -> Self {
        let moderator = conversation.participant_type.is_moderator();
        let group = matches!(conversation.kind, ConversationType::Group | ConversationType::Public);
        let people = !matches!(conversation.kind, ConversationType::NoteToSelf | ConversationType::Changelog);
        let public = conversation.kind == ConversationType::Public;
        // Talk keeps a breakout room's guests and openness to its parent.
        let breakout_room = conversation.object_type == "room";
        let guests = moderator && group && !breakout_room;
        Offers {
            edit: moderator && group,
            picture: moderator && group && talk.has("avatar"),
            people,
            add_people: moderator && (group || conversation.kind == ConversationType::OneToOne),
            bans: moderator && talk.has("ban-v1"),
            level: people && talk.has("notification-levels"),
            calls: people && talk.has("notification-calls"),
            important: people && talk.has("important-conversations"),
            sensitive: people && talk.has("sensitive-conversations"),
            archive: talk.has("archived-conversations-v2"),
            read_only: moderator && group,
            expiration: moderator && people && talk.has("message-expiration"),
            lobby: moderator && group && talk.has("webinary-lobby"),
            mentions: moderator && group && talk.has("mention-permissions"),
            listable: moderator && group && !breakout_room && talk.has("listable-rooms"),
            permissions: moderator && group,
            guests,
            link: (guests || public) && (public || moderator),
            passwords_forced: talk.config.pointer("/conversations/force-passwords").and_then(|value| value.as_bool()).unwrap_or(false),
            clear_history: moderator && conversation.kind != ConversationType::Changelog && talk.has("clear-history"),
            leave: conversation.can_leave_conversation,
            delete: conversation.can_delete_conversation,
        }
    }

    /// Whether any of the conversation's own settings is offered (Linux's Settings page has rows, the Mac's Info tab
    /// its Conversation Settings section).
    pub fn settings(&self) -> bool {
        self.read_only || self.expiration || self.lobby || self.mentions || self.listable || self.permissions
    }

    /// Whether the moderators' part is offered: the conversation's own settings, guests, Clear History or Delete
    /// (Linux's Conversation Settings row and its page, the Mac's Settings tab). A member has none: what they may do
    /// (notifications, archive, leave, the link while guests may join) is on the first page or the Info tab.
    pub fn moderation(&self) -> bool {
        self.settings() || self.guests || self.clear_history || self.delete
    }

    /// Whether any notification row is offered.
    pub fn notifications(&self) -> bool {
        self.level || self.calls || self.important || self.sensitive
    }
}

/// A participant's line under the name: their role, their status message or status, and whether they are in the
/// call ("Moderator · Online · In the call").
pub fn participant_line(participant: &Participant) -> String {
    use talk_api::conversations::ParticipantType;
    let mut details = Vec::new();
    match participant.participant_type {
        // Translators: a participant's role, under their name: the one who made the conversation.
        ParticipantType::Owner => details.push(tr("Owner").to_string()),
        kind if kind.is_moderator() => details.push(tr("Moderator").to_string()),
        _ if participant.is_guest() => details.push(tr("Guest").to_string()),
        _ => {}
    }
    if participant.is_collective() {
        details.push(if participant.actor_type == "groups" { tr("Group").to_string() } else { tr("Team").to_string() });
    }
    if let Some(message) = participant.status_message.as_ref().filter(|message| !message.is_empty()) {
        let icon = participant.status_icon.as_deref().unwrap_or_default();
        details.push(format!("{icon} {message}").trim().to_string());
    } else if let Some(status) = participant.status.as_deref().filter(|status| crate::statuses::dot(Some(status)).is_some()) {
        // Only a status with a dot (online, away, busy, do not disturb), in the core's words.
        details.push(crate::statuses::words(crate::statuses::parse(status)).to_string());
    }
    if participant.in_call() {
        details.push(tr("In the call").to_string());
    }
    details.join(" · ")
}

/// Who Add People leaves out: the account (`store::identities`), and each participant by what the picker offers them
/// as (an email guest by the address they were invited at, as their id is a hash; one's other account in a federated
/// pair's conversation by its cloud id, as any federated participant). One's other account not yet in is offered:
/// adding it is how a pair is made.
pub fn already_in<'a>(own: &'a crate::store::identities::Own, participants: &'a [Participant]) -> Vec<(ParticipantSource, &'a str)> {
    let mut hidden = vec![(ParticipantSource::Users, own.user_id.as_str())];
    for participant in participants {
        if let Some(source) = ParticipantSource::from_actor_type(&participant.actor_type) {
            let id = participant.invited_actor_id.as_deref().filter(|_| source == ParticipantSource::Emails).unwrap_or(&participant.actor_id);
            hidden.push((source, id));
        }
    }
    hidden
}

/// Edit…'s Save: the name where it changed and is not empty, then the description where it changed, each trimmed.
pub async fn edit(client: &talk_api::Client, old: &Conversation, name: &str, description: &str) -> talk_api::Result<()> {
    let (name, description) = (name.trim(), description.trim());
    if !name.is_empty() && name != old.name {
        client.rename_conversation(&IntentTicket::person(), &old.token, name).await?;
    }
    if description != old.description {
        client.set_description(&IntentTicket::person(), &old.token, description).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk(features: &[&str], config: serde_json::Value) -> TalkCapabilities {
        TalkCapabilities {
            version: String::new(),
            features: features.iter().map(|feature| feature.to_string()).collect(),
            chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config,
        }
    }

    fn every_feature() -> TalkCapabilities {
        talk(
            &[
                "avatar", "ban-v1", "notification-levels", "notification-calls", "important-conversations", "sensitive-conversations", "archived-conversations-v2",
                "message-expiration", "webinary-lobby", "mention-permissions", "listable-rooms", "clear-history",
            ],
            serde_json::Value::Null,
        )
    }

    fn conversation(fields: serde_json::Value) -> Conversation {
        let mut base = serde_json::json!({
            "id": 1, "token": "t", "type": 2, "displayName": "C", "participantType": 1, "permissions": 254, "lastActivity": 1,
            "canLeaveConversation": true, "canDeleteConversation": true
        });
        base.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn a_moderator_of_a_group_is_offered_every_setting() {
        let offers = Offers::of(&conversation(serde_json::json!({})), &every_feature());
        assert!(offers.edit && offers.picture && offers.add_people && offers.bans && offers.settings());
        assert!(offers.read_only && offers.expiration && offers.lobby && offers.mentions && offers.listable && offers.permissions);
        assert!(offers.guests && offers.link, "a moderator gets the link before guests are allowed");
        assert!(offers.clear_history && offers.leave && offers.delete && offers.notifications());
        assert!(offers.moderation(), "the moderators' page or tab");
    }

    #[test]
    fn a_member_has_notifications_and_leaving_only() {
        let member = conversation(serde_json::json!({"participantType": 3, "canDeleteConversation": false}));
        let offers = Offers::of(&member, &every_feature());
        assert!(!offers.edit && !offers.picture && !offers.add_people && !offers.bans && !offers.settings());
        assert!(!offers.guests && !offers.link && !offers.clear_history && !offers.delete);
        assert!(offers.people && offers.notifications() && offers.leave && offers.archive);
        assert!(!offers.moderation(), "no settings page or tab for a member");
        // An open conversation shows its link to everyone in it, on the first page: still no settings for them.
        let public = Offers::of(&conversation(serde_json::json!({"type": 3, "participantType": 3, "canDeleteConversation": false})), &every_feature());
        assert!(public.link && !public.moderation());
    }

    #[test]
    fn a_feature_the_server_lacks_is_not_offered() {
        let offers = Offers::of(&conversation(serde_json::json!({})), &talk(&[], serde_json::Value::Null));
        assert!(offers.read_only && offers.permissions && offers.edit, "these need no feature");
        assert!(!offers.picture && !offers.bans && !offers.level && !offers.calls && !offers.lobby && !offers.expiration && !offers.clear_history);
    }

    #[test]
    fn a_note_to_self_and_a_breakout_room_are_shaped_as_talk_has_them() {
        let note = Offers::of(&conversation(serde_json::json!({"type": 6})), &every_feature());
        assert!(!note.people && !note.notifications() && !note.expiration && !note.add_people);
        let room = Offers::of(&conversation(serde_json::json!({"objectType": "room"})), &every_feature());
        assert!(!room.guests && !room.listable && room.lobby);
        let one = Offers::of(&conversation(serde_json::json!({"type": 1})), &every_feature());
        assert!(one.add_people && !one.edit && !one.read_only, "a one-to-one becomes a group by adding someone");
    }

    #[test]
    fn forced_passwords_are_read_from_the_config() {
        let forced = talk(&[], serde_json::json!({"conversations": {"force-passwords": true}}));
        assert!(Offers::of(&conversation(serde_json::json!({})), &forced).passwords_forced);
    }

    #[test]
    fn permissions_show_and_toggle_as_bits() {
        let all = shown_defaults(permissions::DEFAULT);
        assert!(PERMISSIONS.iter().all(|(bit, _)| all & bit != 0) && all & permissions::REACT != 0);
        assert_eq!(shown_defaults(permissions::CUSTOM | permissions::CHAT), permissions::CUSTOM | permissions::CHAT);
        assert_eq!(toggled(permissions::CUSTOM | permissions::CHAT, permissions::JOIN_CALL, true), Some(permissions::CHAT | permissions::JOIN_CALL));
        assert_eq!(toggled(permissions::CHAT, permissions::CHAT, true), None);
        assert_eq!(toggled(permissions::CHAT, permissions::CHAT, false), Some(0));
    }

    #[test]
    fn choices_are_found_by_value() {
        assert_eq!(expiration_index(3600), 1);
        assert_eq!(expiration_index(42), 0);
        assert_eq!(level_index(&conversation(serde_json::json!({"notificationLevel": 3}))), 2);
        assert_eq!(level_index(&conversation(serde_json::json!({"notificationLevel": 0}))), 1, "a group's default is mentions");
    }

    fn participant(fields: serde_json::Value) -> Participant {
        let mut base = serde_json::json!({"attendeeId": 1, "actorType": "users", "actorId": "bob", "displayName": "Bob", "participantType": 3});
        base.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn a_participants_line_says_role_status_and_call() {
        assert_eq!(participant_line(&participant(serde_json::json!({"participantType": 2, "status": "online", "inCall": 1}))), "Moderator · Online · In the call");
        assert_eq!(participant_line(&participant(serde_json::json!({"status": "away", "statusMessage": "Lunch", "statusIcon": "🍕"}))), "🍕 Lunch");
        assert_eq!(participant_line(&participant(serde_json::json!({"actorType": "groups"}))), "Group");
        assert_eq!(participant_line(&participant(serde_json::json!({"actorType": "guests", "participantType": 4}))), "Guest");
    }

    #[test]
    fn add_people_leaves_out_the_account_and_those_in() {
        let list = vec![participant(serde_json::json!({})), participant(serde_json::json!({"actorType": "emails", "actorId": "hash", "invitedActorId": "a@example.com"}))];
        let own = crate::store::identities::Own::user("me");
        assert_eq!(already_in(&own, &list), vec![(ParticipantSource::Users, "me"), (ParticipantSource::Users, "bob"), (ParticipantSource::Emails, "a@example.com")]);
    }
}
