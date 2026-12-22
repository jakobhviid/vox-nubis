//! Pinned messages as the apps show them: the list, newest pin first, and the banner over the timeline.
//!
//! The list starts from the server's (`Client::pinned_messages`) and follows `message_pinned` and `message_unpinned`
//! as they arrive, whose parent is the message as it is now ([`Pins::apply`]). A pin with an end (`pinnedUntil`) stops
//! showing then, whether or not the server has caught up. The banner is the newest pin that holds, unless the account
//! hid it (`hiddenPinnedId`): a hidden pin stays hidden until a newer one comes.

use talk_api::chat::{Change, Message};

#[derive(Clone, Debug, Default)]
pub struct Pins {
    /// Newest pin first.
    messages: Vec<Message>,
}

impl Pins {
    /// From the server's list.
    pub fn new(messages: Vec<Message>) -> Self {
        let mut pins = Pins { messages: messages.into_iter().filter(|message| message.pin().is_some()).collect() };
        pins.sort();
        pins
    }

    /// Follows a message from the chat: a pin or an unpin replaces or drops its message, and any other change to a
    /// pinned message (an edit, a reaction) keeps it current. Answers whether the list changed.
    pub fn apply(&mut self, message: &Message) -> bool {
        let Some(Change::Replace(parent)) = message.change() else { return false };
        let position = self.messages.iter().position(|pinned| pinned.id == parent.id);
        match (parent.pin().is_some(), position) {
            (true, Some(position)) => self.messages[position] = parent.clone(),
            (true, None) => self.messages.push(parent.clone()),
            (false, Some(position)) => {
                self.messages.remove(position);
            }
            (false, None) => return false,
        }
        self.sort();
        true
    }

    fn sort(&mut self) {
        self.messages.sort_by_key(|message| std::cmp::Reverse((message.pin().map(|pin| pin.pinned_at).unwrap_or(0), message.id)));
    }

    /// Whether the message is among the pins (held or ended).
    pub fn contains(&self, message_id: i64) -> bool {
        self.messages.iter().any(|message| message.id == message_id)
    }

    /// The pins that hold at `now`, newest first.
    pub fn list(&self, now: i64) -> Vec<&Message> {
        self.messages.iter().filter(|message| message.pin().is_some_and(|pin| pin.holds_at(now))).collect()
    }

    /// The message for the banner: the newest pin that holds, unless it is the one the account hid.
    pub fn banner(&self, hidden_pinned_id: i64, now: i64) -> Option<&Message> {
        self.list(now).into_iter().next().filter(|message| message.id != hidden_pinned_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: i64, pinned_at: Option<i64>, until: Option<i64>) -> serde_json::Value {
        let mut message = serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": "alice", "timestamp": 1, "messageType": "comment",
            "message": format!("message {id}")
        });
        if let Some(pinned_at) = pinned_at {
            message["metaData"] = serde_json::json!({ "pinnedActorType": "users", "pinnedActorId": "alice", "pinnedAt": pinned_at, "pinnedUntil": until });
        }
        message
    }

    fn system(id: i64, kind: &str, parent: serde_json::Value) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": "alice", "timestamp": 1, "messageType": "system",
            "systemMessage": kind, "message": "{actor} pinned a message", "parent": parent
        }))
        .unwrap()
    }

    #[test]
    fn pins_follow_the_chat_newest_first() {
        let mut pins = Pins::new(vec![serde_json::from_value(message(10, Some(100), None)).unwrap()]);
        assert!(pins.apply(&system(20, "message_pinned", message(11, Some(200), None))));
        let ids: Vec<i64> = pins.list(300).iter().map(|message| message.id).collect();
        assert_eq!(ids, vec![11, 10]);
        assert!(pins.contains(11));
        assert!(pins.apply(&system(21, "message_unpinned", message(11, None, None))));
        assert_eq!(pins.list(300).len(), 1);
        assert!(!pins.contains(11));
        // An unpin of a message not pinned here changes nothing.
        assert!(!pins.apply(&system(22, "message_unpinned", message(99, None, None))));
    }

    #[test]
    fn the_banner_skips_ended_pins_and_respects_hiding() {
        let pins = Pins::new(vec![
            serde_json::from_value(message(10, Some(100), None)).unwrap(),
            serde_json::from_value(message(11, Some(200), Some(500))).unwrap(),
        ]);
        assert_eq!(pins.banner(0, 400).map(|message| message.id), Some(11));
        assert_eq!(pins.banner(0, 500).map(|message| message.id), Some(10), "the timed pin ended");
        assert!(pins.banner(11, 400).is_none(), "the newest pin is hidden");
    }
}
