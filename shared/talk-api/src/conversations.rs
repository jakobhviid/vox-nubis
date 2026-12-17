//! The conversation list and one conversation (Talk's conversation API, v4).

use crate::chat::Message;
use crate::ocs::{self, header_i64, header_string, OcsRequest};
use crate::serde_lenient::object_or_empty;
use crate::{Client, Result};
use serde::{Deserialize, Serialize};

pub(crate) const BASE: &str = "ocs/v2.php/apps/spreed/api/v4";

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
        let answer = ocs::send::<Vec<Conversation>>(request, "the conversation list").await?;
        Ok(ConversationList {
            conversations: answer.data,
            talk_hash: header_string(&answer.headers, "X-Nextcloud-Talk-Hash"),
            modified_before: header_i64(&answer.headers, "X-Nextcloud-Talk-Modified-Before"),
        })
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
    pub async fn create_conversation(&self, new: &NewConversation) -> Result<Conversation> {
        self.require_credentials("making a conversation")?;
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/room"))?.json(new);
        Ok(ocs::send(request, "making a conversation").await?.data)
    }

    /// Marks a conversation a favourite, or not.
    pub async fn set_favorite(&self, token: &str, favorite: bool) -> Result<()> {
        let method = if favorite { reqwest::Method::POST } else { reqwest::Method::DELETE };
        let request = self.request(method, &format!("{BASE}/room/{token}/favorite"))?;
        ocs::send::<serde_json::Value>(request, "favourite").await.map(|_| ())
    }

    /// A conversation's avatar, as image bytes (an SVG or PNG; `dark` for the dark style's).
    pub async fn conversation_avatar(&self, token: &str, dark: bool) -> Result<Vec<u8>> {
        let path = if dark { format!("{BASE}/room/{token}/avatar/dark") } else { format!("{BASE}/room/{token}/avatar") };
        let response = self.request(reqwest::Method::GET, &path)?.ocs().send().await?;
        let status = response.status();
        if !status.is_success() {
            return Err(crate::Error::Status { what: "an avatar", status: status.as_u16(), message: None });
        }
        Ok(response.bytes().await?.to_vec())
    }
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "u8")]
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

impl ParticipantType {
    pub fn is_moderator(self) -> bool {
        matches!(self, Self::Owner | Self::Moderator | Self::GuestModerator)
    }
}

/// Permission bits (`permissions`): what the account may do in the conversation.
pub mod permissions {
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

/// A conversation, as the account sees it. The fields the apps use; Talk sends more.
#[derive(Clone, Debug, Deserialize)]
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
    /// 1 when the conversation is read-only.
    #[serde(default)]
    pub read_only: u8,
    #[serde(default)]
    pub has_call: bool,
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
    #[serde(default)]
    pub notification_level: u8,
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
    /// `[]` when there is none; never carries `parent` or `reactionsSelf`.
    #[serde(default, deserialize_with = "object_or_empty")]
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
    pub object_type: String,
    #[serde(default)]
    pub object_id: String,
}

impl Conversation {
    pub fn can(&self, permission: u32) -> bool {
        self.permissions & permission != 0
    }

    /// Whether the account can post into it now.
    pub fn can_chat(&self) -> bool {
        self.read_only == 0 && self.can(permissions::CHAT)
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
    }

    #[test]
    fn new_conversations_serialise_as_talk_wants() {
        let new = NewConversation { room_type: ConversationType::OneToOne, invite: Some("bob".into()), room_name: None };
        assert_eq!(serde_json::to_string(&new).unwrap(), r#"{"roomType":1,"invite":"bob"}"#);
    }
}
