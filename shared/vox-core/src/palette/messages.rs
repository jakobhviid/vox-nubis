//! Go To's message mode (docs/palette.md, "Message mode"): messages found for the words typed, the ones already
//! loaded first and the server's below, each as one result with its excerpt and the words to mark.
//!
//! - **Local:** the messages the app holds in memory (the open timelines), matched by the engine at once: every word
//!   typed at the start of a word of the message, folded as names are ("aarhus" finds "Århus"). Newest first.
//! - **The server's:** Talk's unified search (`Client::search_messages`), which matches anywhere in a word; its
//!   excerpt is marked the same way, the words found anywhere. A message already shown locally is left out.
//!
//! A message found has actions (→ or Tab, [`actions`]): Show in Conversation, and Reply Privately where the message
//! menu offers it (`allowed::Here::reply_privately_to`).

use crate::allowed::Here;
use crate::private_reply::PrivateReply;
use crate::talk_api::chat::{ActorType, Message};
use crate::talk_api::rich;
use crate::talk_api::search::SearchHit;
use quickpick::{byte_ranges, fold, Pattern};
use std::collections::HashSet;
use std::ops::Range;

/// The words a search needs before it is sent: fewer find too much.
pub const MIN_LETTERS: usize = 2;
/// How many results a page of the server's has.
pub const PAGE: u32 = 25;
/// How many of the loaded messages are shown at most.
pub const LOCAL_LIMIT: usize = 50;
/// About how many characters of a message an excerpt holds.
const EXCERPT: usize = 140;
/// How many characters an excerpt keeps before the first word found.
const BEFORE: usize = 30;

/// A message found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub token: String,
    pub message_id: i64,
    /// Its thread, when it is in one.
    pub thread_id: Option<i64>,
    /// Who wrote it, as shown.
    pub author: String,
    /// The author's user id, when a user wrote it (not a guest, a bot or a federated user).
    pub author_id: Option<String>,
    pub timestamp: i64,
    /// The text around the words found, on one line, cut with an ellipsis.
    pub excerpt: String,
    /// The words found in the excerpt, as byte ranges.
    pub marks: Vec<Range<usize>>,
    /// Talk's web address for it, where the server gave one: where it opens when the app cannot load it.
    pub link: Option<String>,
}

impl Found {
    /// The key a result is told apart by: a message shown once, whether found locally or on the server.
    pub fn key(&self) -> (String, i64) {
        (self.token.clone(), self.message_id)
    }

    /// Reply Privately on it: the one-to-one with its author, the excerpt naming it in the reply bar.
    pub fn private_reply(&self) -> Option<PrivateReply> {
        Some(PrivateReply {
            author: self.author_id.clone()?,
            message_id: self.message_id,
            from: self.token.clone(),
            label: crate::drafts::reply_label(&self.author, &self.excerpt),
        })
    }
}

/// What → or Tab offers on a message found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FoundAction {
    /// Its conversation, opened at it (what Enter does).
    Show,
    /// Reply Privately ([`Found::private_reply`]).
    ReplyPrivately,
}

/// A message found's actions: Show in Conversation, then Reply Privately where `here` (its conversation's, when the
/// app has it) offers it on another user's message.
pub fn actions(found: &Found, here: Option<&Here>, own_user: &str) -> Vec<FoundAction> {
    let mut actions = vec![FoundAction::Show];
    let own = found.author_id.as_deref() == Some(own_user);
    if here.is_some_and(|here| here.reply_privately_to(found.author_id.is_some(), own)) {
        actions.push(FoundAction::ReplyPrivately);
    }
    actions
}

/// Whether the text typed is enough to search: two letters or digits at least.
pub fn enough(text: &str) -> bool {
    Pattern::new(text).key().chars().filter(|character| !character.is_whitespace()).count() >= MIN_LETTERS
}

/// The loaded messages of one conversation that hold every word typed (by `author` alone when given, an actor id),
/// newest first. System messages, deleted ones and reactions are left out.
pub fn local<'a>(text: &str, token: &str, messages: impl Iterator<Item = &'a Message>, author: Option<&str>) -> Vec<Found> {
    let pattern = Pattern::new(text);
    if pattern.is_empty() {
        return Vec::new();
    }
    let mut found: Vec<Found> = messages
        .filter(|message| !message.is_system() && !message.is_deleted() && message.id > 0)
        .filter(|message| author.is_none_or(|author| message.actor_id == author))
        .filter_map(|message| {
            let plain = rich::plain_text(&message.message, &message.message_parameters);
            let (excerpt, marks) = excerpt(&pattern, &plain, false)?;
            Some(Found {
                token: token.to_string(),
                message_id: message.id,
                thread_id: message.thread(),
                author: message.actor_display_name.clone(),
                author_id: (message.actor_type == ActorType::Users).then(|| message.actor_id.clone()),
                timestamp: message.timestamp,
                excerpt,
                marks,
                link: None,
            })
        })
        .collect();
    found.sort_by(|left, right| right.timestamp.cmp(&left.timestamp).then(right.message_id.cmp(&left.message_id)));
    found.dedup_by_key(|found| found.message_id);
    found.truncate(LOCAL_LIMIT);
    found
}

/// The words a cached message is found by offline (`files::AccountFiles::search_cached`): its plain text folded as
/// Go To folds it ("Århus" is "arhus"), each run of letters a word, and each part of a run that starts a word of its
/// own ("MacBook" is "macbook", "mac" and "book" too), so the index finds what [`local`] would. None for what
/// message mode never finds: system messages, deleted ones, and those not on the server yet.
pub fn indexed_words(message: &Message) -> Option<String> {
    if message.is_system() || message.is_deleted() || message.id <= 0 {
        return None;
    }
    let folded = fold(&rich::plain_text(&message.message, &message.message_parameters));
    let normal: String = folded.normal().into_iter().collect();
    let parts: Vec<String> = folded.words().into_iter().map(|word| word.iter().collect::<String>()).filter(|word| !normal.split(' ').any(|whole| whole == word)).collect();
    let words = std::iter::once(normal).chain(parts).collect::<Vec<_>>().join(" ");
    let words = words.trim().to_string();
    (!words.is_empty()).then_some(words)
}

/// The words typed, folded as [`indexed_words`] keeps them: what the offline index is asked for.
pub fn query_words(text: &str) -> Vec<String> {
    Pattern::new(text).key().split(' ').filter(|word| !word.is_empty()).map(str::to_string).collect()
}

/// The cached messages that hold every word typed, found in the offline index (`AccountFiles::search_cached`), as
/// results, newest first, as [`local`] makes them: in the conversation `only_in` alone, or by `author` alone, where
/// given; never one of a conversation `hidden` says to leave out (sensitive now), nor one in `shown` already.
pub fn cached(text: &str, found: Vec<(String, Message)>, only_in: Option<&str>, author: Option<&str>, hidden: impl Fn(&str) -> bool, shown: &HashSet<(String, i64)>) -> Vec<Found> {
    let mut by_conversation: Vec<(String, Vec<Message>)> = Vec::new();
    for (token, message) in found {
        if only_in.is_some_and(|only| only != token) || hidden(&token) || shown.contains(&(token.clone(), message.id)) {
            continue;
        }
        match by_conversation.iter_mut().find(|(kept, _)| *kept == token) {
            Some((_, messages)) => messages.push(message),
            None => by_conversation.push((token, vec![message])),
        }
    }
    let mut results: Vec<Found> = by_conversation.iter().flat_map(|(token, messages)| local(text, token, messages.iter(), author)).collect();
    results.sort_by(|left, right| right.timestamp.cmp(&left.timestamp).then(right.message_id.cmp(&left.message_id)));
    results.truncate(LOCAL_LIMIT);
    results
}

/// The server's hit as a result: its author from the hit's title ("Alice in Design review", the conversation's name
/// given), its excerpt marked where the words are, anywhere in a word.
pub fn from_server(text: &str, hit: SearchHit, conversation: Option<&str>) -> Found {
    let pattern = Pattern::new(text);
    let author = conversation
        .and_then(|name| hit.title.strip_suffix(&format!(" in {name}")))
        .unwrap_or(&hit.title)
        .to_string();
    let line = one_line(&hit.excerpt);
    let marks = pattern.find(&fold(&line), true).map(|ranges| byte_ranges(&line, &ranges)).unwrap_or_default();
    Found {
        author_id: (hit.actor_type == "users" && !hit.actor_id.is_empty()).then(|| hit.actor_id.clone()),
        token: hit.token,
        message_id: hit.message_id,
        thread_id: hit.thread_id.filter(|thread| *thread > 0),
        author,
        timestamp: hit.timestamp,
        excerpt: line,
        marks,
        link: Some(hit.resource_url).filter(|link| !link.is_empty()),
    }
}

/// The server's results not shown yet, in its order; those kept are added to `shown`.
pub fn new_ones(found: Vec<Found>, shown: &mut HashSet<(String, i64)>) -> Vec<Found> {
    found.into_iter().filter(|found| shown.insert(found.key())).collect()
}

/// The text on one line, its runs of spaces and line breaks as one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The part of `text` around the first word found, on one line, with the words found as byte ranges; `None` when
/// a word is missing.
fn excerpt(pattern: &Pattern, text: &str, anywhere: bool) -> Option<(String, Vec<Range<usize>>)> {
    let line = one_line(text);
    let folded = fold(&line);
    let first = pattern.find(&folded, anywhere)?.first()?.start;
    let chars: Vec<char> = line.chars().collect();
    // From a word's start a little before the first word found, to about EXCERPT characters on.
    let mut start = first.saturating_sub(BEFORE);
    if start > 0 {
        start = (start..first).find(|index| chars[*index - 1] == ' ').unwrap_or(first);
    }
    let mut end = (start + EXCERPT).min(chars.len());
    if end < chars.len() {
        end = (start + EXCERPT / 2..end).rev().find(|index| chars[*index] == ' ').unwrap_or(end);
    }
    let mut cut: String = chars[start..end].iter().collect();
    if start > 0 {
        cut.insert(0, '…');
    }
    if end < chars.len() {
        cut.push('…');
    }
    let marks = pattern.find(&fold(&cut), anywhere).map(|ranges| byte_ranges(&cut, &ranges)).unwrap_or_default();
    Some((cut, marks))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::talk_api::chat::MessageType;

    fn message(id: i64, author: &str, text: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t1", "actorType": "users", "actorId": author.to_lowercase(), "actorDisplayName": author,
            "timestamp": 1_000 + id, "messageType": "comment", "message": text, "messageParameters": {}
        }))
        .unwrap()
    }

    fn marked(found: &Found) -> Vec<&str> {
        found.marks.iter().map(|range| &found.excerpt[range.clone()]).collect()
    }

    #[test]
    fn loaded_messages_are_found_newest_first_with_their_words_marked() {
        let mut messages = [
            message(1, "Anna", "The budget for Århus"),
            message(2, "Bo", "Nothing here"),
            message(3, "Bo", "Budgets\nfor aarhus are late"),
            message(4, "Anna", "Århus only"),
        ];
        // A reply in a thread says so; a message outside one does not, whatever id the server put on it.
        messages[2].is_thread = true;
        messages[2].thread_id = Some(1);
        messages[0].thread_id = Some(1);
        let found = local("aarhus budget", "t1", messages.iter(), None);
        assert_eq!(found.iter().map(|found| found.message_id).collect::<Vec<_>>(), [3, 1]);
        assert_eq!(found[0].excerpt, "Budgets for aarhus are late");
        assert_eq!(marked(&found[0]), ["Budget", "aarhus"]);
        assert_eq!(marked(&found[1]), ["budget", "Århus"]);
        assert_eq!((found[0].thread_id, found[1].thread_id), (Some(1), None));
        // By one author.
        let anna: Vec<i64> = local("aarhus", "t1", messages.iter(), Some("anna")).iter().map(|found| found.message_id).collect();
        assert_eq!(anna, [4, 1]);
        // At the start of a word only, as the names are.
        assert!(local("udget", "t1", messages.iter(), None).is_empty());
    }

    #[test]
    fn a_message_found_offers_reply_privately_where_the_menu_does() {
        let found = local("lunch", "t1", [message(5, "Ben", "Lunch at noon?")].iter(), None).remove(0);
        assert_eq!(found.author_id.as_deref(), Some("ben"));
        let talk = crate::talk_api::capabilities::TalkCapabilities {
            version: "25.0.10".into(),
            features: ["private-reply".to_string()].into_iter().collect(),
            chat: crate::talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: crate::talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::Value::Null,
        };
        let here = |kind: u8| {
            let conversation = serde_json::from_value(serde_json::json!({ "id": 1, "token": "t1", "type": kind, "displayName": "Plans",
                "participantType": 3, "permissions": 502, "lastActivity": 1 }))
            .unwrap();
            Here::of(&conversation, &crate::allowed::ConversationCapabilities::of(&talk, &conversation))
        };
        assert_eq!(actions(&found, Some(&here(2)), "ann"), vec![FoundAction::Show, FoundAction::ReplyPrivately]);
        assert_eq!(actions(&found, Some(&here(2)), "ben"), vec![FoundAction::Show], "one's own message");
        assert_eq!(actions(&found, Some(&here(1)), "ann"), vec![FoundAction::Show], "a one-to-one");
        assert_eq!(actions(&found, None, "ann"), vec![FoundAction::Show], "a conversation the app does not have");
        let reply = found.private_reply().unwrap();
        assert_eq!((reply.author.as_str(), reply.message_id, reply.from.as_str(), reply.label.as_str()), ("ben", 5, "t1", "Ben: Lunch at noon?"));
        let by_guest = Found { author_id: None, ..found };
        assert!(by_guest.private_reply().is_none());
        assert_eq!(actions(&by_guest, Some(&here(2)), "ann"), vec![FoundAction::Show], "a guest's message");
    }

    #[test]
    fn system_and_deleted_messages_are_not_found() {
        let mut system = message(1, "Anna", "budget");
        system.message_type = MessageType::System;
        system.system_message = "call_joined".into();
        let mut deleted = message(2, "Anna", "budget");
        deleted.message_type = MessageType::CommentDeleted;
        assert!(local("budget", "t1", [system, deleted].iter(), None).is_empty());
    }

    #[test]
    fn a_long_message_is_cut_around_the_first_word_found() {
        let text = format!("{} the budget is here {}", "word ".repeat(40), "more ".repeat(60));
        let found = local("budget", "t1", [message(1, "Anna", &text)].iter(), None);
        let excerpt = &found[0].excerpt;
        assert!(excerpt.starts_with('…') && excerpt.ends_with('…'), "{excerpt}");
        assert!(excerpt.chars().count() <= EXCERPT + 2, "{excerpt}");
        assert_eq!(marked(&found[0]), ["budget"]);
        // Cut at spaces, not inside a word.
        assert!(excerpt.starts_with("…word ") || excerpt.starts_with("…the "), "{excerpt}");
    }

    #[test]
    fn the_servers_hits_take_their_author_from_the_title_and_are_shown_once() {
        let hit = SearchHit {
            token: "t1".into(),
            message_id: 7,
            thread_id: None,
            actor_type: "users".into(),
            actor_id: "anna".into(),
            timestamp: 5,
            title: "Anna Berg in Design review".into(),
            excerpt: "…the new\nbudgets are in".into(),
            thumbnail_url: String::new(),
            resource_url: "https://cloud/call/t1#message_7".into(),
        };
        let found = from_server("udget", hit.clone(), Some("Design review"));
        assert_eq!(found.author, "Anna Berg");
        assert_eq!(found.excerpt, "…the new budgets are in");
        assert_eq!(marked(&found), ["udget"]);
        assert_eq!(found.link.as_deref(), Some("https://cloud/call/t1#message_7"));
        assert_eq!(from_server("x", hit, None).author, "Anna Berg in Design review");
        let mut shown: HashSet<(String, i64)> = [("t1".to_string(), 7)].into();
        let again = from_server("budget", SearchHit { message_id: 7, ..found_hit() }, None);
        let other = from_server("budget", SearchHit { message_id: 8, ..found_hit() }, None);
        assert_eq!(new_ones(vec![again, other], &mut shown).iter().map(|found| found.message_id).collect::<Vec<_>>(), [8]);
    }

    fn found_hit() -> SearchHit {
        SearchHit {
            token: "t1".into(),
            message_id: 0,
            thread_id: None,
            actor_type: "users".into(),
            actor_id: "anna".into(),
            timestamp: 5,
            title: "Anna".into(),
            excerpt: "budget".into(),
            thumbnail_url: String::new(),
            resource_url: String::new(),
        }
    }

    #[test]
    fn two_letters_are_enough_to_search() {
        assert!(!enough("a"));
        assert!(!enough(" a "));
        assert!(enough("ab"));
        assert!(enough("a b"));
    }
}
