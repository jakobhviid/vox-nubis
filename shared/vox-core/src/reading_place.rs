//! Where a conversation was left (DESIGN.md, "The timeline"), the same rules in both apps: a conversation left at an
//! older message, scrolled up from the newest, opens there again, with the messages around it, rather than at the
//! newest alone. Kept across a new start where the platform gives the account's files ([`ReadingPlaces::keep_in`]):
//! each place in the cache folder beside the conversation's cached runs ([`AccountFiles::save_reading_place`]), whose
//! run around it shows at once. Signing out forgets every place, as the cache goes with the account.
//!
//! **The order** where a conversation opens, first rule first:
//! 1. **A message gone to** (a search hit, a notification's message, a quote, a pin): the platform goes to it, and the
//!    place kept is dropped ([`ReadingPlaces::open`] is told nothing of it; the platform drops [`Opening::Place`]).
//! 2. **Unread messages:** the "New Messages" line, before the first unread message, with the unread under it
//!    ([`Opening::Unread`]). What came since the person left is what they open it for; the jump button and the
//!    line's place are as on any opening with unread messages, and the place kept is forgotten. Known from the
//!    conversation list's count as it opens, and again from the server's first snapshot of its messages
//!    ([`settle`]): a message that came after the conversation was left, opened again before the list's next
//!    refresh, is in that snapshot only.
//! 3. **The place kept** ([`Opening::Place`]): the message that was at the top of the view, at the same height in it,
//!    with the jump button to the newest.
//! 4. **The newest messages** ([`Opening::Newest`]).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use talk_api::chat::Message;

use crate::files::AccountFiles;
use crate::timeline::count_unread;

/// A place in a conversation's timeline: the message at the top of the view, and where its top was in the view, in
/// the platform's own units (negative where the message was cut off at the view's top).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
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

/// The server's first snapshot of a conversation's messages decides again where it opens: the list's count is from
/// its last refresh, so a message from someone else that came after the conversation was left is known only here.
/// Opened at its place, with such messages past the account's read marker as it opened (`read_marker`), the "New
/// Messages" rule wins ([`Opening::Unread`]), as it would have with the list's count; any other opening stands.
pub fn settle<'a>(opening: Opening, read_marker: i64, own: &crate::store::identities::Own, messages: impl IntoIterator<Item = &'a Message>) -> Opening {
    match opening {
        Opening::Place(_) if count_unread(messages, read_marker, own) > 0 => Opening::Unread,
        _ => opening,
    }
}

/// The places conversations were left at, by token: in memory, and on disk once [`ReadingPlaces::keep_in`] gives the
/// account's files.
#[derive(Debug, Default)]
pub struct ReadingPlaces {
    kept: HashMap<String, ReadingPlace>,
    /// The account's files and its key, where places outlive the app.
    disk: Option<(AccountFiles, String)>,
}

impl ReadingPlaces {
    /// Keeps places in `files` for `account` (its key) from now on, so they outlive the app. Given again for the same
    /// account, nothing changes; for another, the places held in memory go.
    pub fn keep_in(&mut self, files: AccountFiles, account: &str) {
        if self.disk.as_ref().is_some_and(|(_, kept)| kept == account) {
            return;
        }
        self.kept.clear();
        self.disk = Some((files, account.to_string()));
    }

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
        self.save(token, place);
    }

    /// Where a conversation opens, given whether it has unread messages from others (Talk's `unreadMessages`); the
    /// place kept is taken, in memory and on disk, as leaving keeps it again.
    pub fn open(&mut self, token: &str, unread: bool) -> Opening {
        let kept = self.kept.remove(token).or_else(|| self.disk.as_ref().and_then(|(files, account)| files.reading_place(account, token)));
        if kept.is_some() {
            self.save(token, None);
        }
        match kept {
            _ if unread => Opening::Unread,
            Some(place) => Opening::Place(place),
            None => Opening::Newest,
        }
    }

    /// A conversation the account is no longer in.
    pub fn forget(&mut self, token: &str) {
        self.kept.remove(token);
        self.save(token, None);
    }

    /// Signed out: every place goes, and none is kept on disk until [`ReadingPlaces::keep_in`] again (the files on
    /// disk go with the account's cache).
    pub fn clear(&mut self) {
        self.kept.clear();
        self.disk = None;
    }

    fn save(&self, token: &str, place: Option<ReadingPlace>) {
        if let Some((files, account)) = &self.disk {
            if let Err(error) = files.save_reading_place(account, token, place) {
                log::warn!("a conversation's place was not kept: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn place(message_id: i64, offset: f64) -> ReadingPlace {
        ReadingPlace { message_id, offset }
    }

    fn message(id: i64, actor: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": actor, "actorDisplayName": actor,
            "timestamp": 1_765_990_000 + id, "messageType": "comment", "message": "Hello", "messageParameters": {}
        }))
        .unwrap()
    }


    fn on_disk() -> (std::path::PathBuf, crate::files::AccountFiles, String) {
        let root = std::env::temp_dir().join(format!("vox-core-places-{}", crate::new_reference_id()));
        let files = crate::files::AccountFiles::new(crate::files::Paths::under(&root));
        let account = crate::account::Account { server: "https://cloud.example.com/".into(), login_name: "alice".into(), user_id: "alice".into(), ..Default::default() };
        files.save_account(&account).unwrap();
        (root, files, account.key())
    }

    #[test]
    fn a_place_outlives_the_app() {
        let (root, files, key) = on_disk();
        let mut places = ReadingPlaces::default();
        places.keep_in(files.clone(), &key);
        places.leave("abc", Some(place(42, 50.0)));
        places.leave("def", Some(place(7, 0.0)));
        // A new start: the places come from the disk, with the same order of rules.
        let mut restarted = ReadingPlaces::default();
        restarted.keep_in(files.clone(), &key);
        assert_eq!(restarted.open("abc", false), Opening::Place(place(42, 50.0)));
        assert_eq!(restarted.open("def", true), Opening::Unread, "unread wins over a kept place");
        // Taken either way: a crash while it is open opens it at the newest.
        let mut again = ReadingPlaces::default();
        again.keep_in(files.clone(), &key);
        assert_eq!(again.open("abc", false), Opening::Newest);
        assert_eq!(again.open("def", false), Opening::Newest);
        // Left at the newest, or the conversation gone: nothing kept.
        again.leave("abc", Some(place(42, 50.0)));
        again.leave("abc", None);
        again.leave("def", Some(place(7, 0.0)));
        again.forget("def");
        assert_eq!(files.reading_place(&key, "abc"), None);
        assert_eq!(files.reading_place(&key, "def"), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn signing_out_forgets_the_places() {
        let (root, files, key) = on_disk();
        let mut places = ReadingPlaces::default();
        places.keep_in(files.clone(), &key);
        places.leave("abc", Some(place(42, 50.0)));
        // As the apps sign out: the places in memory, then the account's files.
        places.clear();
        files.forget_account(&[]).unwrap();
        places.leave("def", Some(place(7, 0.0)));
        assert_eq!(files.reading_place(&key, "def"), None, "nothing is written until the next account");
        let mut restarted = ReadingPlaces::default();
        restarted.keep_in(files.clone(), &key);
        assert_eq!(restarted.open("abc", false), Opening::Newest);
        // Another account's places are not this one's.
        places.keep_in(files, "bob@cloud.example.com");
        assert_eq!(places.open("def", false), Opening::Newest);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn unread_in_the_first_snapshot_wins_over_the_place() {
        // Left at 42 with everything read up to 50; Anna wrote 51 before the list's refresh knew it.
        let messages = [message(49, "anna"), message(50, "me"), message(51, "anna")];
        assert_eq!(settle(Opening::Place(place(42, 50.0)), 50, &crate::store::identities::Own::user("me"), &messages), Opening::Unread);
        // Nothing past the marker, or only one's own: the place stands.
        assert_eq!(settle(Opening::Place(place(42, 50.0)), 51, &crate::store::identities::Own::user("me"), &messages), Opening::Place(place(42, 50.0)));
        let own = [message(49, "anna"), message(51, "me")];
        assert_eq!(settle(Opening::Place(place(42, 50.0)), 50, &crate::store::identities::Own::user("me"), &own), Opening::Place(place(42, 50.0)));
    }

    #[test]
    fn a_system_message_past_the_marker_keeps_the_place() {
        // Talk does not count events (someone joined, a call ended) as unread, nor does the list.
        let mut joined = message(51, "anna");
        joined.message_type = talk_api::chat::MessageType::System;
        assert_eq!(settle(Opening::Place(place(42, 50.0)), 50, &crate::store::identities::Own::user("me"), [&joined]), Opening::Place(place(42, 50.0)));
    }

    #[test]
    fn the_snapshot_changes_no_other_opening() {
        let messages = [message(51, "anna")];
        assert_eq!(settle(Opening::Newest, 50, &crate::store::identities::Own::user("me"), &messages), Opening::Newest);
        assert_eq!(settle(Opening::Unread, 50, &crate::store::identities::Own::user("me"), &messages), Opening::Unread);
        assert_eq!(settle(Opening::Unread, 51, &crate::store::identities::Own::user("me"), &messages), Opening::Unread);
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
