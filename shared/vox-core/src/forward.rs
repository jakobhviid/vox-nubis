//! Forwarding a message to another conversation (SPEC.md, "Forwarding"). Talk has no forwarding of its own: a
//! message's files are shared into the other conversation from the account's files, and its text is posted there,
//! quoted under "Forwarded from Name:". The same rules serve the message menu's Forward… and a drag onto a
//! conversation's row.
//!
//! **A note** written with it (the Mac's Forward… sheet) goes first, as the person's own message, then the files,
//! then the quoted text, so the conversation reads the note and then what it is about. Forwarding to several
//! conversations is forwarding to each in turn ([`send_each`], both apps' Forward…); one that fails does not stop the
//! rest ([`said`] puts the outcome in words, [`said_together`] in one text for a toast).

use talk_api::IntentTicket;
use talk_api::chat::{Message, SendMessage};
use talk_api::conversations::{Conversation, ConversationType};
use talk_api::files::AttachmentMeta;
use talk_api::rich::{FileRef, Segment};
use talk_api::Client;
use crate::i18n::{fill, tr, tr_n};

/// What forwarding a message posts: its files, each shared on its own, and its text (without the files' names, which
/// stand in for them in the text), if it has any. A file its owner did not let be shared on ([`FileRef::can_share`])
/// is `withheld`: not sent, and said so ([`Forwarded::withheld_words`]), rather than refused by the server in words
/// that blame the conversation.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forwarded {
    pub files: Vec<FileRef>,
    pub text: Option<String>,
    pub withheld: Vec<FileRef>,
}

impl Forwarded {
    /// Files alone (one dragged from its card), those that may not be shared on withheld.
    pub fn files(files: impl IntoIterator<Item = FileRef>) -> Self {
        let (files, withheld) = files.into_iter().partition(FileRef::can_share);
        Self { files, text: None, withheld }
    }

    /// Text alone (a message dragged by its bubble).
    pub fn text(text: String) -> Self {
        Self { text: Some(text), ..Self::default() }
    }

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
        Self { text: (!text.is_empty()).then_some(text), ..Self::files(message.files()) }
    }

    /// Whether nothing would be sent: no file that may be shared and no text.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.text.is_none()
    }

    /// Whether the message menu offers Forward: when something would be sent, or a withheld file would be said so.
    pub fn offered(&self) -> bool {
        !self.is_empty() || !self.withheld.is_empty()
    }

    /// The words for the files left out: "notes.pdf was not shared: its owner does not let it be shared." None when
    /// none was.
    pub fn withheld_words(&self) -> Option<String> {
        match self.withheld.as_slice() {
            [] => None,
            // Translators: said after forwarding, for a file whose owner shared it without letting others share it on.
            [file] => Some(fill(tr("{file} was not shared: its owner does not let it be shared."), &[("file", &file.name)])),
            many => Some(fill(
                // Translators: said after forwarding, for files whose owners shared them without letting others share
                // them on.
                tr_n(
                    "{count} file was not shared: its owner does not let it be shared.",
                    "{count} files were not shared: their owners do not let them be shared.",
                    many.len() as u64,
                ),
                &[("count", &many.len())],
            )),
        }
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

/// Posts what is forwarded into the conversation `target`: the note first, if there is one, then each file, then the
/// text quoted under `author` ([module docs](self)). The first request that fails is the error; what was posted
/// before it stays.
pub async fn send(client: &Client, target: &str, author: &str, forwarded: &Forwarded, note: Option<&str>) -> talk_api::Result<()> {
    if let Some(note) = note.map(str::trim).filter(|note| !note.is_empty()) {
        let message = SendMessage { message: note.to_string(), reference_id: Some(crate::new_reference_id()), ..Default::default() };
        client.send_message(&IntentTicket::person(), target, &message).await?;
    }
    for file in &forwarded.files {
        client.share_existing_file(&IntentTicket::person(), target, &file.path, &AttachmentMeta { reference_id: crate::new_reference_id(), ..Default::default() }).await?;
    }
    if let Some(text) = &forwarded.text {
        let message = SendMessage { message: forwarded_text(author, text), reference_id: Some(crate::new_reference_id()), ..Default::default() };
        client.send_message(&IntentTicket::person(), target, &message).await?;
    }
    Ok(())
}

/// Forwards to each of `targets` (token and name) in turn ([`send`], with the same note), one that fails not stopping
/// the rest: the names of those it reached, and each failure with its name, in the order given.
pub async fn send_each(client: &Client, targets: &[(String, String)], author: &str, forwarded: &Forwarded, note: Option<&str>) -> (Vec<String>, Vec<(String, talk_api::Error)>) {
    let mut reached = Vec::new();
    let mut failures = Vec::new();
    for (token, name) in targets {
        match send(client, token, author, forwarded, note).await {
            Ok(()) => reached.push(name.clone()),
            Err(error) => failures.push((name.clone(), error)),
        }
    }
    (reached, failures)
}

/// The words after forwarding to one conversation, named `name`: "Shared notes.pdf in Design" for a lone file, else
/// "Forwarded to Design".
pub fn done(forwarded: &Forwarded, name: &str) -> String {
    match (forwarded.files.as_slice(), &forwarded.text) {
        // Translators: toasts after forwarding: {file} is a file's name, {name} the conversation's.
        ([file], None) => fill(tr("Shared {file} in {name}"), &[("file", &file.name), ("name", &name)]),
        _ => fill(tr("Forwarded to {name}"), &[("name", &name)]),
    }
}

/// The words when forwarding to the conversation `name` failed: "Cannot forward to Design: the server cannot be
/// reached."
pub fn failed(forwarded: &Forwarded, name: &str, error: &talk_api::Error) -> String {
    let failed = match (forwarded.files.as_slice(), &forwarded.text) {
        ([file], None) => fill(tr("Cannot share {file} in {name}"), &[("file", &file.name), ("name", &name)]),
        _ => fill(tr("Cannot forward to {name}"), &[("name", &name)]),
    };
    fill(tr("{failed}: {why}."), &[("failed", &failed), ("why", &crate::failure::why(crate::failure::Action::Send, error))])
}

/// What forwarding to several conversations says: those it reached, in one sentence ([`done`] for one, "Forwarded
/// to 2 conversations" for more; none when it reached none), and each failure ([`failed`]), then the files withheld
/// ([`Forwarded::withheld_words`]).
pub fn said(forwarded: &Forwarded, reached: &[String], failures: &[(String, talk_api::Error)]) -> (Option<String>, Vec<String>) {
    let reached_words = match reached {
        [] => None,
        [name] => Some(done(forwarded, name)),
        many => {
            // Translators: said after forwarding a message to several conversations at once.
            Some(fill(tr_n("Forwarded to {count} conversation", "Forwarded to {count} conversations", many.len() as u64), &[("count", &many.len())]))
        }
    };
    let mut problems: Vec<String> = failures.iter().map(|(name, error)| failed(forwarded, name, error)).collect();
    problems.extend(forwarded.withheld_words());
    (reached_words, problems)
}

/// [`said`] as one text, for a toast: what was reached, then each failure ("Forwarded to 2 conversations. Cannot
/// forward to Design: the server cannot be reached.").
pub fn said_together(forwarded: &Forwarded, reached: &[String], failures: &[(String, talk_api::Error)]) -> String {
    let (reached, failures) = said(forwarded, reached, failures);
    let failures = failures.join(" ");
    match reached {
        Some(reached) if failures.is_empty() => reached,
        // Translators: a toast after forwarding to several conversations, some of them failing: {done} says where it
        // went ("Forwarded to 2 conversations"), {failures} the sentences saying where it did not.
        Some(reached) => fill(tr("{done}. {failures}"), &[("done", &reached), ("failures", &failures)]),
        None => failures,
    }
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
    fn the_outcome_names_what_was_reached_and_each_failure() {
        let text = Forwarded::text("hi".into());
        let file = FileRef { id: "42".into(), name: "notes.pdf".into(), path: "Talk/notes.pdf".into(), ..FileRef::default() };
        let lone_file = Forwarded::files([file]);
        assert_eq!(said(&text, &["Design".into()], &[]), (Some("Forwarded to Design".into()), Vec::new()));
        assert_eq!(said(&lone_file, &["Design".into()], &[]).0.as_deref(), Some("Shared notes.pdf in Design"));
        assert_eq!(said(&text, &["A".into(), "B".into()], &[]).0.as_deref(), Some("Forwarded to 2 conversations"));
        let gone = talk_api::Error::Status { what: "a message", status: 404, message: None };
        let (reached, failures) = said(&lone_file, &[], &[("Design".into(), gone)]);
        assert_eq!(reached, None);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].starts_with("Cannot share notes.pdf in Design: "), "{failures:?}");
        let gone = || talk_api::Error::Status { what: "a message", status: 404, message: None };
        assert_eq!(said_together(&text, &["A".into(), "B".into()], &[]), "Forwarded to 2 conversations");
        let mixed = said_together(&text, &["A".into(), "B".into()], &[("Design".into(), gone())]);
        assert!(mixed.starts_with("Forwarded to 2 conversations. Cannot forward to Design: ") && mixed.ends_with('.'), "{mixed}");
        let none = said_together(&text, &[], &[("A".into(), gone()), ("B".into(), gone())]);
        assert!(none.starts_with("Cannot forward to A: ") && none.contains(". Cannot forward to B: "), "{none}");
    }

    #[test]
    fn a_file_its_owner_did_not_let_be_shared_is_withheld_and_said_so() {
        let message: Message = serde_json::from_value(serde_json::json!({
            "id": 8, "token": "t", "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob", "timestamp": 1,
            "messageType": "comment", "message": "{file}",
            "messageParameters": {
                "file": {"type": "file", "id": "43", "name": "Talk recording.mp3", "path": "Talk/Talk recording.mp3", "mimetype": "audio/mpeg", "permissions": "1"}
            }
        }))
        .unwrap();
        let forwarded = Forwarded::of(&message);
        assert!(forwarded.is_empty(), "nothing is sent");
        assert!(forwarded.offered(), "Forward is offered, to say why");
        assert_eq!(forwarded.withheld_words().as_deref(), Some("Talk recording.mp3 was not shared: its owner does not let it be shared."));
        let (reached, problems) = said(&forwarded, &[], &[]);
        assert_eq!((reached, problems.len()), (None, 1));
        let own = FileRef { id: "44".into(), name: "notes.pdf".into(), path: "Talk/notes.pdf".into(), permissions: Some(27), ..FileRef::default() };
        let mixed = Forwarded::files([own, forwarded.withheld[0].clone()]);
        assert_eq!((mixed.files.len(), mixed.withheld.len()), (1, 1));
        let together = said_together(&mixed, &["Design".into()], &[]);
        assert_eq!(together, "Shared notes.pdf in Design. Talk recording.mp3 was not shared: its owner does not let it be shared.");
        assert!(Forwarded::text("hi".into()).offered());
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
