//! Who is typing in the open conversation, and when this client says that it types (SPEC.md, "The window (Linux)",
//! typing): the rules, without the signaling that carries them ([`crate::conversation`] runs that).
//!
//! Others' typing is heard by their signaling session; each stops showing after [`OTHERS_QUIET`] without a word, as a
//! client that went away never says it stopped. One's own starts with the first character typed and stops when the
//! composer is emptied or after [`OWN_QUIET`] without typing.

use crate::i18n::{fill, tr, tr_n};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long one's own typing lasts after the last key.
pub const OWN_QUIET: Duration = Duration::from_secs(4);
/// How long someone else's typing shows without them saying it again.
pub const OTHERS_QUIET: Duration = Duration::from_secs(15);

#[derive(Debug, Default)]
pub struct Typing {
    /// Others typing, by their signaling session, with when they last said so.
    others: HashMap<String, Instant>,
    /// When this client last typed, while it counts as typing.
    own_last: Option<Instant>,
    /// Whether the others were told that this client types.
    own_told: bool,
}

impl Typing {
    pub fn new() -> Self {
        Self::default()
    }

    /// A session said it started or stopped typing. Answers whether who types changed.
    pub fn heard(&mut self, session: &str, typing: bool, now: Instant) -> bool {
        if typing {
            self.others.insert(session.to_string(), now).is_none()
        } else {
            self.others.remove(session).is_some()
        }
    }

    /// The sessions typing now.
    pub fn sessions(&self) -> impl Iterator<Item = &String> {
        self.others.keys()
    }

    /// The composer changed: `has_text` is whether anything but spaces is in it. Answers what to tell the others,
    /// if anything: `Some(true)` that this client types, `Some(false)` that it stopped.
    pub fn typed(&mut self, has_text: bool, now: Instant) -> Option<bool> {
        if !has_text {
            self.own_last = None;
            return self.tell(false);
        }
        self.own_last = Some(now);
        self.tell(true)
    }

    /// The time passed: others quiet too long stop showing, and one's own typing stops after [`OWN_QUIET`]. Answers
    /// whether who types changed, and whether to tell the others that this client stopped.
    pub fn expire(&mut self, now: Instant) -> (bool, bool) {
        let before = self.others.len();
        self.others.retain(|_, since| now.duration_since(*since) < OTHERS_QUIET);
        let quiet = self.own_last.is_some_and(|last| now.duration_since(last) >= OWN_QUIET);
        let stop = quiet && {
            self.own_last = None;
            self.tell(false) == Some(false)
        };
        (self.others.len() != before, stop)
    }

    /// When [`Typing::expire`] has something to do next, if ever.
    pub fn next_deadline(&self) -> Option<Instant> {
        let others = self.others.values().map(|since| *since + OTHERS_QUIET);
        let own = self.own_last.map(|last| last + OWN_QUIET);
        others.chain(own).min()
    }

    /// Whether the others were told that this client types: what [`Typing::typed`] changes.
    fn tell(&mut self, typing: bool) -> Option<bool> {
        if self.own_told == typing {
            return None;
        }
        self.own_told = typing;
        Some(typing)
    }
}

/// The line under the messages for who types: their names, sorted and each once. Empty for nobody.
pub fn line(names: &[String]) -> String {
    let mut names = names.to_vec();
    names.sort();
    names.dedup();
    match names.as_slice() {
        [] => String::new(),
        // Translators: the line under a conversation's messages while others type. {one} and {two} are names,
        // {count} how many more type.
        [one] => fill(tr("{one} is typing…"), &[("one", one)]),
        [one, two] => fill(tr("{one} and {two} are typing…"), &[("one", one), ("two", two)]),
        [one, ..] => fill(tr_n("{one} and {count} other are typing…", "{one} and {count} others are typing…", (names.len() - 1) as u64), &[("one", one), ("count", &(names.len() - 1))]),
    }
}

/// The name for a session that types: its user's display name as their newest message gives it (`display_name`),
/// else their user id, "A guest" for a guest, and "Someone" for a session the signaling has not named.
pub fn name(user: Option<&str>, display_name: impl Fn(&str) -> Option<String>) -> String {
    match user {
        // Translators: a guest who types, without a name, in the line under the messages (A guest is typing…).
        Some(user) => display_name(user).unwrap_or_else(|| if user.is_empty() { tr("A guest").to_string() } else { user.to_string() }),
        // Translators: someone whose name is not known, in the line under the messages (Someone is typing…).
        None => tr("Someone").to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_typing_is_told_once_and_stops_when_quiet_or_emptied() {
        let start = Instant::now();
        let mut typing = Typing::new();
        assert_eq!(typing.typed(true, start), Some(true));
        assert_eq!(typing.typed(true, start + Duration::from_secs(1)), None, "told once");
        assert_eq!(typing.expire(start + Duration::from_secs(4)), (false, false), "four seconds after the last key, not the first");
        assert_eq!(typing.expire(start + Duration::from_secs(5)), (false, true));
        assert_eq!(typing.next_deadline(), None);
        assert_eq!(typing.typed(true, start + Duration::from_secs(6)), Some(true));
        assert_eq!(typing.typed(false, start + Duration::from_secs(7)), Some(false), "an emptied composer stops at once");
        assert_eq!(typing.typed(false, start + Duration::from_secs(8)), None);
    }

    #[test]
    fn others_typing_expires_after_fifteen_quiet_seconds() {
        let start = Instant::now();
        let mut typing = Typing::new();
        assert!(typing.heard("a", true, start));
        assert!(!typing.heard("a", true, start + Duration::from_secs(10)), "said again, still the same people");
        assert_eq!(typing.next_deadline(), Some(start + Duration::from_secs(25)));
        assert_eq!(typing.expire(start + Duration::from_secs(20)), (false, false));
        assert_eq!(typing.expire(start + Duration::from_secs(25)), (true, false));
        assert!(typing.heard("b", true, start));
        assert!(typing.heard("b", false, start));
        assert!(!typing.heard("b", false, start));
    }

    #[test]
    fn the_line_names_who_types() {
        assert_eq!(line(&[]), "");
        assert_eq!(line(&["Leon".into(), "Leon".into()]), "Leon is typing…");
        assert_eq!(line(&["Leon".into(), "Carol".into()]), "Carol and Leon are typing…");
        assert_eq!(line(&["Leon".into(), "Carol".into(), "Bob".into()]), "Bob and 2 others are typing…");
        assert_eq!(name(Some(""), |_| None), "A guest");
        assert_eq!(name(Some("leon"), |_| None), "leon");
        assert_eq!(name(Some("leon"), |_| Some("Leon".into())), "Leon");
        assert_eq!(name(None, |_| None), "Someone");
    }
}
