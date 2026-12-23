//! A conversation's shared items as the apps show them: Talk's overview (`share/overview`) or one kind's pages
//! (`share`, [`talk_api::chat`]) made into sections of items an app can lay out without reading messages.
//!
//! **Sections** come in a fixed order, the one people look for things in: pictures and videos, files, voice
//! messages, audio, recordings, links, polls, places, Deck cards, and the rest. Pinned messages are left out (the
//! banner shows them), and so is any kind this version does not know. A section without items is dropped.
//!
//! **Items** are newest first. A message carrying several files gives an item for each; a deleted message gives
//! none. A link is the first `http` or `https` link in the message's text, with the text beside it; a poll is its id
//! and question; anything else (a place, a Deck card) is its name and, when it has one, its page.

use crate::links::links_in;
use std::collections::BTreeMap;
use talk_api::chat::{Message, SharedKind};
use talk_api::rich::{self, FileRef};
use crate::i18n::tr;

/// The sections' order ([module docs](self)).
pub const ORDER: [SharedKind; 10] = [
    SharedKind::Media,
    SharedKind::File,
    SharedKind::Voice,
    SharedKind::Audio,
    SharedKind::Recording,
    SharedKind::Link,
    SharedKind::Poll,
    SharedKind::Location,
    SharedKind::DeckCard,
    SharedKind::Other,
];

/// A section's heading.
pub fn title(kind: SharedKind) -> &'static str {
    match kind {
        // Translators: the headings of a conversation's shared items, in its details.
        SharedKind::Media => tr("Photos and Videos"),
        SharedKind::File => tr("Files"),
        SharedKind::Voice => tr("Voice Messages"),
        // Translators: the heading of a conversation's shared audio files, in its details.
        SharedKind::Audio => tr("Audio"),
        // Translators: the heading of a conversation's call recordings, in its details.
        SharedKind::Recording => tr("Recordings"),
        SharedKind::Link => tr("Links"),
        SharedKind::Poll => tr("Polls"),
        SharedKind::Location => tr("Locations"),
        // Translators: the heading of cards of Nextcloud Deck (its boards' tasks) shared in a conversation.
        SharedKind::DeckCard => tr("Deck Cards"),
        // Translators: the heading of shared items of no other kind, in a conversation's details.
        SharedKind::Other => tr("Other"),
        SharedKind::Pinned => tr("Pinned Messages"),
    }
}

/// The kind Talk names so, among those shown.
pub fn kind_named(name: &str) -> Option<SharedKind> {
    ORDER.into_iter().find(|kind| kind.as_str() == name)
}

/// One kind's items.
#[derive(Clone, Debug, PartialEq)]
pub struct Section {
    pub kind: SharedKind,
    pub items: Vec<Item>,
}

/// One shared item, with the message that shared it.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub message_id: i64,
    pub author: String,
    /// Seconds since the epoch.
    pub timestamp: i64,
    pub content: Content,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    File(FileRef),
    Link { url: String, text: String },
    Poll { id: i64, question: String },
    /// A place, a Deck card or anything else: its name, and its page when it has one.
    Object { name: String, link: Option<String> },
}

/// The overview's sections, in [`ORDER`], each newest first, the empty ones dropped.
pub fn sections(overview: &BTreeMap<String, Vec<Message>>) -> Vec<Section> {
    ORDER
        .into_iter()
        .filter_map(|kind| {
            let messages = overview.get(kind.as_str())?;
            let items = items(kind, messages);
            (!items.is_empty()).then_some(Section { kind, items })
        })
        .collect()
}

/// One kind's items from its messages, newest first ([module docs](self)).
pub fn items(kind: SharedKind, messages: &[Message]) -> Vec<Item> {
    let mut messages: Vec<&Message> = messages.iter().filter(|message| !message.is_deleted()).collect();
    messages.sort_by_key(|message| std::cmp::Reverse(message.id));
    messages.into_iter().flat_map(|message| contents(kind, message).into_iter().map(move |content| Item { message_id: message.id, author: message.actor_display_name.clone(), timestamp: message.timestamp, content })).collect()
}

fn contents(kind: SharedKind, message: &Message) -> Vec<Content> {
    match kind {
        SharedKind::Media | SharedKind::File | SharedKind::Voice | SharedKind::Audio | SharedKind::Recording => message.files().into_iter().map(Content::File).collect(),
        SharedKind::Link => {
            let text = rich::plain_text(&message.message, &message.message_parameters);
            links_in(&text).into_iter().next().map(|url| Content::Link { url, text: text.trim().to_string() }).into_iter().collect()
        }
        SharedKind::Poll => {
            let question = message.message_parameters.values().find(|parameter| parameter.kind == "talk-poll").map(|parameter| parameter.name.clone()).unwrap_or_default();
            message.poll_id().map(|id| Content::Poll { id, question }).into_iter().collect()
        }
        _ => {
            // Talk names a shared object `object`; a file or a mention is never the item.
            let object = message.message_parameters.get("object").or_else(|| message.message_parameters.values().find(|parameter| parameter.as_mention().is_none() && parameter.as_file().is_none()));
            object
                .map(|parameter| Content::Object {
                    name: if parameter.name.is_empty() { rich::plain_text(&message.message, &message.message_parameters) } else { parameter.name.clone() },
                    link: parameter.fields.get("link").and_then(|link| link.as_str()).map(str::to_string),
                })
                .into_iter()
                .collect()
        }
    }
}

/// The pictures among a section's items, with the index of the one at `item` (when it is a picture), for a viewer
/// that steps through them. `shows` says whether the platform can show a picture (one the server has a preview of,
/// or a HEIF picture it decodes itself).
pub fn pictures(items: &[Item], item: usize, shows: impl Fn(&FileRef) -> bool) -> (Vec<FileRef>, Option<usize>) {
    let mut set = Vec::new();
    let mut start = None;
    for (index, candidate) in items.iter().enumerate() {
        if let Content::File(file) = &candidate.content {
            if file.is_image() && shows(file) {
                if index == item {
                    start = Some(set.len());
                }
                set.push(file.clone());
            }
        }
    }
    (set, start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: i64, text: &str, parameters: serde_json::Value) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": "alice", "actorDisplayName": "Alice",
            "timestamp": 1_765_990_000 + id, "messageType": "comment", "message": text, "messageParameters": parameters
        }))
        .unwrap()
    }

    fn file(id: &str, name: &str, mimetype: &str) -> serde_json::Value {
        serde_json::json!({ "type": "file", "id": id, "name": name, "path": format!("Talk/{name}"), "mimetype": mimetype, "preview-available": "yes" })
    }

    #[test]
    fn sections_come_in_order_without_pinned_unknown_or_empty_kinds() {
        let mut overview = BTreeMap::new();
        overview.insert("link".to_string(), vec![message(3, "See https://example.org/a.", serde_json::json!([]))]);
        overview.insert("media".to_string(), vec![message(1, "{file}", serde_json::json!({ "file": file("10", "a.png", "image/png") }))]);
        overview.insert("pinned".to_string(), vec![message(2, "Pinned", serde_json::json!([]))]);
        overview.insert("future".to_string(), vec![message(4, "?", serde_json::json!([]))]);
        overview.insert("file".to_string(), Vec::new());
        let kinds: Vec<SharedKind> = sections(&overview).iter().map(|section| section.kind).collect();
        assert_eq!(kinds, vec![SharedKind::Media, SharedKind::Link]);
        assert_eq!(kind_named("deckcard"), Some(SharedKind::DeckCard));
        assert_eq!(kind_named("pinned"), None);
    }

    #[test]
    fn items_are_newest_first_one_per_file_and_never_deleted() {
        let two = message(5, "{file0} {file1}", serde_json::json!({ "file0": file("1", "a.png", "image/png"), "file1": file("2", "b.pdf", "application/pdf") }));
        let one = message(7, "{file}", serde_json::json!({ "file": file("3", "c.png", "image/png") }));
        let mut deleted = message(9, "Message deleted", serde_json::json!([]));
        deleted.message_type = talk_api::chat::MessageType::CommentDeleted;
        let list = items(SharedKind::Media, &[two, one, deleted]);
        let names: Vec<String> = list.iter().map(|item| match &item.content { Content::File(file) => file.name.clone(), other => panic!("{other:?}") }).collect();
        assert_eq!(names, vec!["c.png", "a.png", "b.pdf"]);
        assert_eq!((list[0].message_id, list[0].author.as_str()), (7, "Alice"));
        let previewed = |file: &FileRef| file.preview_available;
        let (set, start) = pictures(&list, 1, previewed);
        assert_eq!((set.len(), start), (2, Some(1)));
        assert_eq!(pictures(&list, 2, previewed).1, None, "a PDF is not among the pictures");
        assert_eq!(pictures(&list, 1, |_| false), (Vec::new(), None), "nor a picture the platform cannot show");
    }

    #[test]
    fn links_polls_and_objects_are_read_from_their_messages() {
        let link = message(1, "Read **this**: https://example.org/page.", serde_json::json!([]));
        assert_eq!(items(SharedKind::Link, &[link])[0].content, Content::Link { url: "https://example.org/page".into(), text: "Read **this**: https://example.org/page.".into() });
        let poll = message(2, "{object}", serde_json::json!({ "object": { "type": "talk-poll", "id": "12", "name": "Lunch?" } }));
        assert_eq!(items(SharedKind::Poll, &[poll])[0].content, Content::Poll { id: 12, question: "Lunch?".into() });
        let place = message(3, "{object}", serde_json::json!({ "actor": { "type": "user", "id": "alice", "name": "Alice" }, "object": { "type": "geo-location", "id": "geo:55.4,10.4", "name": "Odense" } }));
        assert_eq!(items(SharedKind::Location, &[place])[0].content, Content::Object { name: "Odense".into(), link: None });
        let card = message(4, "{object}", serde_json::json!({ "object": { "type": "deck-card", "id": "5", "name": "Plan", "link": "https://cloud.example/deck/5" } }));
        assert_eq!(items(SharedKind::DeckCard, &[card])[0].content, Content::Object { name: "Plan".into(), link: Some("https://cloud.example/deck/5".into()) });
        let no_link = message(5, "No link here", serde_json::json!([]));
        assert!(items(SharedKind::Link, &[no_link]).is_empty());
    }
}
