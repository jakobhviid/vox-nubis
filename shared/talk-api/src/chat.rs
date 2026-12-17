//! Talk's chat API (v1): history, waiting for new messages, sending, editing, deleting, read markers, mentions and
//! shared items.
//!
//! **Paging.** History goes backwards from `lastKnownMessageId` (exclusive); waiting goes forwards from it, holding
//! the request open up to `timeout` seconds until something arrives. Both answer `X-Chat-Last-Given`, the offset for
//! the next call, and `304 Not Modified` when there is nothing.
//!
//! **Echoes.** A message sent with a `referenceId` comes back with it, in the send's answer and in everyone's
//! timeline, which is how a client knows its pending message was the one that arrived (PRINCIPLES.md, 1).
//!
//! **Changes to earlier messages** arrive as system messages whose `parent` is the changed message as it is now:
//! `message_edited`, `message_deleted`, `reaction`, `reaction_revoked`, `history_cleared`. They are not shown; a
//! timeline applies them ([`Message::change`]).

use crate::conversations::Conversation;
use crate::ocs::{self, header_i64, Outcome};
use crate::rich::{self, RichParameter, Segment};
use crate::serde_lenient::{map_or_empty, non_empty_string};
use crate::{Client, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

pub(crate) const BASE: &str = "ocs/v2.php/apps/spreed/api/v1";

/// The most messages one call returns.
pub const MAX_LIMIT: u32 = 200;
/// The longest Talk holds a wait open.
pub const MAX_WAIT: Duration = Duration::from_secs(60);

impl Client {
    /// Older messages: up to `limit`, before `before` (a message id; `None` for the newest). Newest first, as Talk
    /// sends them. Does not move the read marker.
    pub async fn history(&self, token: &str, before: Option<i64>, limit: u32) -> Result<ChatPage> {
        let mut query = vec![
            ("lookIntoFuture", "0".to_string()),
            ("limit", limit.clamp(1, MAX_LIMIT).to_string()),
            ("setReadMarker", "0".to_string()),
            ("markNotificationsAsRead", "0".to_string()),
            ("noStatusUpdate", "1".to_string()),
        ];
        if let Some(before) = before {
            query.push(("lastKnownMessageId", before.to_string()));
        }
        self.receive(token, query, crate::REQUEST_TIMEOUT, "chat history").await
    }

    /// Newer messages after `after` (a message id), waiting up to `wait` (60 s at most) for one to arrive. Oldest
    /// first. `last_common_read` is the last [`ChatPage::last_common_read`], so the answer says when it changes.
    /// Does not move the read marker: [`Client::mark_read`] does, when the person has seen them.
    pub async fn wait_for_messages(
        &self,
        token: &str,
        after: i64,
        last_common_read: Option<i64>,
        wait: Duration,
        limit: u32,
    ) -> Result<ChatPage> {
        let wait = wait.min(MAX_WAIT);
        let mut query = vec![
            ("lookIntoFuture", "1".to_string()),
            ("lastKnownMessageId", after.to_string()),
            ("limit", limit.clamp(1, MAX_LIMIT).to_string()),
            ("timeout", wait.as_secs().to_string()),
            ("setReadMarker", "0".to_string()),
            ("markNotificationsAsRead", "0".to_string()),
            ("noStatusUpdate", "1".to_string()),
        ];
        if let Some(read) = last_common_read {
            query.push(("lastCommonReadId", read.to_string()));
        }
        // The request outlives the wait by a margin, so a slow answer is not taken for a dead connection, and a
        // dead one is noticed (PRINCIPLES.md, 3).
        self.receive(token, query, wait + Duration::from_secs(15), "new messages").await
    }

    /// The messages around one, `limit` each way (capability `chat-get-context`), for jumping to a reply's
    /// original or a search hit.
    pub async fn message_context(&self, token: &str, message_id: i64, limit: u32) -> Result<ChatPage> {
        let request = self
            .request(reqwest::Method::GET, &format!("{BASE}/chat/{token}/{message_id}/context"))?
            .query(&[("limit", limit.clamp(1, 100))]);
        page(ocs::send_allowing_not_modified(request, "message context").await?)
    }

    async fn receive(
        &self,
        token: &str,
        query: Vec<(&str, String)>,
        timeout: Duration,
        what: &'static str,
    ) -> Result<ChatPage> {
        self.require_credentials(what)?;
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/chat/{token}"))?.query(&query).timeout(timeout);
        page(ocs::send_allowing_not_modified(request, what).await?)
    }

    /// Sends a message. Give it a `reference_id` ([`SendMessage::reference_id`]) to recognise its echo.
    pub async fn send_message(&self, token: &str, message: &SendMessage) -> Result<Message> {
        self.require_credentials("sending a message")?;
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/chat/{token}"))?.json(message);
        Ok(ocs::send(request, "sending a message").await?.data)
    }

    /// Edits one's own message (or any, as a moderator) within 24 hours (capability `edit-messages`). Answers the
    /// `message_edited` system message, whose parent is the message as edited.
    pub async fn edit_message(&self, token: &str, message_id: i64, text: &str) -> Result<Message> {
        let request = self
            .request(reqwest::Method::PUT, &format!("{BASE}/chat/{token}/{message_id}"))?
            .json(&serde_json::json!({ "message": text }));
        Ok(ocs::send(request, "editing a message").await?.data)
    }

    /// Deletes a message within 6 hours (capability `delete-messages`). Answers the `message_deleted` system
    /// message, whose parent is the message as deleted.
    pub async fn delete_message(&self, token: &str, message_id: i64) -> Result<Message> {
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/chat/{token}/{message_id}"))?;
        Ok(ocs::send(request, "deleting a message").await?.data)
    }

    /// Moves the read marker to `last_read` (capability `chat-read-marker`; without `chat-read-last`, it is
    /// required). Talk puts it on the newest shown message at or before it: hidden system messages (edits,
    /// reactions, deletions) do not count. Answers the conversation as it is after, on servers with `federation-v1`.
    pub async fn mark_read(&self, token: &str, last_read: i64) -> Result<Option<Conversation>> {
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/chat/{token}/read"))?
            .json(&serde_json::json!({ "lastReadMessage": last_read }));
        let answer = ocs::send::<serde_json::Value>(request, "marking read").await?;
        Ok(serde_json::from_value(answer.data).ok())
    }

    /// Marks the conversation unread from its last message (capability `chat-unread`).
    pub async fn mark_unread(&self, token: &str) -> Result<Option<Conversation>> {
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/chat/{token}/read"))?;
        let answer = ocs::send::<serde_json::Value>(request, "marking unread").await?;
        Ok(serde_json::from_value(answer.data).ok())
    }

    /// Who can be mentioned, for the composer's suggestions as `@` is typed.
    pub async fn mention_suggestions(&self, token: &str, search: &str, limit: u32) -> Result<Vec<MentionSuggestion>> {
        let request = self
            .request(reqwest::Method::GET, &format!("{BASE}/chat/{token}/mentions"))?
            .query(&[("search", search), ("limit", &limit.to_string()), ("includeStatus", "true")]);
        Ok(ocs::send(request, "mention suggestions").await?.data)
    }

    /// The newest items shared into the conversation, by kind (capability `rich-object-list-media`): its media,
    /// files, links, voice messages and so on.
    pub async fn shared_overview(&self, token: &str, limit: u32) -> Result<BTreeMap<String, Vec<Message>>> {
        let request = self
            .request(reqwest::Method::GET, &format!("{BASE}/chat/{token}/share/overview"))?
            .query(&[("limit", limit)]);
        let answer = ocs::send::<serde_json::Value>(request, "shared items").await?;
        if answer.data.as_array().is_some_and(|list| list.is_empty()) {
            return Ok(BTreeMap::new());
        }
        serde_json::from_value(answer.data).map_err(|error| Error::Protocol { what: "shared items", detail: error.to_string() })
    }

    /// One kind of shared item, paged backwards from `before`.
    pub async fn shared_items(&self, token: &str, kind: SharedKind, before: Option<i64>, limit: u32) -> Result<ChatPage> {
        let mut query = vec![("objectType", kind.as_str().to_string()), ("limit", limit.to_string())];
        if let Some(before) = before {
            query.push(("lastKnownMessageId", before.to_string()));
        }
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/chat/{token}/share"))?.query(&query);
        let outcome = ocs::send_allowing_not_modified::<serde_json::Value>(request, "shared items").await?;
        match outcome {
            Outcome::NotModified { headers } => Ok(ChatPage::empty(&headers)),
            Outcome::Answer(answer) => {
                // Keyed by message id, or `[]` when empty.
                let messages: Vec<Message> = match answer.data {
                    serde_json::Value::Object(map) => map
                        .into_values()
                        .map(serde_json::from_value)
                        .collect::<std::result::Result<_, _>>()
                        .map_err(|error| Error::Protocol { what: "shared items", detail: error.to_string() })?,
                    serde_json::Value::Array(list) => list
                        .into_iter()
                        .map(serde_json::from_value)
                        .collect::<std::result::Result<_, _>>()
                        .map_err(|error| Error::Protocol { what: "shared items", detail: error.to_string() })?,
                    _ => Vec::new(),
                };
                Ok(ChatPage {
                    messages,
                    last_given: header_i64(&answer.headers, "X-Chat-Last-Given"),
                    last_common_read: header_i64(&answer.headers, "X-Chat-Last-Common-Read"),
                })
            }
        }
    }
}

fn page(outcome: Outcome<Vec<Message>>) -> Result<ChatPage> {
    Ok(match outcome {
        Outcome::NotModified { headers } => ChatPage::empty(&headers),
        Outcome::Answer(answer) => ChatPage {
            messages: answer.data,
            last_given: header_i64(&answer.headers, "X-Chat-Last-Given"),
            last_common_read: header_i64(&answer.headers, "X-Chat-Last-Common-Read"),
        },
    })
}

/// One answer of the chat: its messages (none on `304`) and the offsets it carried.
#[derive(Clone, Debug, Default)]
pub struct ChatPage {
    pub messages: Vec<Message>,
    /// The offset for the next call in the same direction.
    pub last_given: Option<i64>,
    /// The last message everyone with public read status has read, when asked for and when it is public.
    pub last_common_read: Option<i64>,
}

impl ChatPage {
    fn empty(headers: &reqwest::header::HeaderMap) -> Self {
        // A 304 carries no custom headers per Talk's docs, but read what is there.
        ChatPage {
            messages: Vec::new(),
            last_given: header_i64(headers, "X-Chat-Last-Given"),
            last_common_read: header_i64(headers, "X-Chat-Last-Common-Read"),
        }
    }
}

/// A message to send.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendMessage {
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<i64>,
    /// A random string (Talk suggests a sha256's 64 hex characters) to recognise the echo by (capability
    /// `chat-reference-id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_id: Option<String>,
    /// No notifications, even for mentions (capability `silent-send`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
}

/// Who wrote a message.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActorType {
    Users,
    Guests,
    Bots,
    Bridged,
    DeletedUsers,
    FederatedUsers,
    #[serde(other)]
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageType {
    Comment,
    CommentDeleted,
    System,
    Command,
    #[serde(rename = "voice-message")]
    VoiceMessage,
    #[serde(rename = "record-audio")]
    RecordAudio,
    #[serde(rename = "record-video")]
    RecordVideo,
    #[serde(other)]
    Other,
}

/// A chat message, as Talk sends it.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub id: i64,
    pub token: String,
    pub actor_type: ActorType,
    pub actor_id: String,
    #[serde(default)]
    pub actor_display_name: String,
    /// Seconds, UTC.
    pub timestamp: i64,
    /// Empty for a person's message; the system message's kind otherwise (`message_edited`, `call_started`).
    #[serde(default)]
    pub system_message: String,
    pub message_type: MessageType,
    #[serde(default)]
    pub is_replyable: bool,
    #[serde(default, deserialize_with = "non_empty_string")]
    pub reference_id: Option<String>,
    /// The text, with `{placeholders}` for its parameters.
    pub message: String,
    #[serde(default, deserialize_with = "map_or_empty")]
    pub message_parameters: BTreeMap<String, RichParameter>,
    /// When the message expires and disappears without a word; 0 when it does not.
    #[serde(default)]
    pub expiration_timestamp: i64,
    #[serde(default)]
    pub parent: Option<Parent>,
    #[serde(default, deserialize_with = "map_or_empty")]
    pub reactions: BTreeMap<String, u32>,
    #[serde(default)]
    pub reactions_self: Vec<String>,
    #[serde(default)]
    pub markdown: bool,
    #[serde(default)]
    pub last_edit_actor_display_name: Option<String>,
    #[serde(default)]
    pub last_edit_timestamp: Option<i64>,
    #[serde(default)]
    pub silent: bool,
}

/// A reply's original: the message, or only its id when it was deleted.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Parent {
    Message(Box<Message>),
    Deleted { id: i64, deleted: bool },
}

impl Parent {
    pub fn id(&self) -> i64 {
        match self {
            Parent::Message(message) => message.id,
            Parent::Deleted { id, .. } => *id,
        }
    }
}

/// What a system message does to the timeline.
#[derive(Clone, Debug)]
pub enum Change<'a> {
    /// The message as it is now: replace the one with its id (an edit, a deletion, a reaction).
    Replace(&'a Message),
    /// Everything before this message is gone.
    HistoryCleared,
}

impl Message {
    /// A system message that changes an earlier one, rather than being shown.
    pub fn change(&self) -> Option<Change<'_>> {
        match self.system_message.as_str() {
            "message_edited" | "message_deleted" | "reaction" | "reaction_revoked" | "reaction_deleted"
            | "poll_voted" => match &self.parent {
                Some(Parent::Message(parent)) => Some(Change::Replace(parent)),
                _ => None,
            },
            "history_cleared" => Some(Change::HistoryCleared),
            _ => None,
        }
    }

    /// Whether the timeline shows it: changes to earlier messages are applied instead (Talk asks clients not to
    /// show them); `history_cleared` is both applied and shown.
    pub fn is_visible(&self) -> bool {
        !matches!(
            self.system_message.as_str(),
            "message_edited" | "message_deleted" | "reaction" | "reaction_revoked" | "reaction_deleted" | "poll_voted"
        )
    }

    pub fn is_deleted(&self) -> bool {
        self.message_type == MessageType::CommentDeleted
    }

    pub fn is_system(&self) -> bool {
        self.message_type == MessageType::System
    }

    /// The text made into segments: words, mentions, files and other objects ([`rich`]).
    pub fn segments(&self) -> Vec<Segment> {
        rich::segments(&self.message, &self.message_parameters)
    }

    /// The files the message carries (a shared file, with its caption as the text).
    pub fn files(&self) -> Vec<rich::FileRef> {
        self.message_parameters.values().filter_map(RichParameter::as_file).collect()
    }
}

/// A suggestion for `@`.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MentionSuggestion {
    #[serde(deserialize_with = "crate::serde_lenient::string_or_number")]
    pub id: String,
    pub label: String,
    /// `users`, `federated_users`, `group`, `guests` or `calls` (everyone).
    pub source: String,
    /// What to write after `@` in the message, when it differs from `id` (federated servers).
    #[serde(default)]
    pub mention_id: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub details: Option<String>,
}

impl MentionSuggestion {
    /// The text to put in the message: `@id`, quoted when it has spaces or slashes, as Talk requires.
    pub fn mention_text(&self) -> String {
        let id = self.mention_id.as_deref().unwrap_or(&self.id);
        if id.contains(' ') || id.contains('/') {
            format!("@\"{id}\"")
        } else {
            format!("@{id}")
        }
    }
}

/// Kinds of shared items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedKind {
    Audio,
    DeckCard,
    File,
    Link,
    Location,
    Media,
    Other,
    Voice,
    Recording,
    Poll,
}

impl SharedKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Audio => "audio",
            Self::DeckCard => "deckcard",
            Self::File => "file",
            Self::Link => "link",
            Self::Location => "location",
            Self::Media => "media",
            Self::Other => "other",
            Self::Voice => "voice",
            Self::Recording => "recording",
            Self::Poll => "poll",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EDITED: &str = r#"{"id":120,"token":"abc","actorType":"users","actorId":"alice","actorDisplayName":"Alice",
        "timestamp":1765990100,"systemMessage":"message_edited","messageType":"system","isReplyable":false,
        "referenceId":"","message":"You edited a message","messageParameters":{"actor":{"type":"user","id":"alice","name":"Alice"}},
        "parent":{"id":100,"token":"abc","actorType":"users","actorId":"alice","actorDisplayName":"Alice",
          "timestamp":1765990000,"systemMessage":"","messageType":"comment","isReplyable":true,"referenceId":"r1",
          "message":"Hello {mention-user1}","messageParameters":{"mention-user1":{"type":"user","id":"bob","name":"Bob"}},
          "reactions":{"👍":2},"reactionsSelf":["👍"],"markdown":true,"lastEditTimestamp":1765990100}}"#;

    #[test]
    fn an_edit_replaces_its_parent_and_is_not_shown() {
        let message: Message = serde_json::from_str(EDITED).unwrap();
        assert!(!message.is_visible());
        let Some(Change::Replace(parent)) = message.change() else { panic!("not a change") };
        assert_eq!(parent.id, 100);
        assert_eq!(parent.reference_id.as_deref(), Some("r1"));
        assert_eq!(parent.reactions["👍"], 2);
        assert_eq!(parent.last_edit_timestamp, Some(1765990100));
    }

    #[test]
    fn empty_maps_and_reference_ids_read_as_none() {
        let body = r#"{"id":1,"token":"abc","actorType":"guests","actorId":"x","timestamp":1,"messageType":"comment",
            "referenceId":"","message":"hi","messageParameters":[],"reactions":[]}"#;
        let message: Message = serde_json::from_str(body).unwrap();
        assert!(message.reference_id.is_none() && message.message_parameters.is_empty() && message.reactions.is_empty());
        assert_eq!(message.actor_type, ActorType::Guests);
        assert!(message.is_visible());
    }

    #[test]
    fn a_deleted_parent_reads_as_its_id() {
        let body = r#"{"id":2,"token":"abc","actorType":"users","actorId":"bob","timestamp":2,"messageType":"comment",
            "message":"re","parent":{"id":1,"deleted":true}}"#;
        let message: Message = serde_json::from_str(body).unwrap();
        assert!(matches!(message.parent, Some(Parent::Deleted { id: 1, deleted: true })));
    }

    #[test]
    fn sending_serialises_only_what_is_set() {
        let send = SendMessage { message: "hi".into(), reference_id: Some("r".into()), ..Default::default() };
        assert_eq!(serde_json::to_string(&send).unwrap(), r#"{"message":"hi","referenceId":"r"}"#);
    }

    #[test]
    fn mention_text_quotes_ids_with_spaces() {
        let plain = MentionSuggestion { id: "bob".into(), label: "Bob".into(), source: "users".into(), mention_id: None, status: None, details: None };
        assert_eq!(plain.mention_text(), "@bob");
        let spaced = MentionSuggestion { id: "space user".into(), ..plain.clone() };
        assert_eq!(spaced.mention_text(), "@\"space user\"");
        let guest = MentionSuggestion { mention_id: Some("guest/abc".into()), ..plain };
        assert_eq!(guest.mention_text(), "@\"guest/abc\"");
    }
}
