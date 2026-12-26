//! Send Later's rules, the same in every app (DESIGN.md, "The conversation"; docs/mac-design.md, "The composer"): the
//! times offered, and which time a person may choose. Talk sends a scheduled message itself at its time
//! (`talk_api::scheduled`).
//!
//! **A time in the person's calendar** (tomorrow at 9:00, next Monday at 9:00) is worked out here, from the system's
//! clock and the system's time zone, which the app gives as its offset from UTC at an instant (`offset_at`, in
//! seconds: GLib's on Linux, Foundation's `TimeZone` on the Mac). The core holds no time zone rules of its own, so the
//! offset is asked for at the time chosen as well as at now: a day that changes to or from summer time still sends at
//! 9:00 on the clock. Remind Me takes the same times.
//!
//! **An open list of scheduled messages** is read when it opens and every [`SCHEDULED_READ_EVERY`] while it shows:
//! Talk says nothing, through Client Push or the chat, when another device schedules, changes or cancels one. It is
//! drawn again only when what it shows changed ([`ScheduledShown`]).

use crate::i18n::{fill, tr};
use std::time::Duration;
use talk_api::scheduled::ScheduledMessage;

/// How often an open list of scheduled messages is read again ([module docs](self)).
pub const SCHEDULED_READ_EVERY: Duration = Duration::from_secs(60);

/// What a list of scheduled messages shows, soonest first: each one's id, text, time and whether it failed. Two
/// readings that show the same leave the list as it is, with the focus where it was.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduledShown(Vec<(String, String, i64, bool)>);

impl ScheduledShown {
    pub fn of(messages: &[ScheduledMessage]) -> Self {
        let mut shown: Vec<(String, String, i64, bool)> = messages.iter().map(|message| (message.id.clone(), message.message.clone(), message.send_at, message.failed())).collect();
        shown.sort_by(|left, right| (left.2, &left.0).cmp(&(right.2, &right.0)));
        ScheduledShown(shown)
    }
}

/// In an Hour: an hour from now.
pub const AN_HOUR: i64 = 3600;

/// The hour Tomorrow at 9:00 sends at, and the time a custom time starts at, tomorrow, as the Mac's sheet does.
pub const MORNING: u32 = 9;

const DAY: i64 = 86_400;

/// In an Hour, from `now` (seconds since the epoch).
pub fn in_an_hour(now: i64) -> i64 {
    now + AN_HOUR
}

/// 9:00 ([`MORNING`]) on the clock `days` from today, in seconds since the epoch: Tomorrow at 9:00 for 1, and where
/// Send Later's custom time starts. `offset_at` is the system's offset from UTC, in seconds, at an instant
/// ([module docs](self)).
pub fn morning_in(days: i32, now: i64, offset_at: impl Fn(i64) -> i64) -> i64 {
    let today = (now + offset_at(now)).div_euclid(DAY);
    let on_the_clock = (today + i64::from(days)) * DAY + i64::from(MORNING) * 3600;
    // The offset at the time itself: first guessed from now's, then asked again at the guess, which settles it unless
    // 9:00 falls in the hour a clock skips (no zone moves its clocks at 9:00).
    let guess = on_the_clock - offset_at(now);
    on_the_clock - offset_at(guess)
}

/// Next Monday at 9:00 (Remind Me's Next Week): on a Monday, next week's.
pub fn next_monday_morning(now: i64, offset_at: impl Fn(i64) -> i64) -> i64 {
    let today = (now + offset_at(now)).div_euclid(DAY);
    // 1 January 1970 was a Thursday: day 0 is weekday 4, counting Monday as 1 and Sunday as 7.
    let weekday = (today + 3).rem_euclid(7) + 1;
    morning_in(i32::try_from(8 - weekday).unwrap_or(7), now, offset_at)
}

/// How a scheduled time is confirmed: "Scheduled for today at 11:00", "Scheduled for tomorrow at 9:00" on the
/// system's calendar, else "Scheduled for 24 December 2026, 11:00". `time` is the time of day and `when` the date
/// with it, both in the platform's format; `offset_at` is the system's offset from UTC ([module docs](self)).
pub fn scheduled_for(at: i64, now: i64, offset_at: impl Fn(i64) -> i64, time: &str, when: &str) -> String {
    let day = |instant: i64| (instant + offset_at(instant)).div_euclid(DAY);
    match day(at) - day(now) {
        // Translators: a toast once a message is scheduled for later today; {time} is the time of day in the
        // desktop's clock format ("11:00", "11:00 AM").
        0 => fill(tr("Scheduled for today at {time}"), &[("time", &time)]),
        // Translators: a toast once a message is scheduled for tomorrow; {time} is the time of day in the desktop's
        // clock format.
        1 => fill(tr("Scheduled for tomorrow at {time}"), &[("time", &time)]),
        // Translators: a toast: {when} is a date with its time of day.
        _ => fill(tr("Scheduled for {when}"), &[("when", &when)]),
    }
}

/// Whether a chosen time may be scheduled: one still to come. A time already gone is never sent on time, so a picker
/// refuses it rather than leave Talk to send it at once.
pub fn still_to_come(at: i64, now: i64) -> bool {
    at > now
}

/// Why a chosen time cannot be scheduled, where it cannot: shown under the picker, and as a toast where the choice is
/// made with a button that stays pressable (Scheduled Messages' Save).
pub fn refusal(at: i64, now: i64) -> Option<&'static str> {
    // Translators: under a date and time picker for a scheduled message, when the time chosen has already passed.
    (!still_to_come(at, now)).then(|| tr("Choose a time still to come"))
}

/// Why a scheduled message cannot be saved as changed, where it cannot: it needs text (to send nothing, it is
/// cancelled), and a time still to come ([`refusal`]).
pub fn change_refusal(text: &str, at: i64, now: i64) -> Option<&'static str> {
    if text.trim().is_empty() {
        // Translators: Cancel names the Cancel Message button.
        return Some(tr("A scheduled message needs text; Cancel it to send nothing"));
    }
    refusal(at, now)
}

/// The messages scheduled from this app while it runs, until Talk posts them (SPEC.md, "Archived conversations"): a
/// message the person scheduled here unarchives its conversation when it is posted, as one sent at once does. Talk
/// says nothing of the post but the message, which reads as any other of the account's own, so the app asks: once a
/// scheduled message's time has passed and its conversation has had activity since ([`ScheduledHere::due`]), the
/// conversation's scheduled messages are read, and one of this app's no longer among them was posted
/// ([`ScheduledHere::listed`]). One deleted here is forgotten; one the server could not send (failed) too. Kept with
/// the account's files ([`ScheduledHere::waiting`], `files::AccountFiles::save_scheduled_here`) and read back at the
/// next start, so one whose time comes while the app is closed unarchives its conversation once the app is running
/// again. One that another device deletes after its time and before the app asks reads as posted.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScheduledHere {
    /// By the scheduled message's id: its conversation and the time it is sent at.
    waiting: std::collections::HashMap<String, (String, i64)>,
    /// When each conversation's scheduled messages were last asked for ([`SCHEDULED_ASK_EVERY`]).
    asked: std::collections::HashMap<String, i64>,
}

/// How long after asking for a conversation's scheduled messages they are asked for again, while one of this app's is
/// due and not yet posted (Talk posts them from a background job, which may run minutes after their time).
pub const SCHEDULED_ASK_EVERY: i64 = 30;

/// A message scheduled here and not yet posted, as it is kept on disk.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Waiting {
    pub id: String,
    pub token: String,
    pub send_at: i64,
}

impl ScheduledHere {
    /// Every message followed, by id: what is kept on disk.
    pub fn waiting(&self) -> Vec<Waiting> {
        let mut waiting: Vec<Waiting> = self.waiting.iter().map(|(id, (token, send_at))| Waiting { id: id.clone(), token: token.clone(), send_at: *send_at }).collect();
        waiting.sort_by(|left, right| left.id.cmp(&right.id));
        waiting
    }

    /// The messages kept on disk, followed again after a start.
    pub fn restore(&mut self, waiting: Vec<Waiting>) {
        for message in waiting {
            self.waiting.entry(message.id).or_insert((message.token, message.send_at));
        }
    }

    /// A message scheduled here, or its time changed.
    pub fn scheduled(&mut self, token: &str, id: &str, send_at: i64) {
        self.waiting.insert(id.to_string(), (token.to_string(), send_at));
    }

    /// A scheduled message deleted here.
    pub fn unscheduled(&mut self, id: &str) {
        self.waiting.remove(id);
    }

    /// The conversations whose scheduled messages to read now, kept as asked: one of this app's is due (its time
    /// passed, by `now`), the conversation's last activity (`activity`, from the list; `None` where it is not there)
    /// came at or after that time, and they were not asked for in the last [`SCHEDULED_ASK_EVERY`] seconds.
    pub fn due(&mut self, now: i64, activity: impl Fn(&str) -> Option<i64>) -> Vec<String> {
        let mut tokens: Vec<String> = self
            .waiting
            .values()
            .filter(|(token, send_at)| *send_at <= now && activity(token).is_some_and(|last| last >= *send_at))
            .filter(|(token, _)| self.asked.get(token).is_none_or(|asked| now - asked >= SCHEDULED_ASK_EVERY))
            .map(|(token, _)| token.clone())
            .collect();
        tokens.sort();
        tokens.dedup();
        for token in &tokens {
            self.asked.insert(token.clone(), now);
        }
        tokens
    }

    /// The conversation `token`'s scheduled messages as the server lists them now: whether one of this app's that was
    /// due (by `now`) was posted, gone from the list. Those posted and those that failed are forgotten; the rest wait.
    pub fn listed(&mut self, token: &str, listed: &[ScheduledMessage], now: i64) -> bool {
        let mut posted = false;
        self.waiting.retain(|id, (waiting_in, send_at)| {
            if waiting_in != token || *send_at > now {
                return true;
            }
            match listed.iter().find(|message| message.id == *id) {
                None => {
                    posted = true;
                    false
                }
                Some(message) => !message.failed(),
            }
        });
        self.asked.retain(|asked_in, _| self.waiting.values().any(|(waiting_in, _)| waiting_in == asked_in));
        posted
    }

    pub fn is_empty(&self) -> bool {
        self.waiting.is_empty()
    }

    /// The account signed out: nothing is followed.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_time_still_to_come_may_be_chosen() {
        let now = 1_766_000_000;
        assert_eq!(in_an_hour(now), now + 3600);
        assert!(still_to_come(now + 60, now));
        assert!(!still_to_come(now, now), "now is already gone by the time it is sent");
        assert!(!still_to_come(now - 60, now));
        assert_eq!(refusal(now + 60, now), None);
        assert_eq!(refusal(now - 86_400, now), Some("Choose a time still to come"));
    }

    fn scheduled(id: &str, text: &str, at: i64) -> ScheduledMessage {
        serde_json::from_value(serde_json::json!({
            "id": id, "actorType": "users", "actorId": "ann", "message": text, "createdAt": 1, "sendAt": at
        }))
        .unwrap()
    }

    #[test]
    fn a_reading_changes_the_list_only_when_what_it_shows_changed() {
        let first = [scheduled("2", "Lunch?", 200), scheduled("1", "Hi", 100)];
        let same_in_another_order = [scheduled("1", "Hi", 100), scheduled("2", "Lunch?", 200)];
        assert_eq!(ScheduledShown::of(&first), ScheduledShown::of(&same_in_another_order));
        let edited = [scheduled("1", "Hi there", 100), scheduled("2", "Lunch?", 200)];
        assert_ne!(ScheduledShown::of(&first), ScheduledShown::of(&edited), "its text changed elsewhere");
        let moved = [scheduled("1", "Hi", 150), scheduled("2", "Lunch?", 200)];
        assert_ne!(ScheduledShown::of(&first), ScheduledShown::of(&moved), "its time changed elsewhere");
        assert_ne!(ScheduledShown::of(&first), ScheduledShown::of(&first[..1]), "one cancelled elsewhere");
        assert_eq!(SCHEDULED_READ_EVERY, Duration::from_secs(60));
    }

    #[test]
    fn today_and_tomorrow_are_said_so() {
        // Wednesday 24 December 2025, 10:00 in Copenhagen (09:00 UTC).
        let morning = 1_766_566_800;
        let say = |at: i64| scheduled_for(at, morning, copenhagen, "11:00", "a date, 11:00");
        assert_eq!(say(morning + 3600), "Scheduled for today at 11:00");
        assert_eq!(say(morning + 13 * 3600 + 59 * 60), "Scheduled for today at 11:00", "23:59 is still today");
        assert_eq!(say(morning + 14 * 3600), "Scheduled for tomorrow at 11:00", "midnight on the clock is tomorrow");
        assert_eq!(say(morning + 25 * 3600), "Scheduled for tomorrow at 11:00");
        assert_eq!(say(morning + 49 * 3600), "Scheduled for a date, 11:00");
        // From 21:30 UTC on the 24th to 23:00 UTC: the same day in UTC, midnight of the 25th in Copenhagen.
        let (now, at) = (1_766_611_800, 1_766_617_200);
        assert_eq!(scheduled_for(at, now, |_| 0, "t", "w"), "Scheduled for today at t");
        assert_eq!(scheduled_for(at, now, copenhagen, "t", "w"), "Scheduled for tomorrow at t");
    }

    #[test]
    fn a_change_needs_text_and_a_time_to_come() {
        let now = 1_766_000_000;
        assert_eq!(change_refusal("  \n", now + 60, now), Some("A scheduled message needs text; Cancel it to send nothing"));
        assert_eq!(change_refusal("hi", now - 60, now), Some("Choose a time still to come"));
        assert_eq!(change_refusal("hi", now + 60, now), None);
    }

    /// Copenhagen's offset in 2025: UTC+2 from 30 March 01:00 UTC to 26 October 01:00 UTC, else UTC+1.
    fn copenhagen(at: i64) -> i64 {
        if (1_743_296_400..1_761_440_400).contains(&at) { 7200 } else { 3600 }
    }

    #[test]
    fn tomorrow_morning_is_on_the_clock() {
        // Wednesday 24 December 2025, 22:30 in Copenhagen: 9:00 on the 25th there.
        let evening = 1_766_611_800;
        assert_eq!(morning_in(1, evening, copenhagen), 1_766_649_600);
        // Two hours on it is the 25th already: tomorrow is the 26th.
        assert_eq!(morning_in(1, evening + 2 * 3600, copenhagen), 1_766_736_000);
        assert_eq!(morning_in(1, evening, |_| 0), 1_766_653_200, "in UTC, still the 24th");
        // 22:30 on the 24th in New York.
        assert_eq!(morning_in(1, 1_766_633_400, |_| -5 * 3600), 1_766_671_200, "west of UTC");
        assert_eq!(morning_in(0, evening, copenhagen), 1_766_649_600 - 86_400, "today's, though gone");
    }

    #[test]
    fn a_change_of_summer_time_keeps_nine_on_the_clock() {
        // Saturday 29 March 2025 at noon in Copenhagen; the clocks go forward that night.
        assert_eq!(morning_in(1, 1_743_246_000, copenhagen), 1_743_318_000);
        // Saturday 25 October 2025 at noon; back to winter time that night.
        assert_eq!(morning_in(1, 1_761_386_400, copenhagen), 1_761_465_600);
    }

    #[test]
    fn next_monday_is_next_weeks_on_a_monday() {
        // From Wednesday 24 December 2025, 22:30: Monday 29 December at 9:00.
        assert_eq!(next_monday_morning(1_766_611_800, copenhagen), 1_766_995_200);
        // From Monday 29 December at 10:00: Monday 5 January 2026.
        assert_eq!(next_monday_morning(1_766_998_800, copenhagen), 1_767_600_000);
        // From Sunday 28 December at 20:00: the next day.
        assert_eq!(next_monday_morning(1_766_948_400, copenhagen), 1_766_995_200);
    }

    #[test]
    fn a_message_scheduled_here_is_followed_until_it_is_posted() {
        let listed = |id: &str, failed: bool| -> ScheduledMessage {
            let mut message = serde_json::json!({ "id": id, "actorType": "users", "actorId": "ann", "message": "Later", "createdAt": 1, "sendAt": 100 });
            if failed {
                message["originalSendAt"] = 100.into();
            }
            serde_json::from_value(message).unwrap()
        };
        let mut here = ScheduledHere::default();
        here.scheduled("a", "1", 100);
        here.scheduled("b", "2", 200);
        here.scheduled("c", "3", 100);
        here.unscheduled("3");
        let activity = |token: &str| match token {
            "a" => Some(150),
            "b" => Some(300),
            _ => None,
        };
        assert!(here.due(99, activity).is_empty(), "its time has not come");
        assert!(here.due(150, |_| Some(99)).is_empty(), "nothing happened in the conversation since its time");
        assert_eq!(here.due(150, activity), ["a"], "b's time has not come; c was deleted here");
        assert!(!here.listed("a", &[listed("1", false)], 150), "still waiting on the server");
        assert!(here.due(160, activity).is_empty(), "asked a moment ago");
        assert_eq!(here.due(180, activity), ["a"], "asked again a while later");
        assert!(here.listed("a", &[], 180), "gone from the server's list: posted");
        assert!(here.due(400, activity) == ["b"]);
        assert!(!here.listed("b", &[listed("2", true)], 400), "the server could not send it");
        assert!(here.is_empty(), "posted and failed ones are forgotten");
        here.scheduled("a", "4", 500);
        assert!(!here.listed("a", &[], 400), "not due yet: not asked about");
        assert!(!here.is_empty());
    }
}
