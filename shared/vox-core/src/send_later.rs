//! Send Later's rules, the same in every app (DESIGN.md, "The conversation"; docs/mac-design.md, "The composer"): the
//! times offered, and which time a person may choose. Talk sends a scheduled message itself at its time
//! (`talk_api::scheduled`). A time in the person's calendar (tomorrow at 9:00, a day and an hour picked) is the app's
//! to make, from the system's clock and time zone; what is decided about it is here.

use crate::i18n::tr;

/// In an Hour: an hour from now.
pub const AN_HOUR: i64 = 3600;

/// The hour Tomorrow at 9:00 sends at, and the time a custom time starts at, tomorrow, as the Mac's sheet does.
pub const MORNING: u32 = 9;

/// In an Hour, from `now` (seconds since the epoch).
pub fn in_an_hour(now: i64) -> i64 {
    now + AN_HOUR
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
}
