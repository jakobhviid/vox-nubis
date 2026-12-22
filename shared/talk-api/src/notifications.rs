//! Nextcloud's notifications (the notifications app's OCS API, v2): the list, one, and dismissing one or all.
//!
//! The list carries an `ETag`; asked again with it, an unchanged list is `304 Not Modified` with no body
//! ([`Client::notifications`]). Talk's notifications (`app` `spreed`) point at a conversation and often a message
//! ([`Notification::talk_target`]). When to fetch the list is told by Client Push where the server has it
//! ([`crate::push`]: `notify_notification`), else by a timer. Push through a push proxy (a device registered for
//! alerts while the app is closed) is not here.

use crate::ocs::{self, header_string, Outcome};
use crate::rich::{self, RichParameter, Segment};
use crate::serde_lenient::{each_or_skip, map_or_empty, EachOrSkip};
use crate::{Client, Result};
use serde::Deserialize;
use std::collections::BTreeMap;

const BASE: &str = "ocs/v2.php/apps/notifications/api/v2/notifications";

impl Client {
    /// The account's notifications, newest first. With the last answer's `etag`, an unchanged list answers
    /// [`NotificationsPage::Unchanged`].
    pub async fn notifications(&self, etag: Option<&str>) -> Result<NotificationsPage> {
        self.require_credentials("notifications")?;
        let mut request = self.request(reqwest::Method::GET, BASE)?;
        if let Some(etag) = etag {
            request = request.header(reqwest::header::IF_NONE_MATCH, etag);
        }
        match ocs::send_allowing_not_modified::<EachOrSkip<Notification>>(request, "notifications").await? {
            Outcome::NotModified { .. } => Ok(NotificationsPage::Unchanged),
            Outcome::Answer(answer) => Ok(NotificationsPage::Changed {
                etag: header_string(&answer.headers, "ETag"),
                notifications: answer.data.0,
            }),
        }
    }

    pub async fn notification(&self, id: i64) -> Result<Notification> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/{id}"))?;
        Ok(ocs::send(request, "a notification").await?.data)
    }

    /// Dismisses a notification, on every device. One already gone is fine.
    pub async fn delete_notification(&self, id: i64) -> Result<()> {
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/{id}"))?;
        ocs::send::<serde_json::Value>(request, "dismissing a notification").await.map(|_| ())
    }

    /// Dismisses them all.
    pub async fn delete_all_notifications(&self) -> Result<()> {
        let request = self.request(reqwest::Method::DELETE, BASE)?;
        ocs::send::<serde_json::Value>(request, "dismissing notifications").await.map(|_| ())
    }

    /// Which of these notifications still exist (capability `notifications => ocs-endpoints => exists`): for
    /// withdrawing those shown that were dismissed elsewhere.
    pub async fn existing_notifications(&self, ids: &[i64]) -> Result<Vec<i64>> {
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/exists"))?.json(&serde_json::json!({ "ids": ids }));
        Ok(ocs::send(request, "notifications that exist").await?.data)
    }
}

/// The list, or word that it has not changed.
#[derive(Clone, Debug)]
pub enum NotificationsPage {
    Changed { notifications: Vec<Notification>, etag: Option<String> },
    Unchanged,
}

/// A notification.
#[derive(Clone, Debug, Deserialize)]
pub struct Notification {
    pub notification_id: i64,
    /// The app that sent it: `spreed` for Talk.
    pub app: String,
    #[serde(default)]
    pub user: String,
    /// When, as ISO 8601 (`2026-12-17T23:20:48+00:00`); [`Notification::timestamp`] reads it.
    pub datetime: String,
    /// What it is about: for Talk `chat` (a message), `room` (an invitation), `call`, `reminder`.
    pub object_type: String,
    /// For Talk, the conversation's token, and for messages `/` and the message id.
    pub object_id: String,
    /// The subject as plain text, already translated.
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub link: String,
    #[serde(rename = "subjectRich", default)]
    pub subject_rich: String,
    #[serde(rename = "subjectRichParameters", default, deserialize_with = "map_or_empty")]
    pub subject_rich_parameters: BTreeMap<String, RichParameter>,
    #[serde(rename = "messageRich", default)]
    pub message_rich: String,
    #[serde(rename = "messageRichParameters", default, deserialize_with = "map_or_empty")]
    pub message_rich_parameters: BTreeMap<String, RichParameter>,
    #[serde(default)]
    pub icon: String,
    /// Whether to alert (a sound, a banner) rather than only list it.
    #[serde(rename = "shouldNotify", default = "yes")]
    pub should_notify: bool,
    #[serde(default, deserialize_with = "each_or_skip")]
    pub actions: Vec<NotificationAction>,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct NotificationAction {
    pub label: String,
    pub link: String,
    /// `WEB` (open the link), or the HTTP method to call it with.
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub primary: bool,
}

/// Where a Talk notification points.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TalkTarget {
    pub token: String,
    pub message_id: Option<i64>,
}

impl Notification {
    /// The conversation (and message) a Talk notification is about.
    pub fn talk_target(&self) -> Option<TalkTarget> {
        if self.app != "spreed" || self.object_id.is_empty() {
            return None;
        }
        let (token, message) = match self.object_id.split_once('/') {
            Some((token, message)) => (token, message.parse().ok()),
            None => (self.object_id.as_str(), None),
        };
        Some(TalkTarget { token: token.to_string(), message_id: message })
    }

    /// The subject as segments, mentions and conversations among them ([`rich`]); the plain subject when there is
    /// no rich one.
    pub fn subject_segments(&self) -> Vec<Segment> {
        if self.subject_rich.is_empty() {
            return plain(&self.subject);
        }
        rich::segments(&self.subject_rich, &self.subject_rich_parameters)
    }

    pub fn message_segments(&self) -> Vec<Segment> {
        if self.message_rich.is_empty() {
            return plain(&self.message);
        }
        rich::segments(&self.message_rich, &self.message_rich_parameters)
    }

    /// When, in seconds since the epoch; `None` if the server's date is not the ISO 8601 it sends.
    pub fn timestamp(&self) -> Option<i64> {
        iso8601_seconds(&self.datetime)
    }
}

/// Plain text as segments: none when it is empty.
fn plain(text: &str) -> Vec<Segment> {
    if text.is_empty() {
        Vec::new()
    } else {
        vec![Segment::Text(text.to_string())]
    }
}

/// `YYYY-MM-DDTHH:MM:SS` with `Z` or `±HH:MM`, as Nextcloud formats dates (PHP's `DATE_ATOM`).
fn iso8601_seconds(text: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| -> Option<i64> { text.get(range)?.parse().ok() };
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if text.get(4..5) != Some("-") || text.get(10..11) != Some("T") {
        return None;
    }
    let offset = match text.get(19..)? {
        "Z" | "" => 0,
        zone => {
            let sign = match zone.get(..1).unwrap_or_default() {
                "+" => 1,
                "-" => -1,
                _ => return None,
            };
            let hours: i64 = zone.get(1..3)?.parse().ok()?;
            let minutes: i64 = zone.get(4..6)?.parse().ok()?;
            sign * (hours * 3600 + minutes * 60)
        }
    };
    // Days from the civil date (Howard Hinnant's algorithm), proleptic Gregorian.
    let shifted_year = if month <= 2 { year - 1 } else { year };
    let era = shifted_year.div_euclid(400);
    let year_of_era = shifted_year - era * 400;
    let day_of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MENTION: &str = r#"{"notification_id":183,"app":"spreed","user":"bob","datetime":"2026-12-17T23:20:48+00:00",
        "object_type":"chat","object_id":"75hfsied/154","subject":"Alice mentioned you in conversation Probe room",
        "message":"Hey @Bob look","link":"http://127.0.0.1:8280/call/75hfsied#message_154",
        "subjectRich":"{user} mentioned you in conversation {call}",
        "subjectRichParameters":{"user":{"type":"user","id":"alice","name":"Alice"},
          "call":{"type":"call","id":"13","name":"Probe room","call-type":"group"}},
        "messageRich":"Hey {mention-user1} look",
        "messageRichParameters":{"mention-user1":{"type":"user","id":"bob","name":"Bob","mention-id":"bob"}},
        "icon":"http://127.0.0.1:8280/custom_apps/spreed/img/app-dark.svg","shouldNotify":true,
        "actions":[{"label":"View chat","link":"http://127.0.0.1:8280/call/75hfsied#message_154","type":"WEB","primary":false}]}"#;

    #[test]
    fn a_talk_mention_points_at_its_message() {
        let notification: Notification = serde_json::from_str(MENTION).unwrap();
        assert_eq!(notification.talk_target(), Some(TalkTarget { token: "75hfsied".into(), message_id: Some(154) }));
        assert!(notification.message_segments().iter().any(|segment| matches!(segment, Segment::Mention(mention) if mention.id == "bob")));
        assert_eq!(notification.timestamp(), Some(1_797_549_648));
    }

    #[test]
    fn other_apps_have_no_talk_target_and_empty_maps_read() {
        let body = r#"{"notification_id":160,"app":"firstrunwizard","user":"bob","datetime":"2026-12-17T22:40:59+00:00",
            "object_type":"user","object_id":"bob","subject":"Add your profile information!","message":"","link":"",
            "subjectRich":"","subjectRichParameters":[],"messageRich":"","messageRichParameters":[],"icon":"",
            "shouldNotify":true,"actions":[]}"#;
        let notification: Notification = serde_json::from_str(body).unwrap();
        assert!(notification.talk_target().is_none());
        assert_eq!(notification.subject_segments(), vec![Segment::Text("Add your profile information!".into())]);
        assert!(notification.message_segments().is_empty());
    }

    #[test]
    fn dates_read_with_their_offset() {
        assert_eq!(iso8601_seconds("1970-01-01T00:00:00+00:00"), Some(0));
        assert_eq!(iso8601_seconds("1970-01-01T01:00:00+01:00"), Some(0));
        assert_eq!(iso8601_seconds("2000-03-01T00:00:00Z"), Some(951_868_800));
        assert_eq!(iso8601_seconds("yesterday"), None);
    }
}
