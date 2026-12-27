//! The composer's rules, the same in every app (ARCHITECTURE.md, "The composer"): what a reply or an edit is and what
//! the bar above the field says for it, what Return sends, what Escape ends, the draft kept for it, which word a
//! mention list looks up, a message's text as it goes back into the field to edit (mentions as `@id`, or as tokens
//! where the app draws them), and where Up goes in an empty field. The text view, the list and the shelf of pasted
//! files are each app's own; what they do is decided here.

use crate::drafts::{Draft, DraftMention};
use crate::i18n::{fill, tr};
use crate::rows::Item;
use talk_api::chat::Message;
use talk_api::rich::{MentionKind, Segment};

/// A piece of what the composer holds: text, or a mention, which an app may draw as a token that deletes as one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Text(String),
    /// `text` is what is sent (`@id`, quoted where Talk needs it); `name` what the token shows.
    Mention { text: String, name: String },
}

/// The text of `parts` as it is sent: mentions as their `@id`.
pub fn text_of(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => text.as_str(),
            Part::Mention { text, .. } => text.as_str(),
        })
        .collect()
}

/// The text of `parts` as it reads: mentions by name with their `@` (`@Alice`), as the timeline and the list's last
/// message show them. For a draft's line in the list.
pub fn readable_text(parts: &[Part]) -> String {
    parts
        .iter()
        .map(|part| match part {
            Part::Text(text) => text.clone(),
            Part::Mention { name, .. } => format!("@{name}"),
        })
        .collect()
}

/// The mentions among `parts`, for a draft to keep their names.
pub fn mentions_of(parts: &[Part]) -> Vec<DraftMention> {
    let mut mentions: Vec<DraftMention> = Vec::new();
    for part in parts {
        if let Part::Mention { text, name } = part {
            if !mentions.iter().any(|known| known.text == *text) {
                mentions.push(DraftMention { text: text.clone(), name: name.clone() });
            }
        }
    }
    mentions
}

/// The mention list's people, oneself left out: Talk's autocomplete offers the asking user too, and one does not
/// mention oneself, nor one's other account in a conversation both take part in (`store::identities`).
pub fn mention_choices(suggestions: Vec<talk_api::chat::MentionSuggestion>, own: &crate::store::identities::Own) -> Vec<talk_api::chat::MentionSuggestion> {
    suggestions.into_iter().filter(|suggestion| !own.is(&suggestion.source, &suggestion.id)).collect()
}

/// A mention's text for an id: `@id`, quoted where it has a space or a slash, as Talk requires.
pub fn mention_text(id: &str) -> String {
    if id.contains(' ') || id.contains('/') {
        format!("@\"{id}\"")
    } else {
        format!("@{id}")
    }
}

/// A message's text as it goes back into the composer to edit: mentions as parts with their `@id` and name, files and
/// other objects by name.
pub fn editable_parts(message: &Message) -> Vec<Part> {
    let mut parts: Vec<Part> = Vec::new();
    let push_text = |parts: &mut Vec<Part>, text: String| match parts.last_mut() {
        Some(Part::Text(last)) => last.push_str(&text),
        _ => parts.push(Part::Text(text)),
    };
    for segment in message.segments() {
        match segment {
            Segment::Text(text) => push_text(&mut parts, text),
            Segment::Mention(mention) => {
                let id = if mention.kind == MentionKind::Everyone { "all".to_string() } else { mention.id };
                parts.push(Part::Mention { text: mention_text(&id), name: mention.name });
            }
            Segment::File(file) => push_text(&mut parts, file.name),
            Segment::Object(object) => push_text(&mut parts, object.name),
        }
    }
    parts
}

/// A message's text as it goes back into a composer of plain text: mentions as `@id`.
pub fn editable_text(message: &Message) -> String {
    text_of(&editable_parts(message))
}

/// Text with mentions in it made parts again, by the mentions a draft kept: each kept `@id` that stands as a word of
/// its own becomes a mention part with its name. Other text stays text, `@` and all.
pub fn parts_of(text: &str, mentions: &[DraftMention]) -> Vec<Part> {
    let mut parts = Vec::new();
    let mut literal = String::new();
    let mut previous: Option<char> = None;
    let mut rest = text;
    while let Some(character) = rest.chars().next() {
        if character == '@' && previous.is_none_or(char::is_whitespace) {
            // The longest kept mention here that ends where its word ends.
            let found = mentions
                .iter()
                .filter(|mention| rest.starts_with(&mention.text) && rest[mention.text.len()..].chars().next().is_none_or(|next| !(next.is_alphanumeric() || next == '_' || next == '-')))
                .max_by_key(|mention| mention.text.len());
            if let Some(mention) = found {
                if !literal.is_empty() {
                    parts.push(Part::Text(std::mem::take(&mut literal)));
                }
                parts.push(Part::Mention { text: mention.text.clone(), name: mention.name.clone() });
                rest = &rest[mention.text.len()..];
                previous = mention.text.chars().last();
                continue;
            }
        }
        literal.push(character);
        previous = Some(character);
        rest = &rest[character.len_utf8()..];
    }
    if !literal.is_empty() {
        parts.push(Part::Text(literal));
    }
    parts
}

/// The word a mention list looks up: the letters typed after an `@` that starts a word, up to the caret, given the
/// text before the caret. `None` where the caret is not in such a word.
pub fn mention_query(before_caret: &str) -> Option<String> {
    const LONGEST: usize = 30;
    let mut word = String::new();
    let mut characters = before_caret.chars().rev();
    loop {
        let character = characters.next()?;
        if character == '@' {
            return match characters.next() {
                None => Some(word.chars().rev().collect()),
                Some(before) if before.is_whitespace() => Some(word.chars().rev().collect()),
                Some(_) => None,
            };
        }
        if character.is_whitespace() || word.len() > LONGEST {
            return None;
        }
        word.push(character);
    }
}

/// Text put into the composer at the caret (a dropped link, text taken from a drop): a space goes before it where it
/// would run on from a word.
pub fn spaced(before: Option<char>, text: &str) -> String {
    if before.is_some_and(|before| !before.is_whitespace()) {
        format!(" {text}")
    } else {
        text.to_string()
    }
}

/// The keys for emphasis (Linux's Ctrl+B, Ctrl+I and Ctrl+Shift+X; the Mac's Format menu): Talk's Markdown marks put
/// around the selection, or around the caret to type between them, the selected text staying selected inside them.
/// Nothing is taken off: a second press wraps again, and Undo takes a wrap back, as the Mac's Format menu does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Emphasis {
    Bold,
    Italic,
    Strikethrough,
}

impl Emphasis {
    /// The mark that goes on both sides.
    pub fn mark(self) -> &'static str {
        match self {
            Emphasis::Bold => "**",
            Emphasis::Italic => "*",
            Emphasis::Strikethrough => "~~",
        }
    }

    /// The selection from `start` to `end` (in characters) once wrapped: the same text, inside its marks; an empty
    /// one, the caret between them.
    pub fn selection_after(self, start: usize, end: usize) -> (usize, usize) {
        let length = self.mark().chars().count();
        (start + length, end + length)
    }
}

/// What spell checking leaves alone in the composer's text, as ranges of characters in order: mentions (`@anna`,
/// `@"user id"`), links and mail addresses (the whole word), code (between backticks; a fenced block not closed yet
/// runs to the end) and emoji shortcodes (`:smile:`). Linux's composer marks them so libspelling skips them; the
/// Mac's text view checks spelling its own way.
pub fn unchecked_spans(text: &str) -> Vec<std::ops::Range<usize>> {
    let characters: Vec<char> = text.chars().collect();
    let backticks_at = |at: usize| characters[at..].iter().take_while(|&&next| next == '`').count();
    let mut spans = Vec::new();
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if character == '`' {
            let run = backticks_at(index);
            // The same run of backticks again closes it.
            let close = (index + run..characters.len()).find(|&at| characters[at - 1] != '`' && backticks_at(at) == run);
            match close {
                Some(close) => {
                    spans.push(index..close + run);
                    index = close + run;
                }
                // A fence still being typed covers what follows it; a lone backtick is only a backtick.
                None if run >= 3 => {
                    spans.push(index..characters.len());
                    index = characters.len();
                }
                None => index += run,
            }
            continue;
        }
        let starts_word = index == 0 || characters[index - 1].is_whitespace();
        if !starts_word || character.is_whitespace() {
            index += 1;
            continue;
        }
        let end = (index..characters.len()).find(|&at| characters[at].is_whitespace()).unwrap_or(characters.len());
        let word: String = characters[index..end].iter().collect();
        let quoted_mention = if word.starts_with("@\"") { (index + 2..characters.len()).find(|&at| characters[at] == '"') } else { None };
        let shortcode = if character == ':' {
            (index + 1..end).find(|&at| characters[at] == ':').filter(|&close| close > index + 1 && characters[index + 1..close].iter().all(|&letter| letter.is_ascii_alphanumeric() || matches!(letter, '_' | '+' | '-')))
        } else {
            None
        };
        if let Some(close) = quoted_mention.or(shortcode) {
            spans.push(index..close + 1);
            index = close + 1;
        } else if word.contains('@') || word.contains("://") || word.starts_with("www.") {
            spans.push(index..end);
            index = end;
        } else {
            index += 1;
        }
    }
    spans
}

/// One's own last message that can be edited, for Up in an empty composer: not a system message, not deleted, and
/// not a file (its text is the file's name; saved as an edit it would lose the file).
pub fn last_own_message<'a>(items: &'a [Item], own: &crate::store::identities::Own) -> Option<&'a Message> {
    items.iter().rev().find_map(|item| match item {
        Item::Message(message) if is_editable(message, own) => Some(message.as_ref()),
        _ => None,
    })
}

/// Whether the composer can edit a message: one's own text, not a system message, not deleted, not a file. The
/// message menu's Edit follows it too.
pub fn is_editable(message: &Message, own: &crate::store::identities::Own) -> bool {
    own.is_account(message) && message.system_message.is_empty() && !message.is_deleted() && message.files().is_empty()
}

/// What the composer is doing besides writing a new message.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub reply: Option<Reply>,
    /// One's own message being edited.
    pub editing: Option<i64>,
}

/// A reply being written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    pub id: i64,
    /// The message replied to as the bar names it ([`crate::drafts::reply_label`]); empty until it is known.
    pub label: String,
    /// Into a thread: the label names the thread.
    pub in_thread: bool,
    /// A private reply (Reply Privately, `crate::private_reply`): the group conversation the message replied to is
    /// in, the reply being written in the one-to-one with its author.
    pub from: Option<String>,
}

/// What Return does with the composer's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Submit {
    /// Nothing typed.
    Nothing,
    /// `reply_from`: with `reply_to`, a private reply's group conversation ([`Reply::from`]).
    Send { text: String, reply_to: Option<i64>, reply_from: Option<String> },
    Edit { id: i64, text: String },
}

/// What Return does: the pasted files first (`shelf`), then the text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Submission {
    pub shelf: bool,
    /// The message the first of the files replies to: the reply goes with what is sent first.
    pub files_reply_to: Option<i64>,
    /// With `files_reply_to`, a private reply's group conversation.
    pub files_reply_from: Option<String>,
    pub text: Submit,
}

/// What Escape ends, the first that applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Escape {
    /// The mention list closes.
    Mentions,
    /// The pasted files waiting above the field are dropped.
    Shelf,
    /// The reply or the edit ends (an edit's text goes with it).
    Context,
    /// Nothing: the key goes on, to the window.
    Nothing,
}

/// Escape's order: the list, then the shelf, then the reply or the edit.
pub fn escape(mentions_open: bool, shelf_waiting: bool, context: &Context) -> Escape {
    if mentions_open {
        Escape::Mentions
    } else if shelf_waiting {
        Escape::Shelf
    } else if context.reply.is_some() || context.editing.is_some() {
        Escape::Context
    } else {
        Escape::Nothing
    }
}

impl Context {
    pub fn start_reply(&mut self, id: i64, label: String) {
        self.reply = Some(Reply { id, label, in_thread: false, from: None });
        self.editing = None;
    }

    /// A private reply, in the one-to-one with the author of message `id` of the group conversation `from`
    /// (`crate::private_reply::PrivateReply`).
    pub fn start_private_reply(&mut self, id: i64, from: String, label: String) {
        self.reply = Some(Reply { id, label, in_thread: false, from: Some(from) });
        self.editing = None;
    }

    /// A reply into a thread, named by the thread's title.
    pub fn start_thread_reply(&mut self, root: i64, title: &str) {
        // Translators: a thread, named above the message field while replying in it (Replying in thread “Plans”), and
        // in a draft's reply. {title} is the thread's title.
        let label = if title.is_empty() { tr("a thread").to_string() } else { fill(tr("thread “{title}”"), &[("title", &title)]) };
        self.reply = Some(Reply { id: root, label, in_thread: true, from: None });
        self.editing = None;
    }

    pub fn start_edit(&mut self, id: i64) {
        self.editing = Some(id);
        self.reply = None;
    }

    /// Ends the reply or the edit: whether it was an edit, whose text then leaves the composer too.
    pub fn clear(&mut self) -> bool {
        let was_editing = self.editing.is_some();
        *self = Context::default();
        was_editing
    }

    pub fn reply_to(&self) -> Option<i64> {
        self.reply.as_ref().map(|reply| reply.id)
    }

    /// A private reply's group conversation, while one is written.
    pub fn reply_from(&self) -> Option<String> {
        self.reply.as_ref().and_then(|reply| reply.from.clone())
    }

    /// A reply kept without its name is named once the message it answers is known: whether it was.
    pub fn name_reply(&mut self, id: i64, label: String) -> bool {
        match self.reply.as_mut() {
            Some(reply) if reply.id == id && reply.label.is_empty() => {
                reply.label = label;
                true
            }
            _ => false,
        }
    }

    /// What the bar above the field says; `None` while writing a new message.
    pub fn bar(&self) -> Option<String> {
        if self.editing.is_some() {
            // Translators: above the message field while editing a message.
            return Some(tr("Editing message").to_string());
        }
        let reply = self.reply.as_ref()?;
        Some(if reply.from.is_some() && reply.label.is_empty() {
            // Translators: above the message field in a one-to-one, while replying there to a message of a group
            // conversation whose text is not known (Reply Privately).
            tr("Replying privately to a message").to_string()
        } else if reply.from.is_some() {
            // Translators: above the message field in a one-to-one, while replying there to a message its author
            // wrote in a group conversation (Reply Privately). {name} is the author and the start of the message.
            fill(tr("Replying privately to {name}"), &[("name", &reply.label)])
        } else if reply.label.is_empty() {
            tr("Replying to an earlier message").to_string()
        } else if reply.in_thread {
            // Translators: above the message field while replying in a thread: {thread} is the thread as named above.
            fill(tr("Replying in {thread}"), &[("thread", &reply.label)])
        } else {
            // Translators: above the message field while replying: {name} is the author and the start of the message
            // replied to (Alice: see you).
            fill(tr("Replying to {name}"), &[("name", &reply.label)])
        })
    }

    /// The draft to keep for the composer's text: none while editing, as an edit is not a new message's draft.
    pub fn draft(&self, parts: &[Part]) -> Option<Draft> {
        if self.editing.is_some() {
            return None;
        }
        let (reply_to, reply_label, reply_from) = match &self.reply {
            Some(reply) => (Some(reply.id), (!reply.label.is_empty()).then(|| reply.label.clone()), reply.from.clone()),
            None => (None, None, None),
        };
        Some(Draft { text: text_of(parts), reply_to, reply_label, reply_from, mentions: mentions_of(parts) })
    }

    /// The context a kept draft had, and its text as parts.
    pub fn from_draft(draft: &Draft) -> (Context, Vec<Part>) {
        let reply = draft.reply_to.map(|id| Reply { id, label: draft.reply_label.clone().unwrap_or_default(), in_thread: false, from: draft.reply_from.clone() });
        (Context { reply, editing: None }, parts_of(&draft.text, &draft.mentions))
    }

    /// Return: the pasted files go first (not while editing, as an edit is a message's text), then the text as a new
    /// message or the edit. A reply goes with what is sent first, the first file or else the text, and ends once
    /// anything is sent.
    pub fn submit(&mut self, text: &str, shelf_waiting: bool) -> Submission {
        let shelf = shelf_waiting && self.editing.is_none();
        let text = text.trim();
        let (files_reply_to, files_reply_from) = if shelf { (self.reply_to(), self.reply_from()) } else { (None, None) };
        let submit = match self.editing {
            _ if text.is_empty() => Submit::Nothing,
            Some(id) => Submit::Edit { id, text: text.to_string() },
            None if shelf => Submit::Send { text: text.to_string(), reply_to: None, reply_from: None },
            None => Submit::Send { text: text.to_string(), reply_to: self.reply_to(), reply_from: self.reply_from() },
        };
        if shelf || submit != Submit::Nothing {
            *self = Context::default();
        }
        Submission { shelf, files_reply_to, files_reply_from, text: submit }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(text: &str, parameters: serde_json::Value) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": 7, "token": "t", "actorType": "users", "actorId": "alice", "actorDisplayName": "Alice",
            "timestamp": 1_765_990_000, "messageType": "comment", "message": text, "messageParameters": parameters
        }))
        .unwrap()
    }

    #[test]
    fn an_edit_has_mentions_as_typed_not_placeholders() {
        let message = message(
            "Hello {mention-user1} and {mention-user2}, is the build ok",
            serde_json::json!({
                "mention-user1": { "type": "user", "id": "bob", "name": "Bob" },
                "mention-user2": { "type": "user", "id": "space user", "name": "Space User" }
            }),
        );
        assert_eq!(editable_text(&message), "Hello @bob and @\"space user\", is the build ok");
        assert_eq!(
            editable_parts(&message),
            vec![
                Part::Text("Hello ".into()),
                Part::Mention { text: "@bob".into(), name: "Bob".into() },
                Part::Text(" and ".into()),
                Part::Mention { text: "@\"space user\"".into(), name: "Space User".into() },
                Part::Text(", is the build ok".into()),
            ]
        );
    }

    #[test]
    fn a_draft_gives_its_tokens_back() {
        let mentions = vec![DraftMention { text: "@bob".into(), name: "Bob".into() }, DraftMention { text: "@bobby".into(), name: "Bobby".into() }];
        let parts = vec![Part::Text("hi ".into()), Part::Mention { text: "@bob".into(), name: "Bob".into() }, Part::Text(", and @bobby. mail@bob.com @bobx".into())];
        let text = text_of(&parts);
        assert_eq!(text, "hi @bob, and @bobby. mail@bob.com @bobx");
        assert_eq!(
            parts_of(&text, &mentions),
            vec![
                Part::Text("hi ".into()),
                Part::Mention { text: "@bob".into(), name: "Bob".into() },
                Part::Text(", and ".into()),
                Part::Mention { text: "@bobby".into(), name: "Bobby".into() },
                Part::Text(". mail@bob.com @bobx".into()),
            ]
        );
        assert_eq!(parts_of("@bob", &mentions), vec![Part::Mention { text: "@bob".into(), name: "Bob".into() }]);
        assert_eq!(parts_of("plain", &[]), vec![Part::Text("plain".into())]);
        assert_eq!(mentions_of(&parts_of(&text, &mentions)).len(), 2);
    }

    #[test]
    fn a_draft_reads_with_names() {
        let mentions = vec![DraftMention { text: "@alice".into(), name: "Alice Ahl".into() }];
        assert_eq!(readable_text(&parts_of("Hi @alice, and mail@alice.com", &mentions)), "Hi @Alice Ahl, and mail@alice.com");
        assert_eq!(readable_text(&parts_of("Hi @bob", &mentions)), "Hi @bob", "typed by hand, no name known");
    }

    #[test]
    fn the_mention_list_leaves_oneself_out() {
        let suggestion = |id: &str, source: &str| -> talk_api::chat::MentionSuggestion {
            serde_json::from_value(serde_json::json!({ "id": id, "label": id, "source": source })).unwrap()
        };
        let choices = mention_choices(vec![suggestion("alice", "users"), suggestion("bob", "users"), suggestion("alice", "guests"), suggestion("all", "calls")], &crate::store::identities::Own::user("alice"));
        let ids: Vec<(String, String)> = choices.into_iter().map(|choice| (choice.id, choice.source)).collect();
        assert_eq!(ids, [("bob".into(), "users".into()), ("alice".into(), "guests".into()), ("all".into(), "calls".into())]);
        // One's other account in a federated pair's conversation is left out too, a stranger of its server is not.
        let own = crate::store::identities::Own { user_id: "alice".into(), cloud_id: "alice@work.example.com".into(), others: vec!["ali@home.example.org".into()] };
        let choices = mention_choices(vec![suggestion("ali@http://home.example.org", "federated_users"), suggestion("bo@home.example.org", "federated_users")], &own);
        assert_eq!(choices.into_iter().map(|choice| choice.id).collect::<Vec<_>>(), ["bo@home.example.org"]);
    }

    #[test]
    fn the_mention_list_looks_up_the_word_after_an_at() {
        assert_eq!(mention_query("hi @al").as_deref(), Some("al"));
        assert_eq!(mention_query("@").as_deref(), Some(""));
        assert_eq!(mention_query("line\n@bo").as_deref(), Some("bo"));
        assert_eq!(mention_query("mail@host"), None);
        assert_eq!(mention_query("@al ice"), None);
        assert_eq!(mention_query("no at"), None);
        assert_eq!(mention_query(&format!("@{}", "a".repeat(40))), None);
    }

    #[test]
    fn text_put_in_keeps_words_apart() {
        assert_eq!(spaced(Some('d'), "https://x"), " https://x");
        assert_eq!(spaced(Some(' '), "x"), "x");
        assert_eq!(spaced(None, "x"), "x");
    }

    #[test]
    fn return_sends_the_files_then_the_text_and_ends_the_reply() {
        let mut context = Context::default();
        context.start_reply(5, "Bob: hi".into());
        assert_eq!(context.bar().as_deref(), Some("Replying to Bob: hi"));
        assert_eq!(context.submit("  ", false), Submission { shelf: false, files_reply_to: None, files_reply_from: None, text: Submit::Nothing });
        assert_eq!(context.reply_to(), Some(5), "nothing sent keeps the reply");
        assert_eq!(context.submit("  ", true), Submission { shelf: true, files_reply_to: Some(5), files_reply_from: None, text: Submit::Nothing });
        assert_eq!(context, Context::default(), "the files took the reply");
        context.start_reply(5, "Bob: hi".into());
        assert_eq!(
            context.submit(" yes ", true),
            Submission { shelf: true, files_reply_to: Some(5), files_reply_from: None, text: Submit::Send { text: "yes".into(), reply_to: None, reply_from: None } },
            "the reply goes with the first file"
        );
        context.start_reply(5, "Bob: hi".into());
        assert_eq!(context.submit(" yes ", false), Submission { shelf: false, files_reply_to: None, files_reply_from: None, text: Submit::Send { text: "yes".into(), reply_to: Some(5), reply_from: None } });
        assert_eq!(context, Context::default());

        // A private reply carries its group conversation, with the text or with the first file.
        context.start_private_reply(7, "group".into(), "Bob: hi".into());
        assert_eq!(context.bar().as_deref(), Some("Replying privately to Bob: hi"));
        assert_eq!(
            context.submit(" yes ", false),
            Submission { shelf: false, files_reply_to: None, files_reply_from: None, text: Submit::Send { text: "yes".into(), reply_to: Some(7), reply_from: Some("group".into()) } }
        );
        context.start_private_reply(7, "group".into(), "Bob: hi".into());
        assert_eq!(context.submit("", true), Submission { shelf: true, files_reply_to: Some(7), files_reply_from: Some("group".into()), text: Submit::Nothing });
        context.start_private_reply(7, "group".into(), "Bob: hi".into());
        context.start_reply(5, "Bob: hi".into());
        assert_eq!(context.reply_from(), None, "an ordinary reply is no private one");
        context.clear();

        context.start_edit(9);
        assert_eq!(context.bar().as_deref(), Some("Editing message"));
        assert_eq!(context.draft(&[Part::Text("x".into())]), None, "an edit is no draft");
        assert_eq!(context.submit("fixed", true), Submission { shelf: false, files_reply_to: None, files_reply_from: None, text: Submit::Edit { id: 9, text: "fixed".into() } });
    }

    #[test]
    fn escape_ends_the_list_then_the_shelf_then_the_reply() {
        let mut context = Context::default();
        assert_eq!(escape(false, false, &context), Escape::Nothing);
        context.start_edit(3);
        assert_eq!(escape(true, true, &context), Escape::Mentions);
        assert_eq!(escape(false, true, &context), Escape::Shelf);
        assert_eq!(escape(false, false, &context), Escape::Context);
        assert!(context.clear(), "the edit's text goes too");
        context.start_reply(4, String::new());
        assert!(!context.clear());
    }

    #[test]
    fn a_draft_keeps_the_reply_and_its_tokens() {
        let mut context = Context::default();
        context.start_reply(5, String::new());
        assert_eq!(context.bar().as_deref(), Some("Replying to an earlier message"));
        assert!(context.name_reply(5, "Bob: hi".into()));
        assert!(!context.name_reply(5, "again".into()));
        let parts = vec![Part::Mention { text: "@bob".into(), name: "Bob".into() }, Part::Text(" see this".into())];
        let draft = context.draft(&parts).unwrap();
        assert_eq!((draft.text.as_str(), draft.reply_to, draft.reply_label.as_deref()), ("@bob see this", Some(5), Some("Bob: hi")));
        let (restored, restored_parts) = Context::from_draft(&draft);
        assert_eq!((restored, restored_parts), (context.clone(), parts.clone()));
        // A private reply's draft keeps where the message replied to is.
        context.start_private_reply(7, "group".into(), "Bob: hi".into());
        let draft = context.draft(&parts).unwrap();
        assert_eq!((draft.reply_to, draft.reply_from.as_deref()), (Some(7), Some("group")));
        assert_eq!(Context::from_draft(&draft).0, context);
    }

    #[test]
    fn up_finds_ones_own_last_message() {
        let mut own = message("mine", serde_json::json!([]));
        own.id = 1;
        let mut other = message("theirs", serde_json::json!([]));
        other.id = 2;
        other.actor_id = "bob".into();
        // One's own file after it: passed over, as editing it would turn the file into its name.
        let mut file = message("{file}", serde_json::json!({ "file": { "type": "file", "id": "12", "name": "notes.txt", "path": "Talk/notes.txt" } }));
        file.id = 3;
        assert!(!file.files().is_empty());
        let items = vec![Item::Message(Box::new(own)), Item::Message(Box::new(other)), Item::Message(Box::new(file))];
        assert_eq!(last_own_message(&items, &crate::store::identities::Own::user("alice")).map(|message| message.id), Some(1));
        assert!(last_own_message(&items, &crate::store::identities::Own::user("carol")).is_none());
    }

    #[test]
    fn emphasis_wraps_the_selection_and_keeps_it_selected() {
        assert_eq!((Emphasis::Bold.mark(), Emphasis::Italic.mark(), Emphasis::Strikethrough.mark()), ("**", "*", "~~"));
        // "see you" with "you" (4 to 7) selected: "see **you**", "you" still selected.
        assert_eq!(Emphasis::Bold.selection_after(4, 7), (6, 9));
        assert_eq!(Emphasis::Italic.selection_after(0, 0), (1, 1), "the caret between the marks");
        assert_eq!(Emphasis::Strikethrough.selection_after(2, 5), (4, 7));
    }

    /// The text each span covers.
    fn unchecked(text: &str) -> Vec<String> {
        let characters: Vec<char> = text.chars().collect();
        unchecked_spans(text).into_iter().map(|span| characters[span].iter().collect()).collect()
    }

    #[test]
    fn spell_checking_leaves_mentions_links_code_and_shortcodes_alone() {
        assert_eq!(unchecked("Ask @anna and @\"jens hansen\" about it"), ["@anna", "@\"jens hansen\""]);
        assert_eq!(unchecked("See https://exmaple.org/a_b, or www.nxtcld.dk and mail jo@exmaple.dk"), ["https://exmaple.org/a_b,", "www.nxtcld.dk", "jo@exmaple.dk"]);
        assert_eq!(unchecked("Run `cargo tset` then ``a ` b`` now"), ["`cargo tset`", "``a ` b``"]);
        assert_eq!(unchecked("Code:\n```rust\nfn mian() {}\n```\nDone"), ["```rust\nfn mian() {}\n```"]);
        assert_eq!(unchecked("Typing ```\nlet x"), ["```\nlet x"], "a fence not closed yet runs to the end");
        assert_eq!(unchecked("A lone ` backtick"), Vec::<String>::new());
        assert_eq!(unchecked("Grat :thumbsup: and :+1: but not Note: this or :two words:"), [":thumbsup:", ":+1:"]);
        assert_eq!(unchecked("Æblé @øjvind"), ["@øjvind"]);
        // Character ranges, not bytes, as a text view counts.
        let span = unchecked_spans("Æø @bo").into_iter().next().unwrap();
        assert_eq!((span.start, span.end), (3, 6));
    }
}
