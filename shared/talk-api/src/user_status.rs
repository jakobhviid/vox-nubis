//! User status (Nextcloud's user_status app, OCS v1): one's own status and message, the predefined messages, and
//! others' statuses. Capability `user_status => enabled`; `supports_emoji` and `supports_busy` say what it takes.
//!
//! An account that never set a status has none: asking for it is 404, read here as `None`. A server whose
//! user_status app is off has no capability `user_status` and answers every request here 404 with the envelope's
//! status 998, read as [`crate::Error::NotOffered`], never as "gone". A predefined message is
//! set by its id, and the answer to setting it has `message` and `icon` empty: they come from the predefined list
//! ([`Client::predefined_statuses`]).

use crate::IntentTicket;
use crate::ocs;
use crate::{Client, Error, Result};
use serde::{Deserialize, Serialize};

const BASE: &str = "ocs/v2.php/apps/user_status/api/v1";

impl Client {
    /// The account's own status; `None` when it never set one.
    pub async fn own_status(&self) -> Result<Option<OwnStatus>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/user_status"))?;
        match ocs::send(request, "one's status").await {
            Ok(answer) => Ok(Some(answer.data)),
            Err(Error::Status { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Sets the account's status by hand: online, away, busy, do not disturb or invisible.
    pub async fn set_status(&self, ticket: &IntentTicket, status: StatusType) -> Result<OwnStatus> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::PUT, &format!("{BASE}/user_status/status"))?
            .json(&serde_json::json!({ "statusType": status }));
        Ok(ocs::send(request, "setting one's status").await?.data)
    }

    /// Sets a message of the account's own, with an emoji, until `clear_at` (seconds since the epoch) or for good.
    pub async fn set_custom_status_message(&self, ticket: &IntentTicket, icon: Option<&str>, message: &str, clear_at: Option<i64>) -> Result<OwnStatus> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::PUT, &format!("{BASE}/user_status/message/custom"))?
            .json(&serde_json::json!({ "statusIcon": icon, "message": message, "clearAt": clear_at }));
        Ok(ocs::send(request, "setting one's status message").await?.data)
    }

    /// Sets a predefined message by its id ([`PredefinedStatus::id`]).
    pub async fn set_predefined_status_message(&self, ticket: &IntentTicket, message_id: &str, clear_at: Option<i64>) -> Result<OwnStatus> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::PUT, &format!("{BASE}/user_status/message/predefined"))?
            .json(&serde_json::json!({ "messageId": message_id, "clearAt": clear_at }));
        Ok(ocs::send(request, "setting one's status message").await?.data)
    }

    /// Clears the status message (the status stays).
    pub async fn clear_status_message(&self, ticket: &IntentTicket) -> Result<()> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/user_status/message"))?;
        ocs::send::<serde_json::Value>(request, "clearing one's status message").await.map(|_| ())
    }

    /// Says the account is active (`online`) or idle (`away`) at this device, as the web interface does while open.
    /// Do not disturb, busy and invisible set by hand win over it: the answer is then `204 No Content`, read as
    /// `None`.
    pub async fn status_heartbeat(&self, ticket: &IntentTicket, active: bool) -> Result<Option<OwnStatus>> {
        self.ticketed(ticket);
        let status = if active { StatusType::Online } else { StatusType::Away };
        let request = self
            .request(reqwest::Method::PUT, &format!("{BASE}/heartbeat"))?
            .json(&serde_json::json!({ "status": status }));
        ocs::send_optional(request, "the status heartbeat").await
    }

    /// The messages offered to pick from.
    pub async fn predefined_statuses(&self) -> Result<Vec<PredefinedStatus>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/predefined_statuses"))?;
        Ok(ocs::send(request, "predefined statuses").await?.data)
    }

    /// Another user's status; `None` when they have none to show.
    pub async fn user_status(&self, user_id: &str) -> Result<Option<UserStatus>> {
        let user = url::form_urlencoded::byte_serialize(user_id.as_bytes()).collect::<String>().replace('+', "%20");
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/statuses/{user}"))?;
        match ocs::send(request, "a status").await {
            Ok(answer) => Ok(Some(answer.data)),
            Err(Error::Status { status: 404, .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }

    /// Statuses of users who show one, paged.
    pub async fn user_statuses(&self, limit: u32, offset: u32) -> Result<Vec<UserStatus>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/statuses"))?.query(&[("limit", limit), ("offset", offset)]);
        Ok(ocs::send(request, "statuses").await?.data)
    }
}

/// A status as one sets it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatusType {
    Online,
    Away,
    /// Busy (capability `user_status => supports_busy`).
    Busy,
    Dnd,
    /// Shown to others as offline.
    Invisible,
    Offline,
    #[serde(other)]
    Other,
}

/// The account's own status, as only it sees it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OwnStatus {
    pub user_id: String,
    pub status: StatusType,
    /// Whether the status was set by hand rather than by activity.
    #[serde(default)]
    pub status_is_user_defined: bool,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub message_id: Option<String>,
    #[serde(default)]
    pub message_is_predefined: bool,
    #[serde(default)]
    pub icon: Option<String>,
    /// When the message clears itself, seconds since the epoch.
    #[serde(default)]
    pub clear_at: Option<i64>,
}

/// Another user's status, as others see it (invisible shows as offline).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserStatus {
    pub user_id: String,
    pub status: StatusType,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    #[serde(default)]
    pub clear_at: Option<i64>,
}

/// A message to pick from, with when it clears itself.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PredefinedStatus {
    pub id: String,
    pub icon: String,
    pub message: String,
    #[serde(default)]
    pub clear_at: Option<ClearAt>,
}

/// When a predefined message clears: after a period, or at the end of the day or week.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum ClearAt {
    /// After this many seconds.
    Period { time: i64 },
    /// At the end of `day` or `week`.
    EndOf { time: String },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_predefined_statuses() {
        let list: Vec<PredefinedStatus> = serde_json::from_str(
            r#"[{"id":"meeting","icon":"📅","message":"In a meeting","clearAt":{"type":"period","time":3600}},
            {"id":"remote-work","icon":"🏡","message":"Working remotely","clearAt":{"type":"end-of","time":"day"}},
            {"id":"vacationing","icon":"🌴","message":"Vacationing","clearAt":null}]"#,
        )
        .unwrap();
        assert_eq!(list[0].clear_at, Some(ClearAt::Period { time: 3600 }));
        assert_eq!(list[1].clear_at, Some(ClearAt::EndOf { time: "day".into() }));
        assert!(list[2].clear_at.is_none());
    }

    #[test]
    fn reads_own_and_others_statuses() {
        let own: OwnStatus = serde_json::from_str(
            r#"{"userId":"carol","message":"Probing","messageId":null,"messageIsPredefined":false,"icon":"🧪",
            "clearAt":1797553264,"status":"dnd","statusIsUserDefined":true}"#,
        )
        .unwrap();
        assert_eq!(own.status, StatusType::Dnd);
        let other: UserStatus = serde_json::from_str(r#"{"userId":"carol","message":null,"icon":null,"clearAt":null,"status":"busy"}"#).unwrap();
        assert_eq!(other.status, StatusType::Busy);
        assert_eq!(serde_json::to_string(&StatusType::Invisible).unwrap(), r#""invisible""#);
    }
}
