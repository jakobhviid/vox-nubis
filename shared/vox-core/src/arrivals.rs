//! New messages said by a screen reader in the open conversation (DESIGN.md, "New messages and a screen reader"), the
//! same rules in both apps: Linux says them through GTK's announcements to Orca, the Mac through VoiceOver (M3 step
//! 14). A message someone else writes, arriving while the conversation shows and its window has the focus, is said at
//! a low priority as "Anna: Lunch at noon?", its text cut to [`MOST_CHARACTERS`]. Messages arriving within [`GATHER`]
//! of the first are said as one: "3 new messages from Anna and Bo".
//!
//! Only messages newer than any the conversation held before are said: never one's own, a system message, an older
//! page loaded by scrolling up or around a message gone to, an edit or a reaction (both change a message already
//! held), nor what the cache shows while the server's messages come.

use crate::i18n::{fill, tr, tr_n};
use crate::labels::{content, join_sentences};
use crate::rows::author_name;
use std::time::Duration;
use talk_api::chat::Message;
use talk_api::rich::FileRef;

/// How long after a message arrives the app waits for more, to say them together.
pub const GATHER: Duration = Duration::from_secs(1);
/// The most of a message's text said, in characters; longer text is cut at a word and ends in "…".
pub const MOST_CHARACTERS: usize = 140;
/// The most names said for a burst: "Anna, Bo, Carl and 2 others".
const MOST_NAMES: usize = 3;

/// A message waiting to be said: who wrote it, and what it says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrival {
    pub author: String,
    pub text: String,
}

/// The open conversation's arrivals: what it held, and what waits to be said.
#[derive(Debug, Default)]
pub struct Arrivals {
    /// The newest message the conversation held; `None` until the server's first answer.
    newest: Option<i64>,
    waiting: Vec<Arrival>,
}

impl Arrivals {
    /// The messages the conversation holds now, as each change shows them. `cached`: the cache's messages, shown while
    /// the server's come, which say nothing of what arrived. `saying`: whether arrivals are said now (the conversation
    /// shows, and its window has the focus); what comes while they are not is passed over, as a notification tells
    /// of it. `shows_as_picture`: whether the platform shows a file as a picture or video. True when the first of a
    /// burst arrived: the app says [`Arrivals::take`] after [`GATHER`].
    pub fn hold<'a>(&mut self, messages: impl IntoIterator<Item = &'a Message>, own: &crate::store::identities::Own, cached: bool, saying: bool, shows_as_picture: impl Fn(&FileRef) -> bool) -> bool {
        if cached {
            return false;
        }
        let messages: Vec<&Message> = messages.into_iter().collect();
        let newest = messages.iter().map(|message| message.id).max().unwrap_or(0);
        let Some(before) = self.newest else {
            self.newest = Some(newest);
            return false;
        };
        self.newest = Some(before.max(newest));
        let mut fresh: Vec<&Message> = messages.into_iter().filter(|message| message.id > before && is_said(message, own)).collect();
        if !saying || fresh.is_empty() {
            return false;
        }
        fresh.sort_by_key(|message| message.id);
        let first = self.waiting.is_empty();
        self.waiting.extend(fresh.into_iter().map(|message| Arrival { author: author_name(message), text: join_sentences(&content(message, &shows_as_picture)) }));
        first
    }

    /// What to say for the messages waiting, which are then said; `None` when none wait.
    pub fn take(&mut self) -> Option<String> {
        announcement(&std::mem::take(&mut self.waiting))
    }

    /// Forget the messages waiting: the window lost the focus, or the conversation stopped showing, before they were
    /// said.
    pub fn forget(&mut self) {
        self.waiting.clear();
    }
}

/// Whether a message is said as it arrives: someone else's (not one's own on any account), written by a person, and
/// not deleted.
fn is_said(message: &Message, own: &crate::store::identities::Own) -> bool {
    !own.is_mine(message) && !message.is_system() && !message.is_deleted()
}

/// What a screen reader says for messages that arrived together: one as "{author}: {text}", several as how many and
/// from whom, in the order they wrote.
pub fn announcement(arrivals: &[Arrival]) -> Option<String> {
    match arrivals {
        [] => None,
        // Translators: what a screen reader says when a message arrives in the open conversation: {author} wrote it,
        // {text} is what it says (cut short when long).
        [one] => Some(fill(tr("{author}: {text}"), &[("author", &one.author), ("text", &cut(&one.text))])),
        _ => {
            let mut authors: Vec<&str> = Vec::new();
            for arrival in arrivals {
                if !authors.contains(&arrival.author.as_str()) {
                    authors.push(&arrival.author);
                }
            }
            // Translators: what a screen reader says when several messages arrive together in the open conversation:
            // {count} is how many, {names} who wrote them ("Anna and Bo", "Anna, Bo and 2 others").
            Some(fill(tr_n("{count} new message from {names}", "{count} new messages from {names}", arrivals.len() as u64), &[("count", &arrivals.len()), ("names", &names(&authors))]))
        }
    }
}

/// Names as a list read aloud: "Anna", "Anna and Bo", "Anna, Bo and Carl", then "Anna, Bo, Carl and 2 others".
fn names(names: &[&str]) -> String {
    let others = names.len().saturating_sub(MOST_NAMES);
    if others > 0 {
        let shown = names[..MOST_NAMES].join(", ");
        // Translators: names in a list, when there are more than a few: "Bob, Carol and 4 others". {names} is the
        // first names, apart by commas.
        return fill(tr_n("{names} and {count} other", "{names} and {count} others", others as u64), &[("names", &shown), ("count", &others)]);
    }
    match names {
        [] => String::new(),
        [one] => one.to_string(),
        [first @ .., last] => {
            // Translators: names in a list: "You, Bob and Carol". {names} is the first names, apart by commas, and
            // {last} the last.
            fill(tr("{names} and {last}"), &[("names", &first.join(", ")), ("last", last)])
        }
    }
}

/// A message's text on one line, cut to [`MOST_CHARACTERS`] at a word, with "…" where it was cut.
fn cut(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= MOST_CHARACTERS {
        return line;
    }
    let mut kept: String = line.chars().take(MOST_CHARACTERS).collect();
    // Back to the last space, unless that loses more than a fifth of what is kept (one very long word).
    if let Some(space) = kept.rfind(' ').filter(|space| kept[..*space].chars().count() > MOST_CHARACTERS * 4 / 5) {
        kept.truncate(space);
    }
    let kept = kept.trim_end_matches([' ', ',', ';', ':', '.']);
    format!("{kept}…")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(id: i64, actor: &str, name: &str, text: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": actor, "actorDisplayName": name,
            "timestamp": 1_765_990_000 + id, "messageType": "comment", "message": text, "messageParameters": {}
        }))
        .unwrap()
    }

    fn system(id: i64) -> Message {
        let mut message = message(id, "anna", "Anna", "{actor} joined the call");
        message.message_type = talk_api::chat::MessageType::System;
        message.system_message = "call_joined".into();
        message
    }

    fn hold(arrivals: &mut Arrivals, messages: &[Message], cached: bool, saying: bool) -> bool {
        arrivals.hold(messages, &crate::store::identities::Own::user("me"), cached, saying, |_| false)
    }

    #[test]
    fn what_the_conversation_opened_with_is_never_said() {
        let mut arrivals = Arrivals::default();
        let held = vec![message(1, "anna", "Anna", "Old"), message(2, "bo", "Bo", "Older")];
        assert!(!hold(&mut arrivals, &held[..1], true, true), "the cache says nothing");
        assert!(!hold(&mut arrivals, &held, false, true), "the server's first answer is where it stands");
        assert_eq!(arrivals.take(), None);
    }

    #[test]
    fn a_message_from_someone_else_is_said_with_its_author() {
        let mut arrivals = Arrivals::default();
        let mut held = vec![message(1, "anna", "Anna", "Old")];
        hold(&mut arrivals, &held, false, true);
        held.push(message(2, "anna", "Anna", "Lunch at **noon**?"));
        held[1].markdown = true;
        assert!(hold(&mut arrivals, &held, false, true), "the first of a burst");
        assert_eq!(arrivals.take().as_deref(), Some("Anna: Lunch at noon?"));
        assert_eq!(arrivals.take(), None, "said once");
    }

    #[test]
    fn own_system_older_and_changed_messages_are_not_said() {
        let mut arrivals = Arrivals::default();
        let mut held = vec![message(10, "anna", "Anna", "Hi")];
        hold(&mut arrivals, &held, false, true);
        held.push(message(11, "me", "Me", "Mine"));
        held.push(system(12));
        assert!(!hold(&mut arrivals, &held, false, true));
        // An older page, and an edit of a message held: no new ids.
        held.insert(0, message(5, "bo", "Bo", "From before"));
        held[1].message = "Hi, edited".into();
        assert!(!hold(&mut arrivals, &held, false, true));
        let mut deleted = message(13, "bo", "Bo", "Message deleted");
        deleted.message_type = talk_api::chat::MessageType::CommentDeleted;
        held.push(deleted);
        assert!(!hold(&mut arrivals, &held, false, true));
        assert_eq!(arrivals.take(), None);
    }

    #[test]
    fn what_arrives_while_not_saying_is_passed_over() {
        let mut arrivals = Arrivals::default();
        let mut held = vec![message(1, "anna", "Anna", "Old")];
        hold(&mut arrivals, &held, false, true);
        held.push(message(2, "anna", "Anna", "While away"));
        assert!(!hold(&mut arrivals, &held, false, false));
        held.push(message(3, "anna", "Anna", "Back"));
        assert!(hold(&mut arrivals, &held, false, true));
        assert_eq!(arrivals.take().as_deref(), Some("Anna: Back"), "only what came while saying");
        held.push(message(4, "bo", "Bo", "Lost focus before it was said"));
        assert!(hold(&mut arrivals, &held, false, true));
        arrivals.forget();
        assert_eq!(arrivals.take(), None);
    }

    #[test]
    fn a_burst_is_said_as_one() {
        let mut arrivals = Arrivals::default();
        let mut held = vec![message(1, "anna", "Anna", "Old")];
        hold(&mut arrivals, &held, false, true);
        held.push(message(2, "anna", "Anna", "One"));
        assert!(hold(&mut arrivals, &held, false, true));
        held.push(message(3, "bo", "Bo", "Two"));
        held.push(message(4, "anna", "Anna", "Three"));
        assert!(!hold(&mut arrivals, &held, false, true), "joins the burst waiting");
        assert_eq!(arrivals.take().as_deref(), Some("3 new messages from Anna and Bo"));
        held.push(message(5, "carl", "Carl", "Four"));
        held.push(message(6, "carl", "Carl", "Five"));
        hold(&mut arrivals, &held, false, true);
        assert_eq!(arrivals.take().as_deref(), Some("2 new messages from Carl"));
    }

    #[test]
    fn many_names_end_in_a_count() {
        assert_eq!(names(&["Anna", "Bo", "Carl"]), "Anna, Bo and Carl");
        assert_eq!(names(&["Anna", "Bo", "Carl", "Dina", "Eva"]), "Anna, Bo, Carl and 2 others");
    }

    #[test]
    fn long_text_is_cut_at_a_word() {
        let long = "word ".repeat(40);
        let said = cut(&long);
        assert!(said.ends_with("word…"), "{said}");
        assert!(said.chars().count() <= MOST_CHARACTERS + 1);
        assert_eq!(cut("two\nlines"), "two lines");
        let one_word = "a".repeat(200);
        assert_eq!(cut(&one_word).chars().count(), MOST_CHARACTERS + 1, "a word longer than the most is cut inside");
    }

    #[test]
    fn a_file_is_said_by_its_kind_and_name() {
        let mut picture = message(2, "anna", "Anna", "{file}");
        picture.message_parameters = serde_json::from_value(serde_json::json!({"file": {"type": "file", "id": "9", "name": "lunch.jpg", "mimetype": "image/jpeg"}})).unwrap();
        let mut arrivals = Arrivals::default();
        hold(&mut arrivals, &[message(1, "bo", "Bo", "Old")], false, true);
        hold(&mut arrivals, &[message(1, "bo", "Bo", "Old"), picture], false, true);
        assert_eq!(arrivals.take().as_deref(), Some("Anna: Picture lunch.jpg"));
    }
}
