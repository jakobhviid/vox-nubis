//! What a screen reader says for the timeline's rows, and the words of system messages, the same in both apps
//! (DESIGN.md, "The timeline and the keyboard"): a message's who and when, its text, files, edit and reactions; a
//! reaction by the emoji's name; a folded run of events.
//!
//! The time is the platform's to write (its clock format), so each takes it written.

use crate::i18n::{fill, to_translate, tr, tr_n};
use crate::rows::author_name;
use talk_api::chat::{Message, Parent};
use talk_api::rich::{FileRef, Segment};

/// Joins sentences read aloud: each after a full stop, or after a space where the one before ends a sentence of its
/// own ("check them?"), so punctuation is never doubled.
pub fn join_sentences(parts: &[String]) -> String {
    let mut label = String::new();
    for part in parts.iter().map(|part| part.trim()).filter(|part| !part.is_empty()) {
        add_sentence(&mut label, part);
    }
    label
}

/// Adds a sentence to a label read aloud, as [`join_sentences`] does.
pub fn add_sentence(label: &mut String, sentence: &str) {
    label.truncate(label.trim_end().len());
    if !label.is_empty() {
        let ended = label.ends_with(['.', '?', '!', '…', '。', '？', '！']);
        label.push_str(if ended { " " } else { ". " });
    }
    label.push_str(sentence);
}

/// The state of one's own message the server does not have yet, in words: beside it, and read with it.
pub fn pending_state(state: &crate::timeline::OutgoingState) -> String {
    use crate::timeline::OutgoingState;
    match state {
        // Translators: beside one's own message that could not be sent: {reason} is why.
        OutgoingState::Failed { reason } => fill(tr("Not sent: {reason}"), &[("reason", reason)]),
        // Translators: the state of one's own message that the server does not have yet. Waiting to send:
        // offline, it goes once the connection is back.
        OutgoingState::Unconfirmed => tr("Not confirmed by the server yet").to_string(),
        OutgoingState::Sending => tr("Sending").to_string(),
        OutgoingState::Queued => tr("Waiting to send").to_string(),
    }
}

/// What a screen reader says for one's own message the server does not have yet: its text and its state.
pub fn pending_label(text: &str, state: &crate::timeline::OutgoingState) -> String {
    // Translators: what a screen reader says for one's own message the server does not have yet: {state} is Sending,
    // Waiting to send and so on.
    fill(tr("You: {text}. {state}"), &[("text", &text), ("state", &pending_state(state))])
}

/// Whether a message's pin holds now.
pub fn is_pinned(message: &Message) -> bool {
    message.pin().is_some_and(|pin| pin.holds_at(crate::now_seconds()))
}

/// What a screen reader says for a message: who and when (`clock`, the time as the platform writes it), the text,
/// what it carries, and its reactions. Its state (sent, read) is added where it is shown. `shows_as_picture`: whether
/// the platform shows a file as a picture or video.
pub fn message_label(message: &Message, own: bool, clock: &str, shows_as_picture: impl Fn(&FileRef) -> bool) -> String {
    // Translators: what a screen reader says first for a message: who wrote it (You for one's own) and when.
    let author = if own { tr("You").to_string() } else { author_name(message) };
    let mut parts = vec![fill(tr("{author}, {clock}"), &[("author", &author), ("clock", &clock)])];
    if message.is_deleted() {
        parts.push(tr("Message deleted").into());
        return join_sentences(&parts);
    }
    if is_pinned(message) {
        // Translators: a message pinned to the top of its conversation.
        parts.push(tr("Pinned").into());
    }
    if let Some(Parent::Message(parent)) = &message.parent {
        // Translators: what a screen reader says for a reply: {name} wrote the message it answers.
        parts.push(fill(tr("Replying to {name}"), &[("name", &if parent.actor_display_name.is_empty() { tr("Guest") } else { parent.actor_display_name.as_str() })]));
    }
    parts.extend(content(message, shows_as_picture));
    if message.last_edit_timestamp.is_some() {
        // Translators: a message changed after it was sent.
        parts.push(tr("Edited").into());
    }
    if !message.reactions.is_empty() {
        let reactions: Vec<String> = message.reactions.iter().map(|(emoji, count)| reaction_label(emoji, *count, message.reactions_self.contains(emoji))).collect();
        parts.push(fill(tr("Reactions: {reactions}"), &[("reactions", &reactions.join("; "))]));
    }
    join_sentences(&parts)
}

/// What a message says, as a screen reader says it: its text without Markdown, then each file it carries ("Picture
/// lunch.jpg"). A file's name that is the message's whole text is said once, as the file. `shows_as_picture`: whether
/// the platform shows a file as a picture or video.
pub fn content(message: &Message, shows_as_picture: impl Fn(&FileRef) -> bool) -> Vec<String> {
    let mut parts = Vec::new();
    let text = talk_api::rich::plain_text(&message.message, &message.message_parameters);
    let text = if message.markdown { crate::text::markdown_plain(&text) } else { text };
    let files = message.files();
    let text = text.trim();
    if !text.is_empty() && !(files.len() == 1 && text == files[0].name) {
        parts.push(text.to_string());
    }
    for file in &files {
        // Translators: what a screen reader says for a file in a message; {name} is the file's name.
        let kind = if file.is_image() { tr("Picture {name}") } else if shows_as_picture(file) { tr("Video {name}") } else { tr("File {name}") };
        parts.push(fill(kind, &[("name", &file.name)]));
    }
    parts
}

/// A reaction as words, for a screen reader: "Thumbs up, 2, including you".
pub fn reaction_label(emoji: &str, count: u32, mine: bool) -> String {
    let name = emoji_name(emoji).map(|name| tr(name).to_string()).unwrap_or_else(|| emoji.to_string());
    // Translators: what a screen reader says for a reaction one gave too: {name} is the emoji's name (Thumbs up),
    // {count} how many gave it.
    if mine { fill(tr("{name}, {count}, including you"), &[("name", &name), ("count", &count)]) } else { format!("{name}, {count}") }
}

/// An emoji's name in English, to translate where it is said; `None` for one not named here.
pub fn emoji_name(emoji: &str) -> Option<&'static str> {
    Some(match emoji.trim_end_matches('\u{FE0F}') {
        // Translators: names of emoji, which a screen reader says for a reaction. Use the names the language's emoji
        // keyboard has.
        "👍" => to_translate("Thumbs up"),
        "👎" => to_translate("Thumbs down"),
        "❤" => to_translate("Red heart"),
        "😂" => to_translate("Face with tears of joy"),
        "😮" => to_translate("Face with open mouth"),
        "😢" => to_translate("Crying face"),
        "🎉" => to_translate("Party popper"),
        "🙏" => to_translate("Folded hands"),
        "👀" => to_translate("Eyes"),
        "🔥" => to_translate("Fire"),
        "🚀" => to_translate("Rocket"),
        "✅" => to_translate("Check mark"),
        "😊" => to_translate("Smiling face"),
        "😅" => to_translate("Grinning face with sweat"),
        _ => return None,
    })
}

/// A system message's text, people by name (without the `@` of a mention).
pub fn system_text(message: &Message) -> String {
    message
        .segments()
        .into_iter()
        .map(|segment| match segment {
            Segment::Text(text) => text,
            Segment::Mention(mention) => mention.name,
            Segment::File(file) => file.name,
            Segment::Object(object) => object.name,
        })
        .collect()
}

/// The event a folded run of system messages shows: how a call ended, else the newest.
pub fn telling_event<'a>(events: &[&'a Message]) -> &'a Message {
    events.iter().rev().find(|event| matches!(event.system_message.as_str(), "call_ended" | "call_ended_everyone" | "call_missed")).copied().unwrap_or(events[events.len() - 1])
}

/// What a screen reader says for a folded run: the line shown (`clock`, its event's time as the platform writes it),
/// and how many more there are.
pub fn system_run_label(events: &[&Message], clock: &str) -> String {
    let telling = telling_event(events);
    // Translators: what a screen reader says for a folded run of events: {text} is the event shown, {clock} its time.
    fill(tr_n("{text}, {clock}, and {count} more event", "{text}, {clock}, and {count} more events", (events.len() - 1) as u64), &[("text", &system_text(telling)), ("clock", &clock), ("count", &(events.len() - 1))])
}

/// A message of one to three emoji and nothing else (no reply, file or poll): its text, to show large.
pub fn large_emoji(message: &Message) -> Option<String> {
    if message.parent.is_some() || !message.files().is_empty() || message.poll_id().is_some() || !message.message_parameters.is_empty() {
        return None;
    }
    let text = message.message.trim();
    matches!(crate::text::emoji_count(text), Some(1..=3)).then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(json: serde_json::Value) -> Message {
        let mut base = serde_json::json!({
            "id": 7, "token": "t", "actorType": "users", "actorId": "carol", "actorDisplayName": "Carol Weber",
            "timestamp": 1_765_990_000, "messageType": "comment", "message": "Can you check the notes", "messageParameters": {}
        });
        base.as_object_mut().unwrap().extend(json.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn a_message_reads_as_who_when_what_and_its_reactions() {
        let plain = message(serde_json::json!({"reactions": {"👍": 2}, "reactionsSelf": ["👍"]}));
        assert_eq!(message_label(&plain, false, "08:56", |_| false), "Carol Weber, 08:56. Can you check the notes. Reactions: Thumbs up, 2, including you");
        let question = message(serde_json::json!({"message": "Can you check them?", "lastEditTimestamp": 1_765_990_100}));
        assert_eq!(message_label(&question, true, "08:57", |_| false), "You, 08:57. Can you check them? Edited", "no doubled punctuation");
    }

    #[test]
    fn sentences_join_without_doubling_their_marks() {
        assert_eq!(join_sentences(&["One".into(), "Two!".into(), " ".into(), "Three".into()]), "One. Two! Three");
        let mut label = "Done. ".to_string();
        add_sentence(&mut label, "Next");
        assert_eq!(label, "Done. Next");
    }
}
