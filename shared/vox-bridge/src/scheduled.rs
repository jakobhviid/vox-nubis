//! Send Later and Scheduled Messages on the Mac (ROADMAP.md, M3, step 8; docs/mac-design.md, "The composer"): the
//! times Send Later and Remind Me offer, which time may be chosen, and the messages this account scheduled in a
//! conversation, each to change or cancel, as Linux's Scheduled Messages dialog has them.
//!
//! **The rules are the core's** (`vox_core::send_later`): In an Hour, 9:00 on the clock tomorrow and next Monday, a
//! time still to come, a change that keeps its text. Only the time zone is the Mac's: Swift gives the system's offset
//! from UTC at an instant ([`LocalClock`], from Foundation's `TimeZone`), and the core works the calendar out with it.
//!
//! **A change settles** as the details' do: the list is fetched after it, so the conversation's "has scheduled
//! messages" follows. A failure comes back in the core's words (`crate::failure::worded`).

use talk_api::IntentTicket;
use std::sync::Arc;

use talk_api::scheduled::{ScheduledChange, ScheduledMessage};
use vox_core::failure::Action;
use vox_core::send_later;

use crate::account::Account;
use crate::details::ready_session;
use crate::failure::{worded, FailureKind};
use crate::{cancellable, BridgeError};

/// The system's clock and time zone, from Swift.
#[uniffi::export(with_foreign)]
pub trait LocalClock: Send + Sync {
    /// The system's offset from UTC at `at` (seconds since 1970), in seconds: east of Greenwich positive.
    fn offset_at(&self, at: i64) -> i32;
}

/// The times Send Later and Remind Me offer, from now, in seconds since 1970.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct LaterTimes {
    pub in_an_hour: i64,
    /// Tomorrow at 9:00, and where Custom… starts.
    pub tomorrow_morning: i64,
    /// Next Monday at 9:00 (Remind Me): on a Monday, next week's.
    pub next_monday_morning: i64,
}

fn later_times_at(now: i64, clock: &dyn LocalClock) -> LaterTimes {
    let offset_at = |at: i64| i64::from(clock.offset_at(at));
    LaterTimes {
        in_an_hour: send_later::in_an_hour(now),
        tomorrow_morning: send_later::morning_in(1, now, offset_at),
        next_monday_morning: send_later::next_monday_morning(now, offset_at),
    }
}

/// Send Later's and Remind Me's times from now (`vox_core::send_later`), each asked for when chosen.
#[uniffi::export]
pub fn later_times(clock: Arc<dyn LocalClock>) -> LaterTimes {
    later_times_at(vox_core::now_seconds(), clock.as_ref())
}

/// Send Later's and Remind Me's titles for the mornings, in the core's words with the clock's time filled in as the
/// system writes it (Swift's `Date.FormatStyle`: "9:00", "9:00 AM"), as Linux fills them from the desktop's clock.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LaterWords {
    /// "Tomorrow at 9:00": Send Later's and Remind Me's.
    pub tomorrow: String,
    /// "Next Monday at 9:00": Remind Me's.
    pub next_monday: String,
}

/// The mornings' titles, each with its time as the system writes it (`tomorrow`, `next_monday`).
#[uniffi::export]
pub fn later_words(tomorrow: String, next_monday: String) -> LaterWords {
    use vox_core::i18n::{fill, tr};
    LaterWords {
        // Translators: a message's menu, Remind Me; {time} is 9 o'clock in the desktop's clock format ("9:00",
        // "9:00 AM").
        tomorrow: fill(tr("Tomorrow at {time}"), &[("time", &tomorrow)]),
        // Translators: the Mac's Remind Me in a message's menu: next Monday morning; {time} is 9 o'clock in the system's
        // clock format ("9:00", "9:00 AM").
        next_monday: fill(tr("Next Monday at {time}"), &[("time", &next_monday)]),
    }
}

/// How a scheduled message is confirmed (`vox_core::send_later::scheduled_for`): "Scheduled for today at 11:00",
/// "Scheduled for tomorrow at 9:00", else "Scheduled for" the date and time. `time` is the time of day and `when` the
/// date with it, as the system writes them.
#[uniffi::export]
pub fn scheduled_notice(clock: Arc<dyn LocalClock>, at: i64, time: String, when: String) -> String {
    send_later::scheduled_for(at, vox_core::now_seconds(), |instant| i64::from(clock.offset_at(instant)), &time, &when)
}

/// How often an open list of scheduled messages is read again, in seconds (`send_later::SCHEDULED_READ_EVERY`): Talk
/// says nothing when another device schedules, changes or cancels one.
#[uniffi::export]
pub fn scheduled_read_every() -> u32 {
    send_later::SCHEDULED_READ_EVERY.as_secs() as u32
}

/// Why `at` cannot be scheduled, where it cannot ("Choose a time still to come"): shown under the picker.
#[uniffi::export]
pub fn later_refusal(at: i64) -> Option<String> {
    send_later::refusal(at, vox_core::now_seconds()).map(str::to_string)
}

/// Why a scheduled message cannot be saved with `text` at `at`, where it cannot: it needs text and a time to come.
#[uniffi::export]
pub fn scheduled_change_refusal(text: String, at: i64) -> Option<String> {
    send_later::change_refusal(&text, at, vox_core::now_seconds()).map(str::to_string)
}

/// A refusal the core found before asking the server ("Choose a time still to come"), as a failure in its words.
pub(crate) fn refused(why: &str) -> BridgeError {
    BridgeError::Failed { reason: why.to_string(), kind: FailureKind::Refused }
}

/// A message this account scheduled.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ScheduledItem {
    pub id: String,
    pub text: String,
    /// When Talk sends it, in seconds since 1970.
    pub send_at: i64,
    /// The server tried to send it at its time and could not.
    pub failed: bool,
    /// Kept as they are through a change.
    pub silent: bool,
    pub thread_title: Option<String>,
}

impl ScheduledItem {
    fn of(message: &ScheduledMessage) -> Self {
        ScheduledItem {
            id: message.id.clone(),
            text: message.message.clone(),
            send_at: message.send_at,
            failed: message.failed(),
            silent: message.silent,
            thread_title: message.thread_title.clone(),
        }
    }
}

impl Account {
    /// After a change to the scheduled messages: the conversation fetched alone, so its flag follows.
    fn scheduled_changed(&self, token: &str) {
        self.driver.list_touched();
        self.driver.stale(token);
    }
}

#[uniffi::export]
impl Account {
    /// The messages this account scheduled in the conversation, the soonest first.
    pub async fn scheduled_messages(&self, token: String) -> Result<Vec<ScheduledItem>, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.scheduled_messages(token)).await,
        };
        let session = ready_session(&self.driver).await?;
        let mut messages = cancellable(None, async move {
            session.client.scheduled_messages(&token).await.map_err(|error| worded(Action::ShowScheduled, error))
        })
        .await?;
        messages.sort_by_key(|message| message.send_at);
        Ok(messages.iter().map(ScheduledItem::of).collect())
    }

    /// Changes a scheduled message's text and time: Talk takes it whole again, keeping what it replies to. Refused
    /// before asking where the core refuses it ([`scheduled_change_refusal`]).
    pub async fn edit_scheduled(&self, token: String, item: ScheduledItem, text: String, send_at: i64) -> Result<ScheduledItem, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.edit_scheduled(token, item, text, send_at)).await,
        };
        let text = text.trim().to_string();
        if let Some(why) = send_later::change_refusal(&text, send_at, vox_core::now_seconds()) {
            return Err(refused(why));
        }
        let session = ready_session(&self.driver).await?;
        let change = ScheduledChange { message: text, send_at, silent: item.silent, thread_title: item.thread_title };
        let asked = token.clone();
        let changed = cancellable(None, async move {
            session.client.edit_scheduled_message(&IntentTicket::person(), &asked, &item.id, &change).await.map_err(|error| worded(Action::ChangeScheduled, error))
        })
        .await?;
        self.scheduled_changed(&token);
        Ok(ScheduledItem::of(&changed))
    }

    /// Cancels a scheduled message: it is never sent.
    pub async fn cancel_scheduled(&self, token: String, id: String) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.cancel_scheduled(token, id)).await,
        };
        let session = ready_session(&self.driver).await?;
        let asked = token.clone();
        cancellable(None, async move {
            session.client.delete_scheduled_message(&IntentTicket::person(), &asked, &id).await.map_err(|error| worded(Action::ChangeScheduled, error))
        })
        .await?;
        self.scheduled_changed(&token);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Copenhagen;

    impl LocalClock for Copenhagen {
        fn offset_at(&self, _at: i64) -> i32 {
            3600
        }
    }

    #[test]
    fn the_times_are_the_cores_in_the_clocks_zone() {
        // Wednesday 24 December 2025, 22:30 in Copenhagen.
        let times = later_times_at(1_766_611_800, &Copenhagen);
        assert_eq!(times, LaterTimes { in_an_hour: 1_766_615_400, tomorrow_morning: 1_766_649_600, next_monday_morning: 1_766_995_200 });
        assert_eq!(later_refusal(0).as_deref(), Some("Choose a time still to come"));
        assert_eq!(later_refusal(i64::MAX), None);
        assert_eq!(scheduled_change_refusal(" ".into(), i64::MAX).as_deref(), Some("A scheduled message needs text; Cancel it to send nothing"));
    }

    #[test]
    fn the_mornings_are_titled_with_the_systems_clock() {
        let words = later_words("9:00 AM".into(), "9.00".into());
        assert_eq!(words, LaterWords { tomorrow: "Tomorrow at 9:00 AM".into(), next_monday: "Next Monday at 9.00".into() });
    }

    #[test]
    fn a_refusal_is_said_in_the_cores_words() {
        assert_eq!(refused("Choose a time still to come"), BridgeError::Failed { reason: "Choose a time still to come".into(), kind: FailureKind::Refused });
    }
}
