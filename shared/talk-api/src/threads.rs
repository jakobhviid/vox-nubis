//! Threads (capability `threads`): a conversation's recent threads, those the account follows across
//! conversations, one thread's messages, renaming one, and how it notifies.
//!
//! A thread starts with a message sent with a title ([`crate::chat::SendMessage::thread_title`]); that message's id is
//! the thread's id. Messages go into it with [`crate::chat::SendMessage::thread_id`], or as a reply to any of its
//! messages. They stay in the conversation's own history as well, marked `isThread`, with the first message as their
//! `parent`; [`Client::thread_history`] reads the thread alone.

use crate::IntentTicket;
use crate::chat::{ChatPage, Message, BASE, MAX_LIMIT};
use crate::serde_lenient::EachOrSkip;
use crate::conversations::NotificationLevel;
use crate::ocs;
use crate::{Client, Result};
use serde::{Deserialize, Serialize};

impl Client {
    /// The conversation's threads with the newest activity, up to `limit` (50 at most).
    pub async fn recent_threads(&self, token: &str, limit: u32) -> Result<Vec<ThreadInfo>> {
        let request = self
            .request(reqwest::Method::GET, &format!("{BASE}/chat/{token}/threads/recent"))?
            .query(&[("limit", limit.clamp(1, 50))]);
        Ok(ocs::send::<EachOrSkip<_>>(request, "recent threads").await?.data.0)
    }

    /// The threads the account follows, in every conversation: those it started, replied in, or subscribed to.
    pub async fn subscribed_threads(&self, limit: u32, offset: u32) -> Result<Vec<ThreadInfo>> {
        let request = self
            .request(reqwest::Method::GET, &format!("{BASE}/chat/subscribed-threads"))?
            .query(&[("limit", limit.clamp(1, 100)), ("offset", offset)]);
        Ok(ocs::send::<EachOrSkip<_>>(request, "followed threads").await?.data.0)
    }

    pub async fn thread(&self, token: &str, thread_id: i64) -> Result<ThreadInfo> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/chat/{token}/threads/{thread_id}"))?;
        Ok(ocs::send(request, "a thread").await?.data)
    }

    /// Renames a thread (its author or a moderator). Posts `thread_renamed`.
    pub async fn rename_thread(&self, ticket: &IntentTicket, token: &str, thread_id: i64, title: &str) -> Result<ThreadInfo> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::PUT, &format!("{BASE}/chat/{token}/threads/{thread_id}"))?
            .json(&serde_json::json!({ "threadTitle": title }));
        Ok(ocs::send(request, "renaming a thread").await?.data)
    }

    /// How a thread notifies the account: subscribing is [`NotificationLevel::Always`] or `Mention`, unsubscribing
    /// `Never`, and `Default` follows the conversation. Takes the thread's id (its first message): another message of
    /// the thread is refused (404, `message`), whatever Talk's API description says.
    pub async fn set_thread_notification_level(&self, ticket: &IntentTicket, token: &str, thread_id: i64, level: NotificationLevel) -> Result<ThreadInfo> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/chat/{token}/threads/{thread_id}/notify"))?
            .json(&serde_json::json!({ "level": u8::from(level) }));
        Ok(ocs::send(request, "a thread's notifications").await?.data)
    }

    /// A thread's messages, paged backwards as [`Client::history`] does (newest first). Does not move the read
    /// marker.
    pub async fn thread_history(&self, token: &str, thread_id: i64, before: Option<i64>, limit: u32) -> Result<ChatPage> {
        let mut query = vec![
            ("lookIntoFuture", "0".to_string()),
            ("limit", limit.clamp(1, MAX_LIMIT).to_string()),
            ("setReadMarker", "0".to_string()),
            ("markNotificationsAsRead", "0".to_string()),
            ("noStatusUpdate", "1".to_string()),
            ("threadId", thread_id.to_string()),
        ];
        if let Some(before) = before {
            query.push(("lastKnownMessageId", before.to_string()));
        }
        self.receive(token, query, crate::REQUEST_TIMEOUT, "a thread's history").await
    }
}

/// A thread, with the account's subscription and its first and last messages. Serialised as Talk sends it, for the
/// cache of a conversation's threads.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadInfo {
    pub thread: Thread,
    pub attendee: ThreadAttendee,
    /// The thread's first message; none when it was deleted or expired.
    #[serde(default)]
    pub first: Option<Message>,
    #[serde(default)]
    pub last: Option<Message>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Thread {
    /// The first message's id.
    pub id: i64,
    pub room_token: String,
    pub title: String,
    pub last_message_id: i64,
    /// Seconds since the epoch.
    pub last_activity: i64,
    pub num_replies: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadAttendee {
    pub notification_level: NotificationLevel,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_thread_as_talk_sends_it() {
        let body = r#"{"thread":{"id":146,"roomToken":"t","lastMessageId":149,"numReplies":2,"lastActivity":5,
            "title":"Probe thread"},"attendee":{"notificationLevel":0},
            "first":{"id":146,"token":"t","actorType":"users","actorId":"alice","timestamp":5,"message":"Thread root",
            "messageParameters":[],"systemMessage":"","messageType":"comment","threadId":146,"isThread":true,
            "threadTitle":"Probe thread","threadReplies":2,"metaData":{"threadId":146,"threadTitle":"Probe thread"}},
            "last":null}"#;
        let info: ThreadInfo = serde_json::from_str(body).unwrap();
        assert_eq!(info.thread.num_replies, 2);
        assert_eq!(info.attendee.notification_level, NotificationLevel::Default);
        let first = info.first.unwrap();
        assert!(first.starts_thread() && first.thread() == Some(146));
        assert!(info.last.is_none());
    }
}
