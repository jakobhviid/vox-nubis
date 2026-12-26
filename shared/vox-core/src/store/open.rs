//! The open conversation as its views draw it (docs/store.md, 2.5, a timeline's view; stage 4a): the conversation as
//! the list works it out (and so its details), what the person may do there, the pinned message the bar shows, and
//! its participants where a view wants them (`store::participants`). One for every view of
//! the conversation (the main window's and the call's chat), worked out by the account's driver
//! (`AccountDriver::open_view`), so no view keeps a copy of its own (F6).
//!
//! **The pins** ([`OpenPins`]) are the store's while a view shows the conversation: the server's list, asked for once
//! the conversation says it has a pin the store does not know (`lastPinnedId`), and the chat's pin and unpin notices
//! followed as the timeline brings them, whose parent is the message as it is now (`pins::Pins::apply`). The pin the
//! account hid is the conversation's field (`hiddenPinnedId`), with a hide made here pending over it
//! (`Action::HidePin`), so a pin hidden on another device goes with the next list that says so.

use crate::allowed::Here;
use crate::pins::Pins;
use crate::rows::Item;
use std::collections::{BTreeMap, HashMap};
use talk_api::chat::Message;
use talk_api::conversations::Conversation;

/// What a view of an open conversation draws from the store.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenView {
    /// The conversation as the list shows it (`AccountList::worked_out`).
    pub conversation: Conversation,
    /// What the person may do there now.
    pub here: Here,
    /// The pinned message for the bar: the newest pin that holds, unless the account hid it; none before the pins are
    /// known.
    pub pin: Option<Message>,
    /// Its participants (`store::participants`); none while no view wants them.
    pub people: Option<crate::store::participants::OpenPeople>,
}

/// One open conversation's pins.
#[derive(Clone, Debug, Default)]
struct Held {
    /// The pins, once the server's list is in, or known to be none.
    pins: Option<Pins>,
    /// The newest pin or unpin notice the pins have followed.
    seen: i64,
    /// The server's list is asked for, and the notices newer than this are followed once it is in.
    asking: Option<i64>,
    /// The pin and unpin notices the timeline has brought, by id.
    notices: BTreeMap<i64, Message>,
}

/// The pins of the conversations open in a view ([module docs](self)).
#[derive(Clone, Debug, Default)]
pub struct OpenPins {
    by_token: HashMap<String, Held>,
}

/// Whether a message is a pin's or an unpin's notice.
fn is_notice(message: &Message) -> bool {
    matches!(message.system_message.as_str(), "message_pinned" | "message_unpinned")
}

impl OpenPins {
    /// The timeline of `token` holds `items`: its pin and unpin notices are kept, and those newer than the pins
    /// followed are applied. True when the pins changed.
    pub fn held(&mut self, token: &str, items: &[Item]) -> bool {
        let held = self.by_token.entry(token.to_string()).or_default();
        for message in crate::rows::held_messages(items).filter(|message| is_notice(message)) {
            held.notices.insert(message.id, message.clone());
        }
        held.follow()
    }

    /// What the conversation says of its pins, `last_pinned_id` (the newest pin, 0 for none): true when the server's
    /// list must be asked for, a pin the store has not heard of (made while no view showed it, or before the list).
    /// A list already asked for is not asked again until it is answered ([`OpenPins::listed`]).
    pub fn wants_list(&mut self, token: &str, last_pinned_id: i64) -> bool {
        let held = self.by_token.entry(token.to_string()).or_default();
        let known = held.pins.as_ref().is_some_and(|pins| last_pinned_id == 0 || pins.contains(last_pinned_id));
        if known || held.asking.is_some() {
            return false;
        }
        let newest = held.notices.keys().next_back().copied().unwrap_or(0).max(held.seen);
        if last_pinned_id == 0 {
            // None to ask for: the notices from now on bring the first.
            held.pins = Some(Pins::default());
            held.seen = newest;
            return false;
        }
        held.asking = Some(newest);
        true
    }

    /// The server's list asked for ([`OpenPins::wants_list`]): its pins, then the notices that came meanwhile; `None`
    /// when it was not answered, to ask again at the next change. True when the pins changed.
    pub fn listed(&mut self, token: &str, messages: Option<Vec<Message>>) -> bool {
        let Some(held) = self.by_token.get_mut(token) else { return false };
        let since = held.asking.take();
        let (Some(messages), Some(since)) = (messages, since) else { return false };
        held.pins = Some(Pins::new(messages));
        held.seen = since;
        held.follow();
        true
    }

    /// The pinned message for the bar: the newest pin that holds at `now`, unless it is `hidden` (the account's).
    pub fn banner(&self, token: &str, hidden: i64, now: i64) -> Option<&Message> {
        self.by_token.get(token)?.pins.as_ref()?.banner(hidden, now)
    }

    /// No view shows the conversation any more: its pins go, and are asked for again when one does.
    pub fn close(&mut self, token: &str) {
        self.by_token.remove(token);
    }
}

impl Held {
    /// Applies the notices newer than those followed, oldest first, once the pins are known.
    fn follow(&mut self) -> bool {
        let Some(pins) = self.pins.as_mut() else { return false };
        let mut changed = false;
        for (id, message) in self.notices.range(self.seen + 1..) {
            changed |= pins.apply(message);
            self.seen = *id;
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pinned(id: i64, pinned_at: Option<i64>) -> serde_json::Value {
        let mut message = serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": "alice", "timestamp": 1, "messageType": "comment",
            "message": format!("message {id}")
        });
        if let Some(pinned_at) = pinned_at {
            message["metaData"] = serde_json::json!({ "pinnedActorType": "users", "pinnedActorId": "alice", "pinnedAt": pinned_at });
        }
        message
    }

    fn message(id: i64) -> Message {
        serde_json::from_value(pinned(id, Some(id))).unwrap()
    }

    fn notice(id: i64, kind: &str, parent: serde_json::Value) -> Item {
        Item::Message(Box::new(
            serde_json::from_value(serde_json::json!({
                "id": id, "token": "t", "actorType": "users", "actorId": "alice", "timestamp": 1, "messageType": "system",
                "systemMessage": kind, "message": "{actor} pinned a message", "parent": parent
            }))
            .unwrap(),
        ))
    }

    #[test]
    fn a_pin_not_heard_of_asks_for_the_list_once_and_follows_the_notices_after_it() {
        let mut pins = OpenPins::default();
        assert!(pins.wants_list("t", 5), "the conversation has a pin the store does not know");
        assert!(!pins.wants_list("t", 5), "asked once until answered");
        assert_eq!(pins.banner("t", 0, 100), None, "nothing before the list");
        // A pin of message 7 arrives while the list is on its way: followed once it is in.
        pins.held("t", &[notice(20, "message_pinned", pinned(7, Some(50)))]);
        assert!(pins.listed("t", Some(vec![message(5)])));
        assert_eq!(pins.banner("t", 0, 100).map(|message| message.id), Some(7), "the newest pin");
        assert!(!pins.wants_list("t", 7), "known now");
        // Unpinned: back to the older pin.
        assert!(pins.held("t", &[notice(21, "message_unpinned", pinned(7, None))]));
        assert_eq!(pins.banner("t", 0, 100).map(|message| message.id), Some(5));
        assert!(!pins.held("t", &[notice(21, "message_unpinned", pinned(7, None))]), "a notice is followed once");
    }

    #[test]
    fn hidden_by_the_account_until_a_newer_pin_and_none_known_without_asking() {
        let mut pins = OpenPins::default();
        assert!(!pins.wants_list("t", 0), "no pin: nothing to ask");
        assert_eq!(pins.banner("t", 0, 100), None);
        pins.held("t", &[notice(30, "message_pinned", pinned(9, Some(60)))]);
        assert_eq!(pins.banner("t", 0, 100).map(|message| message.id), Some(9));
        assert_eq!(pins.banner("t", 9, 100), None, "hidden by the account");
        pins.held("t", &[notice(31, "message_pinned", pinned(11, Some(70)))]);
        assert_eq!(pins.banner("t", 9, 100).map(|message| message.id), Some(11), "a newer pin shows");
        pins.close("t");
        assert_eq!(pins.banner("t", 0, 100), None, "closed, forgotten");
        assert!(pins.wants_list("t", 11), "asked again when a view shows it");
        assert!(!pins.listed("t", None), "not answered");
        assert!(pins.wants_list("t", 11), "asked again at the next change");
    }
}
