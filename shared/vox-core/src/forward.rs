//! Forwarding a message to another conversation (SPEC.md, "Forwarding"). Talk has no forwarding of its own: a
//! message's files are shared into the other conversation from the account's files, and its text is posted there,
//! quoted under "Forwarded from Name:". The same rules serve the message menu's Forward… and a drag onto a
//! conversation's row.

use talk_api::chat::Message;
use talk_api::conversations::{Conversation, ConversationType};
use talk_api::rich::{FileRef, Segment};
use crate::i18n::{fill, tr};

/// What forwarding a message posts: its files, each shared on its own, and its text (without the files' names, which
/// stand in for them in the text), if it has any.
#[derive(Clone, Debug, PartialEq)]
pub struct Forwarded {
    pub files: Vec<FileRef>,
    pub text: Option<String>,
}

impl Forwarded {
    pub fn of(message: &Message) -> Self {
        let text: String = message
            .segments()
            .into_iter()
            .map(|segment| match segment {
                Segment::Text(text) => text,
                Segment::Mention(mention) => format!("@{}", mention.name),
                Segment::File(_) => String::new(),
                Segment::Object(object) => object.name,
            })
            .collect();
        let text = text.trim().to_string();
        Self { files: message.files(), text: (!text.is_empty()).then_some(text) }
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.text.is_none()
    }
}

/// The message posted for forwarded text: who wrote it, then the text as a Markdown quote.
pub fn forwarded_text(author: &str, text: &str) -> String {
    // Translators: a guest's name where a guest left none, in a forwarded message.
    let author = if author.is_empty() { tr("Guest") } else { author };
    let quoted = text.lines().map(|line| if line.is_empty() { ">".to_string() } else { format!("> {line}") }).collect::<Vec<_>>().join("\n");
    // Translators: the line before a forwarded message, which is sent as the person's own message. {author} wrote it.
    format!("{}\n{quoted}", fill(tr("Forwarded from {author}:"), &[("author", &author)]))
}

/// The conversations a message can be forwarded to, as the chooser lists them: those the account can write in, other
/// than the one it comes from. With nothing typed, favourites first, then by latest activity, archived ones after the
/// rest; with `filter`, those that match it ranked as Go To ranks them (`quickpick`), with what Go To learned on this
/// device (`learned`, under `account`'s ids), so the same text finds the same conversations in both.
pub fn targets<'a>(conversations: impl IntoIterator<Item = &'a Conversation>, from: &str, filter: &str, learned: &quickpick::Store, account: &str) -> Vec<&'a Conversation> {
    let mut targets: Vec<&Conversation> = conversations
        .into_iter()
        .filter(|conversation| conversation.token != from && conversation.can_chat() && conversation.kind != ConversationType::Changelog)
        .collect();
    let query = quickpick::Query::parse(filter);
    if query.pattern.is_empty() {
        targets.sort_by(|left, right| {
            left.is_archived
                .cmp(&right.is_archived)
                .then(right.is_favorite.cmp(&left.is_favorite))
                .then(right.last_activity.cmp(&left.last_activity))
        });
        return targets;
    }
    let query = quickpick::Query { commands_only: false, ..query };
    let candidates: Vec<quickpick::Candidate> = targets.iter().map(|conversation| quickpick::Candidate::new(crate::palette::sources::conversation_entry(account, conversation, &[]))).collect();
    let by_id: std::collections::HashMap<String, &Conversation> = targets.iter().map(|conversation| (crate::palette::conversation_id(account, &conversation.token), *conversation)).collect();
    quickpick::Ranker::new(learned, std::time::SystemTime::now()).rank(&query, &candidates).iter().filter_map(|hit| by_id.get(hit.id()).copied()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conversation(token: &str, name: &str, activity: i64, favorite: bool, archived: bool, permissions: u32) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": name, "participantType": 3, "lastActivity": activity,
            "isFavorite": favorite, "isArchived": archived, "permissions": permissions
        }))
        .unwrap()
    }

    #[test]
    fn forwarded_text_is_quoted_under_its_author() {
        assert_eq!(forwarded_text("Alice", "one\n\ntwo"), "Forwarded from Alice:\n> one\n>\n> two");
        assert_eq!(forwarded_text("", "hi"), "Forwarded from Guest:\n> hi");
    }

    #[test]
    fn a_file_message_forwards_its_file_and_its_caption() {
        let message: Message = serde_json::from_value(serde_json::json!({
            "id": 7, "token": "t", "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob", "timestamp": 1,
            "messageType": "comment", "message": "{file} the notes for {mention-user1}",
            "messageParameters": {
                "file": {"type": "file", "id": "42", "name": "notes.pdf", "path": "Talk/notes.pdf", "mimetype": "application/pdf"},
                "mention-user1": {"type": "user", "id": "carol", "name": "Carol"}
            }
        }))
        .unwrap();
        let forwarded = Forwarded::of(&message);
        assert_eq!(forwarded.files.iter().map(|file| file.path.as_str()).collect::<Vec<_>>(), vec!["Talk/notes.pdf"]);
        assert_eq!(forwarded.text.as_deref(), Some("the notes for @Carol"));
        let mut only_file = message.clone();
        only_file.message = "{file}".into();
        assert_eq!(Forwarded::of(&only_file).text, None);
        assert!(!Forwarded::of(&only_file).is_empty());
    }

    #[test]
    fn targets_are_where_one_can_write_other_than_the_source() {
        let chat = talk_api::conversations::permissions::CHAT;
        let list = [
            conversation("here", "Here", 50, false, false, chat),
            conversation("old", "Old team", 10, false, false, chat),
            conversation("new", "New team", 40, false, false, chat),
            conversation("star", "Starred", 5, true, false, chat),
            conversation("quiet", "Read only", 60, false, false, 0),
            conversation("attic", "Archived team", 70, false, true, chat),
        ];
        let tokens = |found: Vec<&Conversation>| found.into_iter().map(|conversation| conversation.token.clone()).collect::<Vec<_>>();
        let mut learned = quickpick::Store::new();
        assert_eq!(tokens(targets(&list, "here", "", &learned, "me")), vec!["star", "new", "old", "attic"]);
        assert_eq!(tokens(targets(&list, "here", " TEAM ", &learned, "me")), vec!["new", "old", "attic"], "the archived a tier lower");
        learned.used(&crate::palette::conversation_id("me", "old"), std::time::SystemTime::now());
        assert_eq!(tokens(targets(&list, "here", "team", &learned, "me")), vec!["old", "new", "attic"], "what Go To learned orders a tier");
        assert_eq!(tokens(targets(&list, "here", "st", &learned, "me")), vec!["star"]);
    }
}
