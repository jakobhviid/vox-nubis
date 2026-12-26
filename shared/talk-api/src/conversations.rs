//! The conversation list and one conversation (Talk's conversation API, v4): listing, open conversations to join,
//! making one, favourites, avatars, a conversation's own capabilities, and the conversation of a file. Changing a
//! conversation's settings is [`crate::settings`]; its participants, [`crate::participants`].

use crate::IntentTicket;
use crate::breakout::{BreakoutRoomMode, BreakoutRoomStatus};
use crate::capabilities::TalkCapabilities;
use crate::chat::{Message, BASE as V1};
use crate::ocs::{self, header_i64, header_string, OcsRequest};
use crate::serde_lenient::{object_or_empty, EachOrSkip};
use crate::{Client, Result};
use serde::{Deserialize, Serialize};

pub(crate) const BASE: &str = "ocs/v2.php/apps/spreed/api/v4";

/// A conversation's `lastMessage` ([`Conversation::last_message`]): as [`object_or_empty`], with a proxy's missing
/// `id` and `token` taken as 0 and empty, so the conversation is not left out of the list for want of them.
fn last_message<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<Option<Message>, D::Error> {
    let mut value = serde_json::Value::deserialize(deserializer)?;
    if let Some(object) = value.as_object_mut() {
        object.entry("id").or_insert(serde_json::Value::from(0));
        object.entry("token").or_insert(serde_json::Value::from(""));
    }
    object_or_empty(value).map_err(serde::de::Error::custom)
}

impl Client {
    /// The account's conversations. With `modified_since` (the last list's
    /// [`modified_before`](ConversationList::modified_before)), only those with activity since; Talk warns that this
    /// misses conversations the account left or was removed from, so a full list is fetched now and then.
    pub async fn conversations(&self, modified_since: Option<i64>) -> Result<ConversationList> {
        self.require_credentials("the conversation list")?;
        let mut request = self
            .request(reqwest::Method::GET, &format!("{BASE}/room"))?
            .query(&[("noStatusUpdate", "1"), ("includeStatus", "true")]);
        if let Some(since) = modified_since {
            request = request.query(&[("modifiedSince", since)]);
        }
        let answer = ocs::send::<EachOrSkip<Conversation>>(request, "the conversation list").await?;
        Ok(ConversationList {
            conversations: answer.data.0,
            talk_hash: header_string(&answer.headers, "X-Nextcloud-Talk-Hash"),
            modified_before: header_i64(&answer.headers, "X-Nextcloud-Talk-Modified-Before"),
        })
    }

    /// The conversation's link, the address that opens it in Talk's web app: for participants, and for guests while
    /// it is public ([`Client::set_public`]).
    pub fn conversation_link(&self, token: &str) -> String {
        link_under(self.base(), token)
    }

    /// One conversation, by its token.
    pub async fn conversation(&self, token: &str) -> Result<Conversation> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/room/{token}"))?;
        Ok(ocs::send(request, "a conversation").await?.data)
    }

    /// The account's note-to-self conversation, made if it has none (capability `note-to-self`).
    pub async fn note_to_self(&self) -> Result<Conversation> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/room/note-to-self"))?;
        Ok(ocs::send(request, "note to self").await?.data)
    }

    /// Makes a conversation: one-to-one with a user (`invite` is their id), or a group or public one with a name.
    pub async fn create_conversation(&self, ticket: &IntentTicket, new: &NewConversation) -> Result<Conversation> {
        self.ticketed(ticket);
        self.require_credentials("making a conversation")?;
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/room"))?.json(new);
        Ok(ocs::send(request, "making a conversation").await?.data)
    }

    /// Marks a conversation a favourite, or not.
    pub async fn set_favorite(&self, ticket: &IntentTicket, token: &str, favorite: bool) -> Result<()> {
        self.ticketed(ticket);
        let method = if favorite { reqwest::Method::POST } else { reqwest::Method::DELETE };
        let request = self.request(method, &format!("{BASE}/room/{token}/favorite"))?;
        ocs::send::<serde_json::Value>(request, "favourite").await.map(|_| ())
    }

    /// A conversation's avatar, as image bytes (an SVG or PNG; `dark` for the dark style's). The avatar API is v1:
    /// v4 answers an OCS error.
    pub async fn conversation_avatar(&self, token: &str, dark: bool) -> Result<Vec<u8>> {
        let path = if dark { format!("{V1}/room/{token}/avatar/dark") } else { format!("{V1}/room/{token}/avatar") };
        let response = self.request(reqwest::Method::GET, &path)?.ocs().send().await?;
        let status = response.status();
        if !status.is_success() {
            return Err(crate::Error::Status { what: "an avatar", status: status.as_u16(), message: None });
        }
        Ok(response.bytes().await?.to_vec())
    }

    /// Open conversations the account may join without an invitation (capability `listable-rooms`), matching
    /// `search` when given.
    pub async fn open_conversations(&self, search: &str) -> Result<Vec<Conversation>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/listed-room"))?.query(&[("searchTerm", search)]);
        Ok(ocs::send::<EachOrSkip<_>>(request, "open conversations").await?.data.0)
    }

    /// The conversation's own Talk capabilities (capability `federation-v1`): the server's, or for a conversation
    /// hosted on another server, that server's. An empty object (Talk disabled) reads as `None`.
    pub async fn conversation_capabilities(&self, token: &str) -> Result<Option<TalkCapabilities>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/room/{token}/capabilities"))?;
        let answer = ocs::send::<serde_json::Value>(request, "the conversation's capabilities").await?;
        TalkCapabilities::from_talk_json(answer.data)
            .map_err(|detail| crate::Error::Protocol { what: "the conversation's capabilities", detail })
    }

    /// The token of the conversation about a file, by the file's id (Files' sidebar chat): made on first ask. Only
    /// for a file shared with others, which the account can see; anything else is 404. Until the account joins it
    /// (its session, [`crate::signaling`]), the conversation reads as a public one with participant type 4 and
    /// neither name nor object.
    pub async fn conversation_for_file(&self, file_id: &str) -> Result<String> {
        let request = self.request(reqwest::Method::GET, &format!("{V1}/file/{file_id}"))?;
        let answer = ocs::send::<serde_json::Value>(request, "a file's conversation").await?;
        answer
            .data
            .get("token")
            .and_then(|token| token.as_str())
            .map(str::to_string)
            .ok_or(crate::Error::Protocol { what: "a file's conversation", detail: "no token".into() })
    }
}

/// A conversation's link under a server's address. It goes through `index.php`, which every server answers, whether
/// or not its web server hides it from addresses.
fn link_under(base: &url::Url, token: &str) -> String {
    format!("{}index.php/call/{token}", base.as_str())
}

/// The list, with the headers that say when to refresh the capabilities and where to continue from.
#[derive(Clone, Debug)]
pub struct ConversationList {
    pub conversations: Vec<Conversation>,
    /// Changes when the capabilities or signaling settings do: fetch them again then.
    pub talk_hash: Option<String>,
    /// The `modified_since` for the next, incremental, list.
    pub modified_before: Option<i64>,
}

/// Talk's conversation types.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum ConversationType {
    OneToOne,
    Group,
    Public,
    Changelog,
    /// A one-to-one whose other person was deleted.
    FormerOneToOne,
    NoteToSelf,
    Other(u8),
}

impl From<u8> for ConversationType {
    fn from(value: u8) -> Self {
        match value {
            1 => Self::OneToOne,
            2 => Self::Group,
            3 => Self::Public,
            4 => Self::Changelog,
            5 => Self::FormerOneToOne,
            6 => Self::NoteToSelf,
            other => Self::Other(other),
        }
    }
}

impl From<ConversationType> for u8 {
    fn from(value: ConversationType) -> Self {
        match value {
            ConversationType::OneToOne => 1,
            ConversationType::Group => 2,
            ConversationType::Public => 3,
            ConversationType::Changelog => 4,
            ConversationType::FormerOneToOne => 5,
            ConversationType::NoteToSelf => 6,
            ConversationType::Other(other) => other,
        }
    }
}

/// The account's role in a conversation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum ParticipantType {
    Owner,
    Moderator,
    User,
    Guest,
    UserFollowingPublicLink,
    GuestModerator,
    Other(u8),
}

impl From<u8> for ParticipantType {
    fn from(value: u8) -> Self {
        match value {
            1 => Self::Owner,
            2 => Self::Moderator,
            3 => Self::User,
            4 => Self::Guest,
            5 => Self::UserFollowingPublicLink,
            6 => Self::GuestModerator,
            other => Self::Other(other),
        }
    }
}

impl From<ParticipantType> for u8 {
    fn from(value: ParticipantType) -> Self {
        match value {
            ParticipantType::Owner => 1,
            ParticipantType::Moderator => 2,
            ParticipantType::User => 3,
            ParticipantType::Guest => 4,
            ParticipantType::UserFollowingPublicLink => 5,
            ParticipantType::GuestModerator => 6,
            ParticipantType::Other(other) => other,
        }
    }
}

impl ParticipantType {
    pub fn is_moderator(self) -> bool {
        matches!(self, Self::Owner | Self::Moderator | Self::GuestModerator)
    }
}

/// Permission bits (`permissions`): what the account may do in the conversation.
pub mod permissions {
    /// Follow the next level (attendee, then call, then conversation).
    pub const DEFAULT: u32 = 0;
    /// Set with any custom permissions, so that removing every other bit still means something.
    pub const CUSTOM: u32 = 1;
    pub const START_CALL: u32 = 2;
    pub const JOIN_CALL: u32 = 4;
    pub const IGNORE_LOBBY: u32 = 8;
    pub const PUBLISH_AUDIO: u32 = 16;
    pub const PUBLISH_VIDEO: u32 = 32;
    pub const PUBLISH_SCREEN: u32 = 64;
    pub const CHAT: u32 = 128;
    /// Separate from `CHAT` from Nextcloud 34; before, reacting needed `CHAT`.
    pub const REACT: u32 = 256;
}

/// How a conversation notifies the account of messages (`notificationLevel`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum NotificationLevel {
    /// The server's default: always in a one-to-one, on mention elsewhere.
    Default,
    Always,
    Mention,
    Never,
}

impl From<u8> for NotificationLevel {
    fn from(value: u8) -> Self {
        match value {
            1 => Self::Always,
            2 => Self::Mention,
            3 => Self::Never,
            _ => Self::Default,
        }
    }
}

impl From<NotificationLevel> for u8 {
    fn from(value: NotificationLevel) -> Self {
        match value {
            NotificationLevel::Default => 0,
            NotificationLevel::Always => 1,
            NotificationLevel::Mention => 2,
            NotificationLevel::Never => 3,
        }
    }
}

impl NotificationLevel {
    /// What the default means in a conversation of this type.
    pub fn effective(self, kind: ConversationType) -> NotificationLevel {
        match (self, kind) {
            (Self::Default, ConversationType::OneToOne) => Self::Always,
            (Self::Default, _) => Self::Mention,
            (level, _) => level,
        }
    }
}

/// Who can find and join a conversation without an invitation (`listable`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum Listable {
    /// Participants only.
    None,
    /// Users with an account, not those of the Guests app.
    Users,
    /// Every user, those of the Guests app too.
    Everyone,
}

impl From<u8> for Listable {
    fn from(value: u8) -> Self {
        match value {
            1 => Self::Users,
            2 => Self::Everyone,
            _ => Self::None,
        }
    }
}

impl From<Listable> for u8 {
    fn from(value: Listable) -> Self {
        match value {
            Listable::None => 0,
            Listable::Users => 1,
            Listable::Everyone => 2,
        }
    }
}

/// A conversation, as the account sees it. The fields the apps use; Talk sends more. Written back as JSON that reads
/// the same, for the cached list (`vox_core::files`).
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub id: i64,
    pub token: String,
    #[serde(rename = "type")]
    pub kind: ConversationType,
    #[serde(default)]
    pub name: String,
    pub display_name: String,
    #[serde(default)]
    pub description: String,
    pub participant_type: ParticipantType,
    #[serde(default)]
    pub actor_type: String,
    #[serde(default)]
    pub actor_id: String,
    #[serde(default)]
    pub permissions: u32,
    /// The account's attendee id here.
    #[serde(default)]
    pub attendee_id: i64,
    /// The account's own permissions, when custom; `0` when they follow the defaults.
    #[serde(default)]
    pub attendee_permissions: u32,
    /// What new participants get (`0`: the server's default).
    #[serde(default)]
    pub default_permissions: u32,
    #[serde(default)]
    pub call_permissions: u32,
    /// 1 when the conversation is read-only.
    #[serde(default)]
    pub read_only: u8,
    #[serde(default)]
    pub has_call: bool,
    /// When the call started, in seconds since the epoch; 0 without a call. Tells one call from the next.
    #[serde(default)]
    pub call_start_time: i64,
    /// This client's session's in-call flags ([`crate::signaling::flags`]); 0 when not in the call.
    #[serde(default)]
    pub participant_flags: u8,
    #[serde(default)]
    pub can_start_call: bool,
    #[serde(default)]
    pub can_leave_conversation: bool,
    #[serde(default)]
    pub can_delete_conversation: bool,
    pub last_activity: i64,
    #[serde(default)]
    pub is_favorite: bool,
    #[serde(default)]
    pub is_archived: bool,
    /// The raw `notificationLevel`; [`Conversation::notifications`] reads it.
    #[serde(default)]
    pub notification_level: u8,
    /// Whether calls ring for the account (`notificationCalls`, 1 on).
    #[serde(default)]
    pub notification_calls: u8,
    #[serde(default)]
    pub has_password: bool,
    #[serde(default = "default_listable")]
    pub listable: Listable,
    /// 1 when the lobby is on: only moderators can chat and call.
    #[serde(default)]
    pub lobby_state: u8,
    /// When the lobby opens by itself, seconds since the epoch; 0 when it does not.
    #[serde(default)]
    pub lobby_timer: i64,
    /// 1 when only moderators may mention `@all`.
    #[serde(default)]
    pub mention_permissions: u8,
    /// Important conversations notify even when the account is on Do not disturb (capability
    /// `important-conversations`).
    #[serde(default)]
    pub is_important: bool,
    /// Sensitive conversations show no message preview in the list or in notifications (capability
    /// `sensitive-conversations`).
    #[serde(default)]
    pub is_sensitive: bool,
    /// The account's own tags on it (capability `conversation-tags`; [`crate::settings`]).
    #[serde(default)]
    pub tag_ids: Vec<String>,
    /// The newest pinned message; 0 when none (capability `pinned-messages`).
    #[serde(default)]
    pub last_pinned_id: i64,
    /// The pinned message the account hid; the banner shows only a newer pin.
    #[serde(default)]
    pub hidden_pinned_id: i64,
    /// The account's scheduled messages here (capability `scheduled-messages`).
    #[serde(default)]
    pub has_scheduled_messages: i64,
    /// Bits of the conversation's attributes (preserved 2, classified 4, channel 8, announcement 16).
    #[serde(default)]
    pub attributes: u32,
    #[serde(default)]
    pub unread_messages: u32,
    #[serde(default)]
    pub unread_mention: bool,
    #[serde(default)]
    pub unread_mention_direct: bool,
    #[serde(default)]
    pub last_read_message: i64,
    /// The last message everyone with public read status has read: the "read" mark on one's own messages.
    #[serde(default)]
    pub last_common_read_message: i64,
    /// `[]` when there is none; never carries `parent` or `reactionsSelf`. A federated conversation's copy on the
    /// invited account's server (a proxy) names neither the message's `id` nor its `token` (Talk 24 and 25): read
    /// with `id` 0 and an empty token, the rest as the host's.
    #[serde(default, deserialize_with = "last_message")]
    pub last_message: Option<Message>,
    /// Seconds after which messages expire; 0 when they do not.
    #[serde(default)]
    pub message_expiration: i64,
    #[serde(default)]
    pub avatar_version: String,
    #[serde(default)]
    pub is_custom_avatar: bool,
    /// One-to-one conversations' other person's status, when asked for (`online`, `away`, `dnd`, `offline`).
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub status_message: Option<String>,
    #[serde(default)]
    pub status_icon: Option<String>,
    #[serde(default)]
    pub status_clear_at: Option<i64>,
    /// What the conversation is about: `room` for a breakout room ([`crate::breakout`]), `file`, `event`, ...
    #[serde(default)]
    pub object_type: String,
    /// The object's id: for a breakout room, its parent's token.
    #[serde(default)]
    pub object_id: String,
    /// How a parent's breakout rooms are filled (capability `breakout-rooms-v1`; [`crate::breakout`]).
    #[serde(default)]
    pub breakout_room_mode: BreakoutRoomMode,
    /// A parent's breakout rooms open or closed, or a breakout room asking for help.
    #[serde(default)]
    pub breakout_room_status: BreakoutRoomStatus,
    /// The call's recording (capability `recording-v1`): one of [`crate::signaling::recording`].
    #[serde(default)]
    pub call_recording: u8,
    /// 1 when a moderator asks everyone to agree to being recorded before joining the call (capability
    /// `recording-consent`); whether that applies depends on `config => call => recording-consent`
    /// ([`Conversation::needs_recording_consent`]).
    #[serde(default)]
    pub recording_consent: u8,
    /// A federated conversation's host (capability `federation-v1`): the base URL of the server it lives on, with
    /// its scheme (`https://cloud.example.com`); none on the host's own copy and in a conversation not federated.
    #[serde(default)]
    pub remote_server: Option<String>,
    /// A federated conversation's token on its host; none where [`Conversation::remote_server`] is.
    #[serde(default)]
    pub remote_token: Option<String>,
}

fn default_listable() -> Listable {
    Listable::None
}

impl Conversation {
    /// When the account is notified of messages here.
    pub fn notifications(&self) -> NotificationLevel {
        NotificationLevel::from(self.notification_level)
    }

    /// The pinned message to show as a banner: the newest pin, unless the account hid it.
    pub fn pinned_to_show(&self) -> Option<i64> {
        (self.last_pinned_id > 0 && self.last_pinned_id != self.hidden_pinned_id).then_some(self.last_pinned_id)
    }

    pub fn lobby_on(&self) -> bool {
        self.lobby_state == 1
    }

    /// When the lobby opens by itself, while it is on and has a time.
    pub fn lobby_opens_at(&self) -> Option<i64> {
        (self.lobby_on() && self.lobby_timer > 0).then_some(self.lobby_timer)
    }

    pub fn can(&self, permission: u32) -> bool {
        self.permissions & permission != 0
    }

    /// Whether the account can post into it now.
    /// Whether this client's session is in the conversation's call.
    pub fn in_call(&self) -> bool {
        self.participant_flags & crate::signaling::flags::IN_CALL != 0
    }

    pub fn can_chat(&self) -> bool {
        self.read_only == 0 && self.can(permissions::CHAT)
    }

    /// Whether joining its call needs the person's agreement to being recorded (Talk's call API): the server's
    /// `config => call => recording-consent` is 1 (always), or 2 (the moderators' choice) and this conversation
    /// asks for it. Talk answers 400 to a join without it.
    pub fn needs_recording_consent(&self, server_setting: u64) -> bool {
        server_setting == 1 || (server_setting == 2 && self.recording_consent == 1)
    }
}

/// A conversation to make.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewConversation {
    pub room_type: ConversationType,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invite: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_name: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_conversation_without_a_last_message() {
        let body = r#"{"id":3,"token":"abc123","type":2,"name":"Lab group","displayName":"Lab group",
            "participantType":1,"permissions":254,"readOnly":0,"lastActivity":1765990000,"unreadMessages":2,
            "lastMessage":[],"lastReadMessage":10,"lastCommonReadMessage":9}"#;
        let conversation: Conversation = serde_json::from_str(body).unwrap();
        assert_eq!(conversation.kind, ConversationType::Group);
        assert!(conversation.participant_type.is_moderator());
        assert!(conversation.last_message.is_none());
        assert!(conversation.can_chat());
        assert_eq!(conversation.notifications(), NotificationLevel::Default);
        assert_eq!(conversation.listable, Listable::None);
        assert!(conversation.pinned_to_show().is_none());
    }

    #[test]
    fn reads_talk_25s_fields() {
        let body = r#"{"id":13,"token":"t","type":2,"displayName":"Probe","participantType":1,"lastActivity":1,
            "notificationLevel":1,"notificationCalls":1,"listable":2,"lobbyState":1,"lobbyTimer":99,"hasPassword":true,
            "isImportant":true,"isSensitive":false,"tagIds":["7"],"lastPinnedId":142,"hiddenPinnedId":142,
            "hasScheduledMessages":0,"attributes":0,"attendeeId":16,"defaultPermissions":0,"mentionPermissions":1}"#;
        let conversation: Conversation = serde_json::from_str(body).unwrap();
        assert_eq!(conversation.notifications(), NotificationLevel::Always);
        assert_eq!(conversation.listable, Listable::Everyone);
        assert!(conversation.lobby_on() && conversation.has_password && conversation.is_important);
        assert_eq!(conversation.tag_ids, vec!["7".to_string()]);
        assert!(conversation.pinned_to_show().is_none(), "the account hid the newest pin");
    }

    #[test]
    fn a_conversation_written_back_reads_the_same() {
        let body = r#"{"id":13,"token":"t","type":1,"displayName":"Probe","participantType":7,"lastActivity":1,
            "isSensitive":true,"tagIds":["7"],"breakoutRoomMode":2,"listable":1,"status":"dnd","unreadMessages":3,
            "lastMessage":{"id":5,"token":"t","actorType":"users","actorId":"ann","actorDisplayName":"Ann",
            "timestamp":1,"messageType":"comment","message":"Hi {mention-user1}","messageParameters":{}}}"#;
        let conversation: Conversation = serde_json::from_str(body).unwrap();
        let written = serde_json::to_string(&conversation).unwrap();
        assert_eq!(serde_json::from_str::<Conversation>(&written).unwrap(), conversation);
        let without_message = Conversation { last_message: None, ..conversation };
        let written = serde_json::to_string(&without_message).unwrap();
        assert_eq!(serde_json::from_str::<Conversation>(&written).unwrap(), without_message);
    }

    #[test]
    fn the_lobby_opens_by_itself_only_while_it_is_on() {
        let body = |state: u8, timer: i64| format!(r#"{{"id":1,"token":"t","type":2,"displayName":"L","participantType":1,"lastActivity":1,"lobbyState":{state},"lobbyTimer":{timer}}}"#);
        assert_eq!(serde_json::from_str::<Conversation>(&body(1, 99)).unwrap().lobby_opens_at(), Some(99));
        assert_eq!(serde_json::from_str::<Conversation>(&body(1, 0)).unwrap().lobby_opens_at(), None, "on, with no time");
        assert_eq!(serde_json::from_str::<Conversation>(&body(0, 99)).unwrap().lobby_opens_at(), None, "off");
    }

    #[test]
    fn a_conversations_link_goes_through_index_php_under_the_server() {
        let base = crate::base_url("https://example.com/nextcloud").unwrap();
        assert_eq!(link_under(&base, "abc123"), "https://example.com/nextcloud/index.php/call/abc123");
        assert_eq!(link_under(&crate::base_url("cloud.example.com").unwrap(), "t"), "https://cloud.example.com/index.php/call/t");
    }

    #[test]
    fn recording_consent_follows_the_server_and_the_conversation() {
        let body = |consent: u8| {
            format!(r#"{{"id":1,"token":"t","type":2,"displayName":"R","participantType":3,"lastActivity":1,"callRecording":2,"recordingConsent":{consent}}}"#)
        };
        let asks: Conversation = serde_json::from_str(&body(1)).unwrap();
        let free: Conversation = serde_json::from_str(&body(0)).unwrap();
        assert_eq!(asks.call_recording, crate::signaling::recording::AUDIO);
        assert!(asks.needs_recording_consent(1) && free.needs_recording_consent(1), "the server asks everywhere");
        assert!(asks.needs_recording_consent(2) && !free.needs_recording_consent(2), "moderators choose");
        assert!(!asks.needs_recording_consent(0), "no recording, no consent");
    }

    #[test]
    fn the_default_notification_level_depends_on_the_type() {
        assert_eq!(NotificationLevel::Default.effective(ConversationType::OneToOne), NotificationLevel::Always);
        assert_eq!(NotificationLevel::Default.effective(ConversationType::Group), NotificationLevel::Mention);
        assert_eq!(NotificationLevel::Never.effective(ConversationType::OneToOne), NotificationLevel::Never);
    }

    /// A one-to-one as Talk 25 lists it (the lab's), statuses `null` and the last message a call missed.
    const TALK_25_ONE_TO_ONE: &str = r#"{"id":11,"token":"rwnyzu5q","type":1,"name":"bob","displayName":"Bob","objectType":"","objectId":"","participantType":1,"participantFlags":0,"readOnly":0,"hasPassword":false,"hasCall":false,"callStartTime":0,"callRecording":0,"canStartCall":true,"lastActivity":1797930743,"lastReadMessage":272,"unreadMessages":0,"unreadMention":false,"unreadMentionDirect":false,"isFavorite":false,"canLeaveConversation":true,"canDeleteConversation":false,"notificationLevel":1,"notificationCalls":1,"lobbyState":0,"lobbyTimer":0,"lastPing":0,"sessionId":"0","sipEnabled":0,"actorType":"users","actorId":"alice","attendeeId":13,"permissions":510,"attendeePermissions":0,"callPermissions":0,"defaultPermissions":0,"canEnableSIP":false,"attendeePin":"","description":"","lastCommonReadMessage":272,"listable":0,"callFlag":0,"messageExpiration":0,"avatarVersion":"5bddd461","isCustomAvatar":false,"breakoutRoomMode":0,"breakoutRoomStatus":0,"recordingConsent":0,"mentionPermissions":0,"liveTranscriptionLanguageId":"","lastPinnedId":0,"hiddenPinnedId":0,"isArchived":false,"isImportant":false,"isSensitive":false,"tagIds":[],"hasScheduledMessages":0,"attributes":0,"status":"online","statusIcon":null,"statusMessage":null,"statusClearAt":null,"lastMessage":{"id":272,"token":"rwnyzu5q","actorType":"users","actorId":"bob","actorDisplayName":"Bob","timestamp":1797930743,"message":"Missed call","messageParameters":{"user":{"type":"user","id":"bob","name":"Bob","mention-id":"bob"}},"systemMessage":"call_missed","messageType":"system","isReplyable":false,"referenceId":"","reactions":{},"expirationTimestamp":0,"markdown":false,"threadId":272}}"#;

    #[test]
    fn reads_a_talk_25_one_to_one() {
        let conversation: Conversation = crate::serde_lenient::from_value(serde_json::from_str(TALK_25_ONE_TO_ONE).unwrap()).unwrap();
        assert_eq!((conversation.kind, conversation.display_name.as_str()), (ConversationType::OneToOne, "Bob"));
        assert_eq!(conversation.status.as_deref(), Some("online"));
        assert!(conversation.status_message.is_none());
        assert_eq!(conversation.last_message.map(|message| message.id), Some(272));
    }

    #[test]
    fn one_conversation_of_an_unforeseen_shape_does_not_lose_the_list() {
        let mut odd: serde_json::Value = serde_json::from_str(TALK_25_ONE_TO_ONE).unwrap();
        // A string where a number belongs: that conversation alone is left out.
        odd["token"] = "odd".into();
        odd["lastActivity"] = "yesterday".into();
        // `null` where a string or a number has a default: read as missing.
        let mut nulls: serde_json::Value = serde_json::from_str(TALK_25_ONE_TO_ONE).unwrap();
        nulls["token"] = "nulls".into();
        for key in ["description", "name", "avatarVersion", "notificationLevel", "objectType", "tagIds"] {
            nulls[key] = serde_json::Value::Null;
        }
        let body = serde_json::json!([serde_json::from_str::<serde_json::Value>(TALK_25_ONE_TO_ONE).unwrap(), odd, nulls]);
        let list: crate::serde_lenient::EachOrSkip<Conversation> = crate::serde_lenient::from_value(body).unwrap();
        let tokens: Vec<&str> = list.0.iter().map(|conversation| conversation.token.as_str()).collect();
        assert_eq!(tokens, vec!["rwnyzu5q", "nulls"]);
        assert_eq!(list.0[1].description, "");
        assert_eq!(list.0[1].notifications(), NotificationLevel::Default);
    }

    #[test]
    fn reads_a_proxys_copy_whose_last_message_has_no_id() {
        // A federated conversation as the invited account's server lists it (Talk 25.0.10): its last message names
        // neither its id nor its token.
        let mut proxy: serde_json::Value = serde_json::from_str(TALK_25_ONE_TO_ONE).unwrap();
        proxy["token"] = "zq3cja4g".into();
        proxy["remoteServer"] = "http://cloud.example.org".into();
        proxy["remoteToken"] = "jougsmda".into();
        proxy["lastMessage"] = serde_json::json!({"actorType": "federated_users", "actorId": "cat@http://cloud.example.org", "actorDisplayName": "Cat",
            "timestamp": 1798318093, "expirationTimestamp": 0, "messageType": "comment", "systemMessage": "", "message": "Row check", "messageParameters": []});
        let list: crate::serde_lenient::EachOrSkip<Conversation> = crate::serde_lenient::from_value(serde_json::json!([proxy])).unwrap();
        assert_eq!(list.0.len(), 1, "the proxy's copy is listed");
        let last = list.0[0].last_message.as_ref().unwrap();
        assert_eq!((last.id, last.token.as_str(), last.message.as_str()), (0, "", "Row check"));
        assert_eq!((list.0[0].remote_server.as_deref(), list.0[0].remote_token.as_deref()), (Some("http://cloud.example.org"), Some("jougsmda")));
    }

    #[test]
    fn new_conversations_serialise_as_talk_wants() {
        let new = NewConversation { room_type: ConversationType::OneToOne, invite: Some("bob".into()), room_name: None };
        assert_eq!(serde_json::to_string(&new).unwrap(), r#"{"roomType":1,"invite":"bob"}"#);
    }
}
