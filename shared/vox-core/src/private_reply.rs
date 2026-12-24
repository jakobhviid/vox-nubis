//! Reply Privately (capability `private-reply`): an answer to someone's message in a group conversation, written in
//! the one-to-one with them, as Talk's own clients offer it. Where it is offered is `allowed::Here::message`
//! (`MessageActions::reply_privately`).
//!
//! **How it goes:** the app opens the one-to-one with the author, or makes it (`driver::Driver::one_to_one`: the
//! server answers the one there is), and starts a reply there that names the group conversation
//! (`composer::Context::start_private_reply`). The reply is sent with `replyTo` the message's id and `replyToToken` the
//! group's token (`talk_api::chat::SendMessage::reply_to_token`); the server keeps a hidden copy of the message in the
//! one-to-one as the reply's parent, so both people see the quote there, and the copy carries where it came from
//! (`talk_api::chat::Message::private_origin`). The quote names the group ([`quote_author`]), and choosing it opens the
//! group at the message ([`quoted_place`]).

use talk_api::chat::{Message, Parent, PrivateOrigin};

use crate::i18n::{fill, tr};

/// A private reply about to be started.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivateReply {
    /// The author's user id: the one-to-one is with them.
    pub author: String,
    /// The message answered, in the group conversation.
    pub message_id: i64,
    /// The group conversation's token.
    pub from: String,
    /// The reply bar's name for the message ("Ben: the text"; `drafts::reply_label`).
    pub label: String,
}

impl PrivateReply {
    /// A private reply to `message`, which `allowed` offers it on (another user's message in a group).
    pub fn of(message: &Message) -> Self {
        let text = talk_api::rich::plain_text(&message.message, &message.message_parameters);
        PrivateReply {
            author: message.actor_id.clone(),
            message_id: message.id,
            from: message.token.clone(),
            label: crate::drafts::reply_label(&crate::rows::author_name(message), &text),
        }
    }
}

/// The quote's author line: on a private reply's quote, the author and the group the message was written in ("Ben in
/// Plans"); else the author alone.
pub fn quote_author(parent: &Message) -> String {
    let author = crate::rows::author_name(parent);
    match parent.private_origin() {
        Some(origin) if !origin.conversation_name.is_empty() => {
            // Translators: over the quote of a private reply, in the one-to-one: {name} wrote the message quoted in the
            // group conversation {conversation}.
            fill(tr("{name} in {conversation}"), &[("name", &author), ("conversation", &origin.conversation_name)])
        }
        _ => author,
    }
}

/// Where choosing a reply's quote goes, when it is not in this conversation: a private reply's quote is a copy of a
/// message in the group conversation, opened there at the message.
pub fn quoted_place(parent: &Parent) -> Option<PrivateOrigin> {
    match parent {
        Parent::Message(parent) => parent.private_origin(),
        Parent::Deleted { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(value: serde_json::Value) -> Message {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn a_private_reply_names_the_message_and_its_group() {
        let original = message(serde_json::json!({ "id": 7143, "token": "group", "actorType": "users", "actorId": "ben",
            "actorDisplayName": "Ben", "timestamp": 1, "messageType": "comment", "message": "Lunch at   noon?" }));
        let reply = PrivateReply::of(&original);
        assert_eq!(reply, PrivateReply { author: "ben".into(), message_id: 7143, from: "group".into(), label: "Ben: Lunch at noon?".into() });
    }

    #[test]
    fn a_private_replys_quote_names_the_group_and_opens_there() {
        let copy = message(serde_json::json!({ "id": 7145, "token": "group", "actorType": "users", "actorId": "ben",
            "actorDisplayName": "Ben", "timestamp": 1, "messageType": "comment", "message": "Lunch?",
            "metaData": { "replyToMessageId": 7143, "replyToConversationToken": "group", "replyToConversationName": "Plans" } }));
        assert_eq!(quote_author(&copy), "Ben in Plans");
        let place = quoted_place(&Parent::Message(Box::new(copy))).unwrap();
        assert_eq!((place.token.as_str(), place.message_id), ("group", 7143));
        let plain = message(serde_json::json!({ "id": 9, "token": "t", "actorType": "users", "actorId": "ben",
            "actorDisplayName": "Ben", "timestamp": 1, "messageType": "comment", "message": "Hi" }));
        assert_eq!(quote_author(&plain), "Ben");
        assert!(quoted_place(&Parent::Message(Box::new(plain))).is_none(), "an ordinary quote is in this conversation");
        assert!(quoted_place(&Parent::Deleted { id: 3, deleted: true }).is_none());
    }
}
