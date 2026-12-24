//! Where a conversation was left, kept for the session (DESIGN.md, "The timeline"), the same rules in both apps: a
//! conversation left at an older message, scrolled up from the newest, opens there again while the app runs, with
//! the messages around it loaded, rather than at the newest alone. Kept in memory only: a new start, or signing out,
//! opens every conversation as before.
//!
//! **The order** where a conversation opens, first rule first:
//! 1. **A message gone to** (a search hit, a notification's message, a quote, a pin): the platform goes to it, and the
//!    place kept is dropped ([`ReadingPlaces::open`] is told nothing of it; the platform drops [`Opening::Place`]).
//! 2. **Unread messages:** the "New Messages" line, before the first unread message, with the unread under it
//!    ([`Opening::Unread`]). What came since the person left is what they open it for; the jump button and the
//!    line's place are as on any opening with unread messages, and the place kept is forgotten.
//! 3. **The place kept** ([`Opening::Place`]): the message that was at the top of the view, at the same height in it,
//!    with the jump button to the newest.
//! 4. **The newest messages** ([`Opening::Newest`]).

use std::collections::HashMap;

/// A place in a conversation's timeline: the message at the top of the view, and where its top was in the view, in
/// the platform's own units (negative where the message was cut off at the view's top).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadingPlace {
    pub message_id: i64,
    pub offset: f64,
}

/// The place a conversation's view was left at: `None` where it was at the newest messages (following them), else
/// the first message from the top of `on_screen` (each row's newest message, 0 for a row that is not a message: a
/// day, the "New Messages" line, a gap), from the top of the view down, with where its top was.
pub fn left_at(at_newest: bool, on_screen: impl IntoIterator<Item = (i64, f64)>) -> Option<ReadingPlace> {
    if at_newest {
        return None;
    }
    on_screen.into_iter().find(|(message_id, _)| *message_id > 0).map(|(message_id, offset)| ReadingPlace { message_id, offset })
}

/// Where a conversation opens (the module's order, without a message gone to, which is the platform's).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Opening {
    /// At the newest messages.
    Newest,
    /// At the "New Messages" line, before the first unread message.
    Unread,
    /// Where it was left.
    Place(ReadingPlace),
}

/// The places conversations were left at in this session, by token.
#[derive(Debug, Default)]
pub struct ReadingPlaces {
    kept: HashMap<String, ReadingPlace>,
}

impl ReadingPlaces {
    /// A conversation's view was left (another one opened, the window closed): at `place` ([`left_at`]), or at the
    /// newest messages, which forgets the place kept.
    pub fn leave(&mut self, token: &str, place: Option<ReadingPlace>) {
        match place {
            Some(place) => {
                self.kept.insert(token.to_string(), place);
            }
            None => {
                self.kept.remove(token);
            }
        }
    }

    /// Where a conversation opens, given whether it has unread messages from others (Talk's `unreadMessages`); the
    /// place kept is taken, as leaving keeps it again.
    pub fn open(&mut self, token: &str, unread: bool) -> Opening {
        let kept = self.kept.remove(token);
        match kept {
            _ if unread => Opening::Unread,
            Some(place) => Opening::Place(place),
            None => Opening::Newest,
        }
    }

    /// A conversation the account is no longer in.
    pub fn forget(&mut self, token: &str) {
        self.kept.remove(token);
    }

    /// Signed out: every place goes.
    pub fn clear(&mut self) {
        self.kept.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(message_id: i64, offset: f64) -> ReadingPlace {
        ReadingPlace { message_id, offset }
    }

    #[test]
    fn a_view_at_the_newest_keeps_no_place() {
        assert_eq!(left_at(true, [(12, 0.0), (13, 80.0)]), None);
    }

    #[test]
    fn the_place_is_the_first_message_from_the_top() {
        // A day's heading and the "New Messages" line are not messages: the first message under them is the place.
        assert_eq!(left_at(false, [(0, -10.0), (0, 20.0), (42, 50.0), (43, 120.0)]), Some(place(42, 50.0)));
        // A message cut off at the top keeps where its top was, above the view.
        assert_eq!(left_at(false, [(41, -35.5), (42, 50.0)]), Some(place(41, -35.5)));
        assert_eq!(left_at(false, [(0, 0.0)]), None);
        assert_eq!(left_at(false, []), None);
    }

    #[test]
    fn a_conversation_opens_where_it_was_left() {
        let mut places = ReadingPlaces::default();
        places.leave("abc", Some(place(42, 50.0)));
        assert_eq!(places.open("abc", false), Opening::Place(place(42, 50.0)));
        // Taken: left again, the view keeps it again.
        assert_eq!(places.open("abc", false), Opening::Newest);
    }

    #[test]
    fn unread_messages_win_over_the_place() {
        let mut places = ReadingPlaces::default();
        places.leave("abc", Some(place(42, 50.0)));
        assert_eq!(places.open("abc", true), Opening::Unread);
        // The place is gone with it: what the person reads next is kept when they leave.
        assert_eq!(places.open("abc", false), Opening::Newest);
        assert_eq!(places.open("new", true), Opening::Unread);
    }

    #[test]
    fn leaving_at_the_newest_forgets_the_place() {
        let mut places = ReadingPlaces::default();
        places.leave("abc", Some(place(42, 50.0)));
        places.leave("abc", None);
        assert_eq!(places.open("abc", false), Opening::Newest);
    }

    #[test]
    fn places_are_by_conversation_and_go_on_signing_out() {
        let mut places = ReadingPlaces::default();
        places.leave("abc", Some(place(42, 50.0)));
        places.leave("def", Some(place(7, 0.0)));
        places.forget("def");
        assert_eq!(places.open("def", false), Opening::Newest);
        places.leave("def", Some(place(7, 0.0)));
        places.clear();
        assert_eq!(places.open("abc", false), Opening::Newest);
        assert_eq!(places.open("def", false), Opening::Newest);
    }
}
