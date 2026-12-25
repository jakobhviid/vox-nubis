//! Scheduled messages (capability `scheduled-messages`): written now, sent by the server at a chosen time. They are
//! the account's own until then, listed per conversation, and can be changed or deleted; the conversation's
//! `hasScheduledMessages` says whether there are any.

use crate::IntentTicket;
use crate::chat::{Message, BASE};
use crate::ocs;
use crate::serde_lenient::{string_or_number, EachOrSkip};
use crate::{Client, Result};
use serde::{Deserialize, Serialize};

impl Client {
    /// The account's scheduled messages in a conversation.
    pub async fn scheduled_messages(&self, token: &str) -> Result<Vec<ScheduledMessage>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/chat/{token}/schedule"))?;
        Ok(ocs::send::<EachOrSkip<_>>(request, "scheduled messages").await?.data.0)
    }

    /// Schedules a message. A time in the past is refused (400, `send-at`).
    pub async fn schedule_message(&self, ticket: &IntentTicket, token: &str, message: &NewScheduledMessage) -> Result<ScheduledMessage> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/chat/{token}/schedule"))?.json(message);
        let scheduled: ScheduledMessage = ocs::send(request, "scheduling a message").await?.data;
        self.wrote(crate::Writing::Scheduled { token, id: &scheduled.id, send_at: scheduled.send_at });
        Ok(scheduled)
    }

    /// Changes a scheduled message's text, time, silence or thread title.
    pub async fn edit_scheduled_message(&self, ticket: &IntentTicket, token: &str, id: &str, change: &ScheduledChange) -> Result<ScheduledMessage> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/chat/{token}/schedule/{id}"))?.json(change);
        let scheduled: ScheduledMessage = ocs::send(request, "changing a scheduled message").await?.data;
        self.wrote(crate::Writing::Scheduled { token, id: &scheduled.id, send_at: scheduled.send_at });
        Ok(scheduled)
    }

    pub async fn delete_scheduled_message(&self, ticket: &IntentTicket, token: &str, id: &str) -> Result<()> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/chat/{token}/schedule/{id}"))?;
        ocs::send::<serde_json::Value>(request, "deleting a scheduled message").await?;
        self.wrote(crate::Writing::Unscheduled { token, id });
        Ok(())
    }
}

/// A message to schedule.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewScheduledMessage {
    pub message: String,
    /// When to send it, seconds since the epoch.
    pub send_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<i64>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<i64>,
    /// Starts a thread when it is sent (not with a reply).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_title: Option<String>,
}

/// What a scheduled message becomes: Talk takes the text and the time every time.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledChange {
    pub message: String,
    pub send_at: i64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub silent: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_title: Option<String>,
}

/// A message waiting to be sent.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScheduledMessage {
    /// A snowflake id, sent as a string.
    #[serde(deserialize_with = "string_or_number")]
    pub id: String,
    pub actor_type: String,
    pub actor_id: String,
    pub message: String,
    #[serde(default)]
    pub message_type: String,
    pub created_at: i64,
    pub send_at: i64,
    #[serde(default)]
    pub silent: bool,
    /// `0` when it is not for a thread.
    #[serde(default)]
    pub thread_id: i64,
    #[serde(default)]
    pub thread_title: Option<String>,
    /// The message it replies to.
    #[serde(default)]
    pub parent: Option<Box<Message>>,
    /// Set when sending failed: the time it was meant for.
    #[serde(default)]
    pub original_send_at: Option<i64>,
}

impl ScheduledMessage {
    /// Whether the server tried to send it and could not.
    pub fn failed(&self) -> bool {
        self.original_send_at.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_scheduled_message() {
        let scheduled: ScheduledMessage = serde_json::from_str(
            r#"{"id":"7323419348928512","actorId":"alice","actorType":"users","threadId":0,"message":"Later",
            "messageType":"comment","createdAt":1,"sendAt":2,"silent":false}"#,
        )
        .unwrap();
        assert_eq!(scheduled.id, "7323419348928512");
        assert!(!scheduled.failed() && scheduled.parent.is_none());
    }

    #[test]
    fn a_new_scheduled_message_carries_only_what_is_set() {
        let new = NewScheduledMessage { message: "x".into(), send_at: 9, ..Default::default() };
        assert_eq!(serde_json::to_string(&new).unwrap(), r#"{"message":"x","sendAt":9}"#);
    }
}
