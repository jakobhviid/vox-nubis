//! A conversation opened again where it was left, on the Mac (ROADMAP.md, M3, step 8; `vox_core::reading_place`,
//! which Linux uses too): the account keeps each conversation's place, the table tells where its view was as it goes
//! ([`Account::leave_reading_place`]), and an opened conversation says where it opens ([`Conversation::opening`]).
//!
//! **The order is the core's:** a message gone to (the app's, which drops the place), then the "New Messages" line
//! where there are unread messages, then the place kept, then the newest. Kept with the account's cache from the
//! connection on (`ReadingPlaces::keep_in`, at [`crate::account::AccountEvent::Connected`] and as a conversation opens),
//! so a conversation opens where it was left after a new start too: signing out forgets every place, and leaving a
//! conversation, or the conversation going, forgets its own.

use vox_core::reading_place::{self, Opening, ReadingPlace};

use crate::account::Account;
use crate::timeline::{locked, Conversation};

/// Where a conversation opens.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum ReadingOpening {
    /// At the newest messages.
    Newest,
    /// At the "New Messages" line, before the first unread message.
    Unread,
    /// Where it was left: `message_id`'s row with its top `offset` points below the view's top (negative where it
    /// was cut off above it).
    Place { message_id: i64, offset: f64 },
}

impl From<Opening> for ReadingOpening {
    fn from(opening: Opening) -> Self {
        match opening {
            Opening::Newest => ReadingOpening::Newest,
            Opening::Unread => ReadingOpening::Unread,
            Opening::Place(place) => ReadingOpening::Place { message_id: place.message_id, offset: place.offset },
        }
    }
}

/// A row on screen as the view was left: the newest message it stands for (0 for a row that is not a message: a
/// day, the "New Messages" line, a gap) and where its top was, in points below the view's top.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct OnScreen {
    pub message_id: i64,
    pub offset: f64,
}

#[uniffi::export]
impl Account {
    /// A conversation's view was left (another opened, its window closed): `at_newest` where it followed the newest
    /// messages, which forgets its place; else `on_screen`'s rows from the view's top down, the first message among
    /// them kept.
    pub fn leave_reading_place(&self, token: String, at_newest: bool, on_screen: Vec<OnScreen>) {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.leave_reading_place(token, at_newest, on_screen),
        };
        let place: Option<ReadingPlace> = reading_place::left_at(at_newest, on_screen.iter().map(|row| (row.message_id, row.offset)));
        log::info!("reading place: left {}", if place.is_some() { "part-way up" } else { "at the newest" });
        locked(&self.reading_places).leave(&token, place);
    }
}

#[uniffi::export]
impl Conversation {
    /// Where the conversation opened, decided as it opened: the table places its view there once the rows come
    /// (the place's message loaded around it where it is not among them), unless the person goes to a message or
    /// scrolls first.
    pub fn opening(&self) -> ReadingOpening {
        self.inner.opening
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cores_opening_crosses_as_it_is() {
        assert_eq!(ReadingOpening::from(Opening::Unread), ReadingOpening::Unread);
        assert_eq!(
            ReadingOpening::from(Opening::Place(ReadingPlace { message_id: 42, offset: -12.5 })),
            ReadingOpening::Place { message_id: 42, offset: -12.5 }
        );
    }
}
