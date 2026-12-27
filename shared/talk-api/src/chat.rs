//! Talk's chat API (v1): history, waiting for new messages, sending, editing, deleting, read markers, mentions,
//! shared items, pinned messages, clearing the history and sharing a rich object (a location).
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
//! timeline applies them ([`Message::change`]). Pinning (`message_pinned`, `message_unpinned`) and threads
//! (`thread_created`, `thread_renamed`) carry their message as it is now too, and are both applied and shown.
//!
//! **Threads** (capability `threads`) live in the same history: every message has a `threadId` (its own id, or its
//! thread's), and `isThread` says whether it is in a thread at all. A message in a thread has the thread's first
//! message as its `parent` in history, whether it was sent as a reply or not ([`crate::threads`]).

use crate::IntentTicket;
use crate::conversations::Conversation;
use crate::ocs::{self, header_i64, Outcome};
use crate::rich::{self, RichParameter, Segment};
use crate::serde_lenient::{map_or_empty, non_empty_string, object_or_empty, EachOrSkip};
use crate::{Client, Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

pub(crate) const BASE: &str = "ocs/v2.php/apps/spreed/api/v1";

/// The most messages one call returns.
pub const MAX_LIMIT: u32 = 200;
/// The most messages a side of [`Client::message_context`] gives.
pub const MAX_CONTEXT: u32 = 100;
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

    /// Newer messages after `after` (a message id), up to `limit`, answered at once rather than waited for: for
    /// filling a gap in the history forwards. Oldest first; an empty page (`304`) when there are none.
    pub async fn messages_after(&self, token: &str, after: i64, limit: u32) -> Result<ChatPage> {
        let query = vec![
            ("lookIntoFuture", "1".to_string()),
            ("lastKnownMessageId", after.to_string()),
            ("limit", limit.clamp(1, MAX_LIMIT).to_string()),
            ("timeout", "0".to_string()),
            ("setReadMarker", "0".to_string()),
            ("markNotificationsAsRead", "0".to_string()),
            ("noStatusUpdate", "1".to_string()),
        ];
        self.receive(token, query, crate::REQUEST_TIMEOUT, "newer messages").await
    }

    /// The messages around one (capability `chat-get-context`), oldest first, for jumping to a search hit, a pinned
    /// message or a reply's original: up to `limit` older ones counting the message itself, then up to `limit` newer
    /// ones (Talk 25 answers 2 before, the message and 3 after for a `limit` of 3). Fewer on a side means that side
    /// reached the first or the newest message. `limit` is at most [`MAX_CONTEXT`].
    pub async fn message_context(&self, token: &str, message_id: i64, limit: u32) -> Result<ChatPage> {
        self.require_credentials("message context")?;
        let request = self
            .request(reqwest::Method::GET, &format!("{BASE}/chat/{token}/{message_id}/context"))?
            .query(&[("limit", limit.clamp(1, MAX_CONTEXT))]);
        page(ocs::send_allowing_not_modified(request, "message context").await?)
    }

    pub(crate) async fn receive(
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
    pub async fn send_message(&self, ticket: &IntentTicket, token: &str, message: &SendMessage) -> Result<Message> {
        self.ticketed(ticket);
        self.require_credentials("sending a message")?;
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/chat/{token}"))?.json(message);
        let sent = ocs::send(request, "sending a message").await?.data;
        self.wrote(crate::Writing::Posted { token });
        Ok(sent)
    }

    /// Edits one's own message (or any, as a moderator) within 24 hours (capability `edit-messages`). Answers the
    /// `message_edited` system message, whose parent is the message as edited.
    pub async fn edit_message(&self, ticket: &IntentTicket, token: &str, message_id: i64, text: &str) -> Result<Message> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::PUT, &format!("{BASE}/chat/{token}/{message_id}"))?
            .json(&serde_json::json!({ "message": text }));
        Ok(ocs::send(request, "editing a message").await?.data)
    }

    /// Deletes a message within 6 hours (capability `delete-messages`). Answers the `message_deleted` system
    /// message, whose parent is the message as deleted.
    pub async fn delete_message(&self, ticket: &IntentTicket, token: &str, message_id: i64) -> Result<Message> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/chat/{token}/{message_id}"))?;
        Ok(ocs::send(request, "deleting a message").await?.data)
    }

    /// Moves the read marker to `last_read` (capability `chat-read-marker`; without `chat-read-last`, it is
    /// required). Talk puts it on the newest shown message at or before it: hidden system messages (edits,
    /// reactions, deletions) do not count. Any id up to that is taken as given, behind where the marker was too (Mark
    /// Unread from Here), and the unread count is the messages after it, one's own included. Answers the conversation
    /// as it is after, on servers with `federation-v1`.
    pub async fn mark_read(&self, ticket: &IntentTicket, token: &str, last_read: i64) -> Result<Option<Conversation>> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/chat/{token}/read"))?
            .json(&serde_json::json!({ "lastReadMessage": last_read }));
        let answer = ocs::send::<serde_json::Value>(request, "marking read").await?;
        Ok(serde_json::from_value(answer.data).ok())
    }

    /// Moves the read marker to the newest message, whatever its id (capability `chat-read-last`): for a proxy's copy
    /// of a federated conversation, whose `lastMessage` names no id. A proxy's server passes it to the host, and the
    /// answer's `lastReadMessage` is the host's id of the message read to.
    pub async fn mark_read_to_newest(&self, ticket: &IntentTicket, token: &str) -> Result<Option<Conversation>> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/chat/{token}/read"))?;
        let answer = ocs::send::<serde_json::Value>(request, "marking read").await?;
        Ok(serde_json::from_value(answer.data).ok())
    }

    /// Marks the conversation unread from its last message (capability `chat-unread`).
    pub async fn mark_unread(&self, ticket: &IntentTicket, token: &str) -> Result<Option<Conversation>> {
        self.ticketed(ticket);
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

    /// Clears the whole history, for everyone (capability `clear-history`; moderators only). Answers the
    /// `history_cleared` system message, which a timeline applies ([`Change::HistoryCleared`]).
    pub async fn clear_history(&self, ticket: &IntentTicket, token: &str) -> Result<Message> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/chat/{token}"))?;
        Ok(ocs::send(request, "clearing the history").await?.data)
    }

    /// Pins a message for everyone (capability `pinned-messages`; moderators only), until `until` (seconds since
    /// the epoch) or for good. Answers the `message_pinned` system message, whose parent is the message as pinned
    /// ([`Message::pin`]). Pinning a pinned message again with a time in the past is refused (400, `until`).
    pub async fn pin_message(&self, ticket: &IntentTicket, token: &str, message_id: i64, until: Option<i64>) -> Result<Option<Message>> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/chat/{token}/{message_id}/pin"))?
            .json(&serde_json::json!({ "pinUntil": until.unwrap_or(0) }));
        Ok(ocs::send(request, "pinning a message").await?.data)
    }

    /// Unpins a message for everyone (moderators only). Answers the `message_unpinned` system message.
    pub async fn unpin_message(&self, ticket: &IntentTicket, token: &str, message_id: i64) -> Result<Option<Message>> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/chat/{token}/{message_id}/pin"))?;
        Ok(ocs::send(request, "unpinning a message").await?.data)
    }

    /// Hides a pinned message for this account alone: the conversation's `hiddenPinnedId` becomes it, and the
    /// banner goes until another message is pinned.
    pub async fn hide_pinned_message(&self, ticket: &IntentTicket, token: &str, message_id: i64) -> Result<()> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/chat/{token}/{message_id}/pin/self"))?;
        ocs::send::<serde_json::Value>(request, "hiding a pinned message").await.map(|_| ())
    }

    /// The pinned messages, newest pin first: a shared-items kind of its own.
    pub async fn pinned_messages(&self, token: &str, limit: u32) -> Result<Vec<Message>> {
        let mut messages = self.shared_items(token, SharedKind::Pinned, None, limit).await?.messages;
        messages.sort_by_key(|message| std::cmp::Reverse(message.pin().map(|pin| pin.pinned_at).unwrap_or(0)));
        Ok(messages)
    }

    /// Shares a rich object into the chat (capability `rich-object-sharing`): a location, say
    /// ([`RichObject::location`]). Answers the message, an `{object}` comment.
    pub async fn share_object(&self, ticket: &IntentTicket, token: &str, object: &RichObject, reference_id: Option<&str>) -> Result<Message> {
        self.ticketed(ticket);
        let meta_data = serde_json::to_string(object).expect("serialisable");
        let mut body = serde_json::json!({ "objectType": object.kind, "objectId": object.id, "metaData": meta_data });
        if let Some(reference_id) = reference_id {
            body["referenceId"] = reference_id.into();
        }
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/chat/{token}/share"))?.json(&body);
        let shared = ocs::send(request, "sharing an object").await?.data;
        self.wrote(crate::Writing::Posted { token });
        Ok(shared)
    }
}

fn page(outcome: Outcome<EachOrSkip<Message>>) -> Result<ChatPage> {
    Ok(match outcome {
        Outcome::NotModified { headers } => ChatPage::empty(&headers),
        Outcome::Answer(answer) => ChatPage {
            messages: answer.data.0,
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
    /// With `reply_to`, a private reply (capability `private-reply`): the group conversation `reply_to` is in, the
    /// message sent into the one-to-one with its author. The server keeps a hidden copy of the original as the
    /// reply's parent ([`Message::private_origin`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to_token: Option<String>,
    /// A random string (Talk suggests a sha256's 64 hex characters) to recognise the echo by (capability
    /// `chat-reference-id`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reference_id: Option<String>,
    /// No notifications, even for mentions (capability `silent-send`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
    /// Posts into a thread, by its id, without quoting a message (capability `threads`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<i64>,
    /// Starts a thread with this message as its first, under this title (capability `threads`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_title: Option<String>,
}

/// A rich object to share into a chat: its kind (`geo-location`), id and name, and the rest of its fields as
/// Nextcloud's rich object definitions ask (`OCP\RichObjectStrings\Definitions` in the server).
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct RichObject {
    #[serde(rename = "type")]
    pub kind: String,
    pub id: String,
    pub name: String,
    #[serde(flatten)]
    pub fields: BTreeMap<String, serde_json::Value>,
}

impl RichObject {
    /// A place: `geo:` with its coordinates as the id, and a name to show.
    pub fn location(latitude: f64, longitude: f64, name: &str) -> Self {
        let mut fields = BTreeMap::new();
        fields.insert("latitude".to_string(), serde_json::Value::String(latitude.to_string()));
        fields.insert("longitude".to_string(), serde_json::Value::String(longitude.to_string()));
        RichObject { kind: "geo-location".into(), id: format!("geo:{latitude},{longitude}"), name: name.to_string(), fields }
    }
}

/// Who wrote a message.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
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
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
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
    /// The thread it belongs to; its own id (or its parent's) when it is in none, so read [`Message::thread`].
    #[serde(default)]
    pub thread_id: Option<i64>,
    /// Whether it is in a thread (capability `threads`).
    #[serde(default)]
    pub is_thread: bool,
    #[serde(default)]
    pub thread_title: Option<String>,
    /// The thread's replies, on its messages.
    #[serde(default)]
    pub thread_replies: Option<u32>,
    /// Pinning, and where a thread or a private reply came from.
    #[serde(default, deserialize_with = "object_or_empty")]
    pub meta_data: Option<MessageMeta>,
    /// The client's own, never sent by Talk: the id of the last reaction's system message (`reaction`,
    /// `reaction_revoked`, `reaction_deleted`) applied to it, 0 for none. Who reacted can change while the counts stay
    /// (one person takes a reaction back and another gives the same one), so it marks a change the counts miss.
    #[serde(skip)]
    pub reactions_seen: i64,
}

/// `metaData`: who pinned a message and until when, a thread's start, and a private reply's origin.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageMeta {
    #[serde(default)]
    pub pinned_actor_type: Option<String>,
    #[serde(default)]
    pub pinned_actor_id: Option<String>,
    #[serde(default)]
    pub pinned_actor_display_name: Option<String>,
    #[serde(default)]
    pub pinned_at: Option<i64>,
    /// When the pin ends by itself; none when it is pinned for good.
    #[serde(default)]
    pub pinned_until: Option<i64>,
    #[serde(default)]
    pub thread_id: Option<i64>,
    #[serde(default)]
    pub thread_title: Option<String>,
    /// A private reply (from a group conversation into the one-to-one): the message it answers.
    #[serde(default)]
    pub reply_to_message_id: Option<i64>,
    #[serde(default)]
    pub reply_to_conversation_token: Option<String>,
    #[serde(default)]
    pub reply_to_conversation_name: Option<String>,
    #[serde(default)]
    pub reply_to_actor_display_name: Option<String>,
}

/// Where a private reply's quoted message is: the group conversation and the message there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateOrigin {
    pub token: String,
    pub message_id: i64,
    /// The conversation's name as the server gave it when the reply was sent.
    pub conversation_name: String,
}

/// A message's pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pin {
    pub actor_type: String,
    pub actor_id: String,
    pub actor_display_name: String,
    pub pinned_at: i64,
    pub until: Option<i64>,
}

impl Pin {
    /// Whether the pin still holds at `now` (seconds since the epoch).
    pub fn holds_at(&self, now: i64) -> bool {
        self.until.is_none_or(|until| until > now)
    }
}

/// A reply's original: the message, or only its id when it was deleted.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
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
            | "poll_voted" | "message_pinned" | "message_unpinned" | "thread_created" | "thread_renamed" => match &self.parent {
                Some(Parent::Message(parent)) => Some(Change::Replace(parent)),
                _ => None,
            },
            "history_cleared" => Some(Change::HistoryCleared),
            _ => None,
        }
    }

    /// Whether the timeline shows it: changes to earlier messages are applied instead (Talk asks clients not to
    /// show them); `history_cleared`, pins and threads' notices are both applied and shown.
    pub fn is_visible(&self) -> bool {
        !matches!(
            self.system_message.as_str(),
            "message_edited" | "message_deleted" | "reaction" | "reaction_revoked" | "reaction_deleted" | "poll_voted"
        )
    }

    pub fn is_deleted(&self) -> bool {
        self.message_type == MessageType::CommentDeleted
    }

    /// Whether it is the system message of someone reacting, taking a reaction back, or a reaction removed.
    pub fn is_reaction(&self) -> bool {
        matches!(self.system_message.as_str(), "reaction" | "reaction_revoked" | "reaction_deleted")
    }

    pub fn is_system(&self) -> bool {
        self.message_type == MessageType::System
    }

    /// The text made into segments: words, mentions, files and other objects ([`rich`]).
    pub fn segments(&self) -> Vec<Segment> {
        rich::segments(&self.message, &self.message_parameters)
    }

    /// Its pin, when it is pinned (capability `pinned-messages`). Whether the pin still holds is
    /// [`Pin::holds_at`].
    pub fn pin(&self) -> Option<Pin> {
        let meta = self.meta_data.as_ref()?;
        Some(Pin {
            actor_type: meta.pinned_actor_type.clone().unwrap_or_default(),
            actor_id: meta.pinned_actor_id.clone().unwrap_or_default(),
            actor_display_name: meta.pinned_actor_display_name.clone().unwrap_or_default(),
            pinned_at: meta.pinned_at?,
            until: meta.pinned_until.filter(|until| *until > 0),
        })
    }

    /// Where a private reply's quoted message came from, read on the reply's parent: the server's hidden copy of the
    /// original carries the group conversation and the original's id (capability `private-reply`).
    pub fn private_origin(&self) -> Option<PrivateOrigin> {
        let meta = self.meta_data.as_ref()?;
        Some(PrivateOrigin {
            token: meta.reply_to_conversation_token.clone().filter(|token| !token.is_empty())?,
            message_id: meta.reply_to_message_id?,
            conversation_name: meta.reply_to_conversation_name.clone().unwrap_or_default(),
        })
    }

    /// The thread it is in, by id, when it is in one.
    pub fn thread(&self) -> Option<i64> {
        if self.is_thread {
            self.thread_id
        } else {
            None
        }
    }

    /// Whether it is a thread's first message.
    pub fn starts_thread(&self) -> bool {
        self.is_thread && self.thread_id == Some(self.id)
    }

    /// The poll it shares, by id (a `talk-poll` object), when it is one.
    pub fn poll_id(&self) -> Option<i64> {
        self.message_parameters.values().find(|parameter| parameter.kind == "talk-poll").and_then(|parameter| parameter.id.parse().ok())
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
    /// Pinned messages (capability `pinned-messages`).
    Pinned,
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
            Self::Pinned => "pinned",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reaction taken back, as Talk 25 sends it: its parent's `reactionsSelf` is null once none is left.
    const REVOKED: &str = r#"{"id":1504,"token":"aog27c7j","actorType":"users","actorId":"alice","actorDisplayName":"Alice","timestamp":1797960561,"message":"You deleted a reaction","messageParameters":{"actor":{"type":"user","id":"alice","name":"Alice","mention-id":"alice"}},"systemMessage":"reaction_revoked","messageType":"system","isReplyable":false,"referenceId":"","reactions":{},"expirationTimestamp":0,"markdown":false,"threadId":1502,"parent":{"id":1502,"token":"aog27c7j","actorType":"users","actorId":"alice","actorDisplayName":"Alice","timestamp":1797960549,"message":"reaction probe","messageParameters":[],"systemMessage":"","messageType":"comment","isReplyable":true,"referenceId":"","reactions":{},"expirationTimestamp":0,"markdown":true,"threadId":1502}}"#;

    #[test]
    fn a_reaction_taken_back_reads_with_a_null_reactions_self() {
        let message: Message = serde_json::from_str(REVOKED).unwrap();
        let Some(Change::Replace(parent)) = message.change() else { panic!("not a change") };
        assert!(parent.reactions.is_empty());
        assert!(parent.reactions_self.is_empty());
    }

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
    fn messages_round_trip_through_their_own_json() {
        // The apps cache messages as JSON; what is written reads back the same.
        let message: Message = serde_json::from_str(EDITED).unwrap();
        let again: Message = serde_json::from_str(&serde_json::to_string(&message).unwrap()).unwrap();
        let Some(Change::Replace(parent)) = again.change() else { panic!("the parent survived") };
        assert_eq!(parent.message, "Hello {mention-user1}");
        assert_eq!(parent.reactions["👍"], 2);
        assert_eq!(again.message_parameters["actor"].name, "Alice");
        assert_eq!(again.actor_type, ActorType::Users);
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

    const PINNED: &str = r#"{"id":143,"token":"t","actorType":"users","actorId":"alice","actorDisplayName":"Alice",
        "timestamp":1797549590,"message":"You pinned a message","messageParameters":{"actor":{"type":"user","id":"alice","name":"Alice"}},
        "systemMessage":"message_pinned","messageType":"system","isReplyable":false,"referenceId":"","reactions":{},
        "expirationTimestamp":0,"markdown":false,"threadId":142,
        "parent":{"id":142,"token":"t","actorType":"users","actorId":"alice","actorDisplayName":"Alice","timestamp":1797549590,
          "message":"Pin me","messageParameters":[],"systemMessage":"","messageType":"comment","isReplyable":true,
          "referenceId":"r1","reactions":{},"expirationTimestamp":0,"markdown":true,"threadId":142,
          "metaData":{"pinnedActorType":"users","pinnedActorId":"alice","pinnedActorDisplayName":"Alice","pinnedAt":1797549590,"pinnedUntil":1797553204}}}"#;

    #[test]
    fn a_pin_is_applied_and_shown() {
        let message: Message = serde_json::from_str(PINNED).unwrap();
        assert!(message.is_visible());
        let Some(Change::Replace(parent)) = message.change() else { panic!("a pin carries its message") };
        let pin = parent.pin().expect("pinned");
        assert_eq!((pin.actor_id.as_str(), pin.pinned_at, pin.until), ("alice", 1797549590, Some(1797553204)));
        assert!(pin.holds_at(1797553203) && !pin.holds_at(1797553204));
        // A message in no thread has its own id as `threadId`, and is in no thread.
        assert_eq!(parent.thread(), None);
        assert!(message.pin().is_none());
    }

    #[test]
    fn thread_messages_know_their_thread() {
        let body = r#"{"id":148,"token":"t","actorType":"users","actorId":"bob","timestamp":2,"messageType":"comment",
            "message":"In thread","threadId":146,"isThread":true,"threadTitle":"Probe thread","threadReplies":2,"metaData":{"threadId":146}}"#;
        let message: Message = serde_json::from_str(body).unwrap();
        assert_eq!(message.thread(), Some(146));
        assert!(!message.starts_thread());
        let send = SendMessage { message: "x".into(), thread_title: Some("Topic".into()), ..Default::default() };
        assert_eq!(serde_json::to_string(&send).unwrap(), r#"{"message":"x","threadTitle":"Topic"}"#);
    }

    #[test]
    fn a_private_reply_names_where_its_quote_came_from() {
        // As the lab's Talk 25 answered a reply sent into the one-to-one with `replyTo` and `replyToToken`.
        let body = r#"{"id":7146,"token":"one","actorType":"users","actorId":"ann","actorDisplayName":"Ann","timestamp":2,
            "message":"Privately: hi Ben","messageParameters":[],"systemMessage":"","messageType":"comment","isReplyable":true,
            "threadId":7145,"parent":{"id":7145,"token":"group","actorType":"users","actorId":"ben","actorDisplayName":"Ben",
            "timestamp":1,"message":"Ben says hi","messageParameters":[],"systemMessage":"","messageType":"comment",
            "isReplyable":true,"reactions":[],"threadId":0,"metaData":{"silent":true,"can_mention_all":true,
            "replyToMessageId":7143,"replyToConversationToken":"group","replyToConversationName":"Plans",
            "replyToActorDisplayName":"Ben"}}}"#;
        let message: Message = serde_json::from_str(body).unwrap();
        assert!(message.private_origin().is_none(), "the reply itself is no copy");
        let Some(Parent::Message(parent)) = &message.parent else { panic!("a parent") };
        let origin = parent.private_origin().unwrap();
        assert_eq!((origin.token.as_str(), origin.message_id, origin.conversation_name.as_str()), ("group", 7143, "Plans"));
        assert_eq!(message.thread(), None, "a private reply is in no thread, whatever its threadId");
        let send = SendMessage { message: "x".into(), reply_to: Some(7143), reply_to_token: Some("group".into()), ..Default::default() };
        assert_eq!(serde_json::to_string(&send).unwrap(), r#"{"message":"x","replyTo":7143,"replyToToken":"group"}"#);
    }

    #[test]
    fn a_poll_message_names_its_poll() {
        let body = r#"{"id":151,"token":"t","actorType":"users","actorId":"alice","timestamp":2,"messageType":"comment",
            "message":"{object}","messageParameters":{"actor":{"type":"user","id":"alice","name":"Alice"},
            "object":{"type":"talk-poll","id":"1","name":"Tea or coffee?"}}}"#;
        let message: Message = serde_json::from_str(body).unwrap();
        assert_eq!(message.poll_id(), Some(1));
    }

    #[test]
    fn a_location_is_a_geo_rich_object() {
        let place = RichObject::location(55.3673, 10.4319, "Odense");
        let json = serde_json::to_value(&place).unwrap();
        assert_eq!(json["type"], "geo-location");
        assert_eq!(json["id"], "geo:55.3673,10.4319");
        assert_eq!(json["latitude"], "55.3673");
    }
}
