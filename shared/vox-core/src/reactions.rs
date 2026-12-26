//! Who reacted to a message: Talk's reactions endpoint asked when someone wants to know (a chip's tooltip, its long
//! press), and kept until the message's reactions change, so hovering again asks nothing.
//!
//! A message in the timeline carries its reactions only as counts and one's own ([`Message::reactions`],
//! [`Message::reactions_self`]); the names come from [`talk_api::Client::reactions`].

use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use talk_api::chat::Message;
use talk_api::reactions::{Reactions, Reactor};
use crate::i18n::{fill, tr, tr_n};

/// The most names a line gives before "and N others".
pub const MOST_NAMES: usize = 10;

/// Who reacted, by message, as fetched for the reactions the message had then.
#[derive(Debug, Default)]
pub struct WhoReacted {
    known: HashMap<i64, (u64, Reactions)>,
}

impl WhoReacted {
    pub fn new() -> Self {
        Self::default()
    }

    /// Who reacted to `message`, if fetched since its reactions last changed.
    pub fn get(&self, message: &Message) -> Option<&Reactions> {
        self.known.get(&message.id).filter(|(seen, _)| *seen == fingerprint(message)).map(|(_, reactions)| reactions)
    }

    /// Keeps what the server answered for `message` as it was when it was asked. An answer for reactions that
    /// changed meanwhile is kept under the old ones, so it is asked again.
    pub fn insert(&mut self, message: &Message, reactions: Reactions) {
        self.known.insert(message.id, (fingerprint(message), reactions));
    }
}

/// A message's reactions as they are: changes when anyone reacts or takes a reaction back, also where the counts come
/// back the same ([`Message::reactions_seen`]).
pub fn fingerprint(message: &Message) -> u64 {
    let mut hasher = DefaultHasher::new();
    message.reactions.hash(&mut hasher);
    message.reactions_self.hash(&mut hasher);
    message.reactions_seen.hash(&mut hasher);
    hasher.finish()
}

/// Who reacted with one emoji, as a line: "You, Bob and Carol", oldest reaction first with oneself first of all,
/// at most [`MOST_NAMES`] names and then "and 4 others". `own_user` is the account's user id.
pub fn names(reactors: &[Reactor], own: &crate::store::identities::Own) -> String {
    let mut ordered: Vec<&Reactor> = reactors.iter().collect();
    ordered.sort_by_key(|reactor| (!is_own(reactor, own), reactor.timestamp));
    let mut shown: Vec<String> = ordered
        .iter()
        .take(MOST_NAMES)
        // Translators: oneself, among the names of who reacted to a message with an emoji ("You, Bob and Carol").
        .map(|reactor| if is_own(reactor, own) { tr("You").to_string() } else { display_name(reactor) })
        .collect();
    let others = ordered.len().saturating_sub(MOST_NAMES);
    if others > 0 {
        // Translators: who reacted to a message with an emoji, when there are more than a few: "Bob, Carol and 4
        // others". {names} is the first names, apart by commas.
        return fill(tr_n("{names} and {count} other", "{names} and {count} others", others as u64), &[("names", &shown.join(", ")), ("count", &others)]);
    }
    match shown.len() {
        0 => String::new(),
        1 => shown.remove(0),
        _ => {
            let last = shown.pop().expect("two or more");
            // Translators: who reacted to a message with an emoji: "You, Bob and Carol". {names} is the first names,
            // apart by commas, and {last} the last.
            fill(tr("{names} and {last}"), &[("names", &shown.join(", ")), ("last", &last)])
        }
    }
}

fn is_own(reactor: &Reactor, own: &crate::store::identities::Own) -> bool {
    own.is(&reactor.actor_type, &reactor.actor_id)
}

/// The reactor's name; a guest without one is "Guest", as the timeline names them.
fn display_name(reactor: &Reactor) -> String {
    match reactor.actor_display_name.trim() {
        // Translators: a guest's name where a guest left none.
        "" if reactor.actor_type == "guests" || reactor.actor_type == "emails" => tr("Guest").to_string(),
        "" => reactor.actor_id.clone(),
        name => name.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reactor(kind: &str, id: &str, name: &str, timestamp: i64) -> Reactor {
        Reactor { actor_type: kind.into(), actor_id: id.into(), actor_display_name: name.into(), timestamp }
    }

    fn message(reactions: &[(&str, u32)], own: &[&str]) -> Message {
        let mut message: Message = serde_json::from_value(serde_json::json!({
            "id": 7, "token": "abc", "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob",
            "timestamp": 1, "message": "Hi", "messageType": "comment", "systemMessage": ""
        }))
        .unwrap();
        message.reactions = reactions.iter().map(|(emoji, count)| (emoji.to_string(), *count)).collect();
        message.reactions_self = own.iter().map(|emoji| emoji.to_string()).collect();
        message
    }

    #[test]
    fn names_put_oneself_first_then_by_time() {
        let reactors = [reactor("users", "carol", "Carol", 5), reactor("users", "alice", "Alice", 9), reactor("users", "bob", "Bob", 2)];
        assert_eq!(names(&reactors, &crate::store::identities::Own::user("alice")), "You, Bob and Carol");
        assert_eq!(names(&reactors, &crate::store::identities::Own::user("dave")), "Bob, Carol and Alice");
        assert_eq!(names(&reactors[..1], &crate::store::identities::Own::user("alice")), "Carol");
        assert_eq!(names(&reactors[1..2], &crate::store::identities::Own::user("alice")), "You");
        assert_eq!(names(&[], &crate::store::identities::Own::user("alice")), "");
    }

    #[test]
    fn names_stop_at_ten_and_count_the_rest() {
        let many: Vec<Reactor> = (0..12).map(|n| reactor("users", &format!("peer{n:02}"), &format!("Peer {n:02}"), n)).collect();
        assert_eq!(names(&many, &crate::store::identities::Own::user("alice")), "Peer 00, Peer 01, Peer 02, Peer 03, Peer 04, Peer 05, Peer 06, Peer 07, Peer 08, Peer 09 and 2 others");
        assert!(names(&many[..11], &crate::store::identities::Own::user("alice")).ends_with("Peer 09 and 1 other"));
    }

    #[test]
    fn a_guest_without_a_name_is_a_guest() {
        assert_eq!(names(&[reactor("guests", "a1b2", "", 1)], &crate::store::identities::Own::user("alice")), "Guest");
        assert_eq!(names(&[reactor("users", "zed", "", 1)], &crate::store::identities::Own::user("alice")), "zed");
    }

    #[test]
    fn who_reacted_is_kept_until_the_reactions_change() {
        let mut who = WhoReacted::new();
        let before = message(&[("👍", 1)], &[]);
        assert!(who.get(&before).is_none(), "asked when needed");
        let answer = Reactions([("👍".to_string(), vec![reactor("users", "bob", "Bob", 1)])].into_iter().collect());
        who.insert(&before, answer.clone());
        assert_eq!(who.get(&before), Some(&answer), "hovering again asks nothing");
        let more = message(&[("👍", 2)], &[]);
        assert!(who.get(&more).is_none(), "someone else reacted");
        let mine = message(&[("👍", 1)], &["👍"]);
        assert!(who.get(&mine).is_none(), "one's own reaction changed it too");
        assert_eq!(who.get(&before), Some(&answer), "the same reactions again");
    }
}
