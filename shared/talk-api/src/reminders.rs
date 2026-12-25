//! Reminders for a message ("remind me later"; capability `remind-me-later`, the list across conversations
//! `upcoming-reminders`). When one is due the server sends the account a notification ([`crate::notifications`],
//! `object_type` `reminder`); a reminder is the account's alone.

use crate::IntentTicket;
use crate::chat::BASE;
use crate::ocs;
use crate::rich::RichParameter;
use crate::serde_lenient::{map_or_empty, EachOrSkip};
use crate::{Client, Error, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

impl Client {
    /// Sets (or moves) the reminder for a message, at `at` (seconds since the epoch).
    pub async fn set_reminder(&self, ticket: &IntentTicket, token: &str, message_id: i64, at: i64) -> Result<Reminder> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/chat/{token}/{message_id}/reminder"))?
            .json(&serde_json::json!({ "timestamp": at }));
        Ok(ocs::send(request, "setting a reminder").await?.data)
    }

    /// The reminder for a message; `None` when there is none (Talk answers 404 then).
    pub async fn reminder(&self, token: &str, message_id: i64) -> Result<Option<Reminder>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/chat/{token}/{message_id}/reminder"))?;
        match ocs::send(request, "a reminder").await {
            Ok(answer) => Ok(Some(answer.data)),
            Err(Error::Status { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub async fn delete_reminder(&self, ticket: &IntentTicket, token: &str, message_id: i64) -> Result<()> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/chat/{token}/{message_id}/reminder"))?;
        ocs::send::<serde_json::Value>(request, "deleting a reminder").await.map(|_| ())
    }

    /// The account's reminders still to come, in every conversation, with each message's text.
    pub async fn upcoming_reminders(&self) -> Result<Vec<UpcomingReminder>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/chat/upcoming-reminders"))?;
        Ok(ocs::send::<EachOrSkip<_>>(request, "upcoming reminders").await?.data.0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Reminder {
    pub user_id: String,
    pub token: String,
    pub message_id: i64,
    /// When it is due, seconds since the epoch.
    pub timestamp: i64,
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpcomingReminder {
    pub room_token: String,
    pub message_id: i64,
    pub reminder_timestamp: i64,
    pub actor_type: String,
    pub actor_id: String,
    #[serde(default)]
    pub actor_display_name: String,
    pub message: String,
    #[serde(default, deserialize_with = "map_or_empty")]
    pub message_parameters: BTreeMap<String, RichParameter>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_an_upcoming_reminder() {
        let reminder: UpcomingReminder = serde_json::from_str(
            r#"{"actorDisplayName":"Alice","actorId":"alice","actorType":"users","message":"Pin me","messageId":142,
            "messageParameters":[],"reminderTimestamp":1797553204,"roomToken":"t"}"#,
        )
        .unwrap();
        assert_eq!(reminder.message_id, 142);
        assert!(reminder.message_parameters.is_empty());
    }
}
