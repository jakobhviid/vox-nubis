//! Users' statuses as the apps show them: a message that has cleared is not shown, a predefined message is filled
//! in from the predefined list, and a predefined message's "clear after" becomes a time.
//!
//! Nextcloud clears an expired message itself, but only by a background job, so an answer can still carry a message
//! whose `clearAt` has passed; it is dropped here. Setting a predefined message answers it without its text and emoji
//! (only `messageId`), and sets no `clearAt` unless one is given: [`fill_predefined`] and [`clear_at`] do what the
//! server leaves to the client. Setting a message follows one set of rules on both apps: [`clear_choices`] offers when
//! it clears, and [`message_change`] decides what to send.

use crate::i18n::to_translate;
use talk_api::user_status::{ClearAt, OwnStatus, PredefinedStatus, StatusType};

/// Where a status sorts among others: online, away, busy, do not disturb, then offline, invisible or none.
pub fn presence_rank(status: Option<&str>) -> u8 {
    match status {
        Some("online") => 0,
        Some("away") => 1,
        Some("busy") => 2,
        Some("dnd") => 3,
        _ => 4,
    }
}

/// A status ready to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub status: StatusType,
    pub icon: Option<String>,
    pub message: Option<String>,
}

/// What to show for a status at `now`: its message and emoji only while they have not cleared, and invisible shown
/// as offline (to the account itself it is still invisible, so pass `own` to keep it).
pub fn shown(status: StatusType, icon: Option<&str>, message: Option<&str>, clear_at: Option<i64>, now: i64, own: bool) -> Shown {
    let cleared = clear_at.is_some_and(|at| at <= now);
    let status = if status == StatusType::Invisible && !own { StatusType::Offline } else { status };
    let keep = |text: Option<&str>| text.filter(|text| !text.is_empty() && !cleared).map(str::to_string);
    Shown { status, icon: keep(icon), message: keep(message) }
}

/// Someone else's status in one line, for a one-to-one's header: its name ("Online", "Away", "Busy", "Do Not
/// Disturb", "Offline"), their message with its emoji while it has not cleared, and, while they are away, busy or
/// not to be disturbed with a message that clears, when they are back (`back` words that time: "Back at 14:00").
/// Empty when the server tells no status (its user status app is off).
pub fn presence_line(status: Option<&str>, icon: Option<&str>, message: Option<&str>, clear_at: Option<i64>, now: i64, back: impl Fn(i64) -> String) -> String {
    // In the core's words (`crate::statuses`); invisible is offline to others.
    let name = match status {
        Some("online" | "away" | "busy" | "dnd" | "offline") => crate::statuses::words(crate::statuses::parse(status.unwrap_or_default())),
        Some("invisible") => crate::statuses::words(StatusType::Offline),
        _ => return String::new(),
    };
    let cleared = clear_at.is_some_and(|at| at <= now);
    let keep = |text: Option<&str>| text.map(str::trim).filter(|text| !text.is_empty() && !cleared).map(str::to_string);
    let mut parts = vec![name.to_string()];
    let said = match (keep(icon), keep(message)) {
        (Some(icon), Some(message)) => Some(format!("{icon} {message}")),
        (None, Some(message)) => Some(message),
        _ => None,
    };
    if let Some(said) = said {
        parts.push(said);
        if let (Some(at), true) = (clear_at, matches!(status, Some("away" | "busy" | "dnd"))) {
            parts.push(back(at));
        }
    }
    parts.join(" · ")
}

/// Fills a predefined message's text and emoji from the predefined list, where the server left them out.
pub fn fill_predefined(mut status: OwnStatus, predefined: &[PredefinedStatus]) -> OwnStatus {
    if !status.message_is_predefined {
        return status;
    }
    let Some(known) = status.message_id.as_deref().and_then(|id| predefined.iter().find(|candidate| candidate.id == id)) else {
        return status;
    };
    if status.message.as_deref().is_none_or(str::is_empty) {
        status.message = Some(known.message.clone());
    }
    if status.icon.as_deref().is_none_or(str::is_empty) {
        status.icon = Some(known.icon.clone());
    }
    status
}

/// When a predefined message should clear, set at `now` (seconds since the epoch) by someone whose clock is
/// `utc_offset` seconds ahead of UTC: after its period, or at the end of the local day, or of the local week (which
/// ends as Monday begins). `None` for a message that stays.
pub fn clear_at(rule: Option<&ClearAt>, now: i64, utc_offset: i64) -> Option<i64> {
    const DAY: i64 = 86_400;
    match rule? {
        ClearAt::Period { time } => Some(now + time),
        ClearAt::EndOf { time } => {
            let local = now + utc_offset;
            let next_midnight = (local.div_euclid(DAY) + 1) * DAY;
            let end = match time.as_str() {
                "week" => {
                    // 1970-01-01 was a Thursday: day 0 is weekday 3 counting from Monday as 0.
                    let weekday = (local.div_euclid(DAY) + 3).rem_euclid(7);
                    next_midnight + (6 - weekday) * DAY
                }
                _ => next_midnight,
            };
            Some(end - utc_offset)
        }
    }
}

/// When a status message clears by itself, as both apps offer it, in order: its title (marked, translated where it
/// shows) and its rule (`None` for never, the first and the default). Each of Nextcloud's suggestions clears at one
/// of them (Be right back after 15 minutes).
pub fn clear_choices() -> Vec<(&'static str, Option<ClearAt>)> {
    vec![
        // Translators: when one's status message clears by itself: never, after a while, or at the end of the day or
        // week.
        (to_translate("Don't Clear"), None),
        // Translators: when one's status message clears by itself (Nextcloud's Be right back).
        (to_translate("15 Minutes"), Some(ClearAt::Period { time: 15 * 60 })),
        (to_translate("30 Minutes"), Some(ClearAt::Period { time: 30 * 60 })),
        (to_translate("1 Hour"), Some(ClearAt::Period { time: 60 * 60 })),
        (to_translate("4 Hours"), Some(ClearAt::Period { time: 4 * 60 * 60 })),
        (to_translate("Today"), Some(ClearAt::EndOf { time: "day".into() })),
        (to_translate("This Week"), Some(ClearAt::EndOf { time: "week".into() })),
    ]
}

/// Which of [`clear_choices`] a rule is, such as a suggestion's own: Don't Clear (0) for one not offered.
pub fn clear_choice_of(rule: Option<&ClearAt>) -> usize {
    clear_choices().iter().position(|(_, offered)| offered.as_ref() == rule).unwrap_or(0)
}

/// What setting a status message sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MessageChange {
    /// The server's suggestion, by its id, so it shows in each person's language.
    Predefined { id: String },
    /// A message of one's own, with its emoji where one was chosen.
    Custom { icon: Option<String>, message: String },
    /// No text: the message is cleared.
    Clear,
}

/// What to send for the message typed (`message`) and the emoji chosen (`icon`), where a suggestion was `picked`: the
/// suggestion while its text and emoji are still as it gave them, else the text as one's own, and nothing typed
/// clears the message.
pub fn message_change(message: &str, icon: Option<&str>, picked: Option<&PredefinedStatus>) -> MessageChange {
    let message = message.trim();
    let icon = icon.map(str::trim).filter(|icon| !icon.is_empty());
    match picked {
        Some(picked) if picked.message == message && icon == Some(picked.icon.as_str()) => MessageChange::Predefined { id: picked.id.clone() },
        _ if message.is_empty() => MessageChange::Clear,
        _ => MessageChange::Custom { icon: icon.map(str::to_string), message: message.to_string() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn predefined() -> Vec<PredefinedStatus> {
        serde_json::from_str(r#"[{"id":"meeting","icon":"📅","message":"In a meeting","clearAt":{"type":"period","time":3600}}]"#).unwrap()
    }

    #[test]
    fn a_cleared_message_is_not_shown_and_invisible_is_offline_to_others() {
        let live = shown(StatusType::Dnd, Some("🧪"), Some("Probing"), Some(100), 99, false);
        assert_eq!(live.message.as_deref(), Some("Probing"));
        let gone = shown(StatusType::Dnd, Some("🧪"), Some("Probing"), Some(100), 100, false);
        assert!(gone.message.is_none() && gone.icon.is_none());
        assert_eq!(shown(StatusType::Invisible, None, None, None, 0, false).status, StatusType::Offline);
        assert_eq!(shown(StatusType::Invisible, None, None, None, 0, true).status, StatusType::Invisible);
    }

    #[test]
    fn a_presence_line_names_the_status_then_the_message_then_the_return() {
        let back = |at: i64| format!("Back at {at}");
        assert_eq!(presence_line(Some("online"), None, None, None, 0, back), "Online");
        assert_eq!(presence_line(Some("dnd"), Some("📅"), Some("In a meeting"), Some(100), 50, back), "Do Not Disturb · 📅 In a meeting · Back at 100");
        // Online with a message: no return to tell.
        assert_eq!(presence_line(Some("online"), Some("🏠"), Some("Working from home"), Some(100), 50, back), "Online · 🏠 Working from home");
        // A cleared message is not shown, nor its time.
        assert_eq!(presence_line(Some("away"), Some("🌴"), Some("Holiday"), Some(100), 100, back), "Away");
        assert_eq!(presence_line(Some("invisible"), None, None, None, 0, back), "Offline");
        assert_eq!(presence_line(None, None, Some("ignored"), None, 0, back), "");
    }

    #[test]
    fn a_predefined_message_is_filled_in() {
        let answer: OwnStatus = serde_json::from_str(
            r#"{"userId":"carol","message":null,"messageId":"meeting","messageIsPredefined":true,"icon":null,"clearAt":null,"status":"dnd","statusIsUserDefined":true}"#,
        )
        .unwrap();
        let filled = fill_predefined(answer, &predefined());
        assert_eq!((filled.message.as_deref(), filled.icon.as_deref()), (Some("In a meeting"), Some("📅")));
    }

    #[test]
    fn clear_times_follow_the_rule_and_the_local_clock() {
        assert_eq!(clear_at(None, 1_000, 0), None);
        assert_eq!(clear_at(Some(&ClearAt::Period { time: 3600 }), 1_000, 0), Some(4_600));
        // Thursday 1970-01-01 12:00 UTC, in UTC and two hours ahead.
        let noon = 12 * 3600;
        assert_eq!(clear_at(Some(&ClearAt::EndOf { time: "day".into() }), noon, 0), Some(86_400));
        assert_eq!(clear_at(Some(&ClearAt::EndOf { time: "day".into() }), noon, 7200), Some(86_400 - 7200));
        // The week ends as Monday 1970-01-05 begins.
        assert_eq!(clear_at(Some(&ClearAt::EndOf { time: "week".into() }), noon, 0), Some(4 * 86_400));
    }

    #[test]
    fn a_suggestion_is_sent_as_itself_until_it_is_changed() {
        let meeting = &predefined()[0];
        assert_eq!(message_change(" In a meeting ", Some("📅"), Some(meeting)), MessageChange::Predefined { id: "meeting".into() });
        // Its text or its emoji changed: one's own message.
        assert_eq!(message_change("In a long meeting", Some("📅"), Some(meeting)), MessageChange::Custom { icon: Some("📅".into()), message: "In a long meeting".into() });
        assert_eq!(message_change("In a meeting", Some("🧪"), Some(meeting)), MessageChange::Custom { icon: Some("🧪".into()), message: "In a meeting".into() });
        assert_eq!(message_change("Lunch", None, None), MessageChange::Custom { icon: None, message: "Lunch".into() });
        assert_eq!(message_change("  ", Some("🍕"), None), MessageChange::Clear);
        assert_eq!(message_change("", Some("📅"), Some(meeting)), MessageChange::Clear);
    }

    #[test]
    fn clear_choices_start_with_never_and_find_a_suggestion_s_rule() {
        let choices = clear_choices();
        assert_eq!(choices[0].1, None);
        assert_eq!(clear_choice_of(Some(&ClearAt::Period { time: 900 })), 1);
        assert_eq!(clear_choice_of(Some(&ClearAt::Period { time: 3600 })), 3);
        assert_eq!(clear_choice_of(Some(&ClearAt::EndOf { time: "week".into() })), 6);
        assert_eq!(clear_choice_of(Some(&ClearAt::Period { time: 7 })), 0);
        assert_eq!(clear_choice_of(None), 0);
    }

    #[test]
    fn statuses_rank_reachable_first() {
        assert!(presence_rank(Some("online")) < presence_rank(Some("away")));
        assert!(presence_rank(Some("dnd")) < presence_rank(Some("offline")));
        assert_eq!(presence_rank(None), presence_rank(Some("invisible")));
    }
}
