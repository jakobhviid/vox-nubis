//! The open conversation's composer on the Mac (ROADMAP.md, M3, step 6): the core's rules (`vox_core::composer`)
//! with the conversation's draft, its outbox and its mention list, for an `NSTextView` that draws mentions as tokens.
//!
//! **The rules stay in the core, shared with Linux:** what a reply or an edit is and what the bar says for it, what
//! Return sends (the pasted files first, a reply with what goes first), what Escape ends, the draft kept with the
//! reply it answers and its tokens' names, the word the mention list looks up, a message's text to edit, and Up in an
//! empty field. The bridge keeps the composer's [`Context`] beside the timeline, so the reply it names can be found
//! among the messages held, and sends what Return gives through the conversation's driver in order.
//!
//! **Files are the platform's references** ([`FileKeeper`]): the outbox keeps a security-scoped bookmark (or a file
//! the app wrote into its container), opened while it is read and released after, through restarts.

use talk_api::IntentTicket;
use std::sync::Arc;

use vox_core::composer::{self, Context, Escape, Part, Submit};
use vox_core::conversation::Command;
use vox_core::drafts::{DraftMention, DraftStore};
use vox_core::rows::held_messages;

use crate::timeline::{locked, Conversation, Inner};
use crate::{cancellable, BridgeError};

/// A piece of the composer's text: text, or a mention drawn as a token.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum ComposerPart {
    Text { text: String },
    /// `text` is what is sent (`@id`); `name` what the token shows.
    Mention { text: String, name: String },
}

impl From<Part> for ComposerPart {
    fn from(part: Part) -> Self {
        match part {
            Part::Text(text) => ComposerPart::Text { text },
            Part::Mention { text, name } => ComposerPart::Mention { text, name },
        }
    }
}

impl From<ComposerPart> for Part {
    fn from(part: ComposerPart) -> Self {
        match part {
            ComposerPart::Text { text } => Part::Text(text),
            ComposerPart::Mention { text, name } => Part::Mention { text, name },
        }
    }
}

fn to_core(parts: Vec<ComposerPart>) -> Vec<Part> {
    parts.into_iter().map(Part::from).collect()
}

fn to_bridge(parts: Vec<Part>) -> Vec<ComposerPart> {
    parts.into_iter().map(ComposerPart::from).collect()
}

/// A person the mention list offers.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MentionChoice {
    /// The user's id, for their picture (`source` `users`).
    pub id: String,
    pub name: String,
    /// `users`, `federated_users`, `groups`, `guests`, `calls` (everyone), and so on.
    pub source: String,
    /// What the token sends (`@id`, quoted where Talk needs it).
    pub text: String,
    /// A second line: an email address, a group's kind.
    pub details: Option<String>,
}

/// A file to send: the platform's reference to it ([`FileKeeper`]) and its name.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OutgoingFile {
    pub reference: String,
    pub name: String,
}

/// What Return did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Submitted {
    /// Nothing to send.
    Nothing,
    /// Files, text or both went into the outbox: the field empties and the view goes to the foot (unless the reply
    /// went into a thread open in place).
    Sent { into_open_thread: bool },
    /// An edit went: the field empties, and the view stays where the message is.
    Edited,
}

/// What Escape ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum EscapeAction {
    /// The mention list closes.
    Mentions,
    /// The pasted files are dropped.
    Shelf,
    /// The reply or the edit ends; `edit_text_goes`: the field empties, as an edit's text is not a draft.
    Context { edit_text_goes: bool },
    /// Nothing here: the key goes on.
    Nothing,
}

/// Where the outbox's files are read from on the Mac: a reference the app gave ([`OutgoingFile::reference`]) made a
/// path while it is read. Called on a thread that may wait. Its methods are not named `open`: uniffi writes that name
/// quoted into the C header, which then does not compile.
#[uniffi::export(with_foreign)]
pub trait FileKeeper: Send + Sync {
    /// The path to read the file at, until [`FileKeeper::release_file`]: a security-scoped bookmark resolved and its
    /// access started, or the app's own file.
    fn open_file(&self, reference: String) -> Result<String, BridgeError>;
    /// Reading it is done for now (sent, failed, or taken back).
    fn release_file(&self, reference: String);
    /// It was sent: what the app made for it (a pasted picture written into its container) may go.
    fn file_sent(&self, reference: String);
}

/// The core's `FileReferences` over Swift's keeper, and the bridge's own smaller copies in `outgoing`.
pub(crate) struct ForeignReferences {
    pub(crate) keeper: Arc<dyn FileKeeper>,
    pub(crate) outgoing: std::path::PathBuf,
}

impl vox_core::session::FileReferences for ForeignReferences {
    fn open(&self, reference: &str) -> std::io::Result<std::path::PathBuf> {
        self.keeper.open_file(reference.to_string()).map(std::path::PathBuf::from).map_err(|error| {
            // The kind Swift found (a file gone, a folder not allowed), for the core's words.
            let kind = match &error {
                BridgeError::Failed { kind, .. } => match vox_core::failure::Kind::from(*kind) {
                    vox_core::failure::Kind::Local(kind) => kind,
                    _ => std::io::ErrorKind::Other,
                },
                _ => std::io::ErrorKind::Other,
            };
            std::io::Error::new(kind, error.to_string())
        })
    }

    fn release(&self, reference: &str) {
        self.keeper.release_file(reference.to_string());
    }

    fn sent(&self, reference: &str) {
        // A smaller copy the bridge made is the bridge's to remove; the rest are Swift's.
        if !crate::settings::sent_copy_removed(reference, &self.outgoing) {
            self.keeper.file_sent(reference.to_string());
        }
    }
}

/// The word the mention list looks up for the text before the caret: the letters after an `@` that starts a word.
#[uniffi::export]
pub fn mention_query(before_caret: String) -> Option<String> {
    composer::mention_query(&before_caret)
}

/// The composer's parts as sent: mentions as their `@id`.
#[uniffi::export]
pub fn composer_text(parts: Vec<ComposerPart>) -> String {
    composer::text_of(&to_core(parts))
}

/// Text put in at the caret (a dropped link): a space before it where it would run on from a word. `before`: the
/// character before the caret, if any.
#[uniffi::export]
pub fn spaced_text(before: Option<String>, text: String) -> String {
    composer::spaced(before.and_then(|before| before.chars().last()), &text)
}

/// A draft's text made parts again by the mentions it kept (for checks; [`Conversation::restore_draft`] does it).
#[uniffi::export]
pub fn composer_parts(text: String, mentions: Vec<ComposerPart>) -> Vec<ComposerPart> {
    let mentions: Vec<DraftMention> = mentions
        .into_iter()
        .filter_map(|part| match part {
            ComposerPart::Mention { text, name } => Some(DraftMention { text, name }),
            ComposerPart::Text { .. } => None,
        })
        .collect();
    to_bridge(composer::parts_of(&text, &mentions))
}

impl Inner {
    fn key(&self) -> String {
        self.session.account.key()
    }

    /// The reply bar's name for a held message (`Alice: the text`).
    fn reply_label(&self, id: i64) -> Option<String> {
        let shown = locked(&self.shown);
        let label = held_messages(&shown.items).find(|message| message.id == id).map(|message| {
            vox_core::drafts::reply_label(&message.actor_display_name, &talk_api::rich::plain_text(&message.message, &message.message_parameters))
        });
        label
    }

    /// A reply kept without its name is named once its message is held: the bar changes, and the draft keeps it.
    pub(crate) fn name_reply(&self) {
        let Some(id) = locked(&self.composer).reply.as_ref().filter(|reply| reply.label.is_empty()).map(|reply| reply.id) else { return };
        let Some(label) = self.reply_label(id) else { return };
        let bar = {
            let mut context = locked(&self.composer);
            if !context.name_reply(id, label) {
                return;
            }
            if let Some(mut draft) = self.files.load(&self.key(), &self.token) {
                draft.reply_label = context.reply.as_ref().map(|reply| reply.label.clone());
                self.files.save(&self.key(), &self.token, &draft);
            }
            context.bar()
        };
        self.tell(crate::timeline::TimelineEvent::ComposerBar { bar });
    }

    fn in_open_thread(&self, id: i64) -> bool {
        use vox_core::rows::Item;
        locked(&self.shown).items.iter().any(|item| matches!(item, Item::Thread(thread) if thread.open && (thread.root == id || thread.held.iter().any(|message| message.id == id))))
    }
}

#[uniffi::export]
impl Conversation {
    /// What the bar above the field says (`Replying to Alice: ...`, `Editing message`); none while writing a new
    /// message.
    pub fn composer_bar(&self) -> Option<String> {
        locked(&self.inner.composer).bar()
    }

    /// The message a reply answers, if one is being written.
    pub fn replying_to(&self) -> Option<i64> {
        locked(&self.inner.composer).reply_to()
    }

    /// Whether an edit is being written.
    pub fn is_editing(&self) -> bool {
        locked(&self.inner.composer).editing.is_some()
    }

    /// Starts a reply to a message (held or not: one not held is named once it is).
    pub fn start_reply(&self, id: i64) {
        let label = self.inner.reply_label(id).unwrap_or_default();
        locked(&self.inner.composer).start_reply(id, label);
    }

    /// Reply Privately, in the one-to-one this conversation is (after [`Conversation::private_reply`] and
    /// [`crate::account::Account::one_to_one`]): a reply to message `message_id` of the group conversation `from`,
    /// named `label` in the bar ("Replying privately to Ben: ...").
    pub fn start_private_reply(&self, message_id: i64, from: String, label: String) {
        locked(&self.inner.composer).start_private_reply(message_id, from, label);
    }

    /// Reply in Thread: the reply goes to the thread's first message, which Talk puts in the thread.
    pub fn start_thread_reply(&self, root: i64, title: String) {
        locked(&self.inner.composer).start_thread_reply(root, &title);
        self.driver.send(Command::OpenThread { id: root, open: true });
    }

    /// Starts editing one's own message: its text as the field shows it, mentions as tokens. None when it is not held.
    pub fn start_edit(&self, id: i64) -> Option<Vec<ComposerPart>> {
        let parts = {
            let shown = locked(&self.inner.shown);
            let parts = held_messages(&shown.items).find(|message| message.id == id).map(composer::editable_parts);
            parts
        };
        locked(&self.inner.composer).start_edit(id);
        parts.map(to_bridge)
    }

    /// Up in an empty field: one's own last message, to edit ([`Conversation::start_edit`]).
    pub fn last_own_message(&self) -> Option<i64> {
        let shown = locked(&self.inner.shown);
        composer::last_own_message(&shown.items, &self.inner.own_user).map(|message| message.id)
    }

    /// Ends the reply or the edit (the bar's cross): whether it was an edit, whose text then leaves the field.
    pub fn end_context(&self) -> bool {
        locked(&self.inner.composer).clear()
    }

    /// Escape: what it ends, the first that applies. The bridge ends the reply or the edit itself; the list and the
    /// shelf are Swift's.
    pub fn escape(&self, mentions_open: bool, shelf_waiting: bool) -> EscapeAction {
        let mut context = locked(&self.inner.composer);
        match composer::escape(mentions_open, shelf_waiting, &context) {
            Escape::Mentions => EscapeAction::Mentions,
            Escape::Shelf => EscapeAction::Shelf,
            Escape::Context => EscapeAction::Context { edit_text_goes: context.clear() },
            Escape::Nothing => EscapeAction::Nothing,
        }
    }

    /// The kept draft: its reply becomes the composer's, and its text comes back as parts, tokens and all. None
    /// when nothing was kept.
    pub fn restore_draft(&self) -> Option<Vec<ComposerPart>> {
        // Beside another view of the conversation, the draft as that view last wrote it (ARCHITECTURE.md, "One
        // conversation in two places"); else the one kept.
        let draft = self.driver.draft().or_else(|| self.inner.files.load(&self.inner.key(), &self.inner.token))?;
        let (context, parts) = Context::from_draft(&draft);
        *locked(&self.inner.composer) = context;
        self.inner.name_reply();
        Some(to_bridge(parts))
    }

    /// Keeps what is typed as the conversation's draft, with the reply it answers (not while editing), and tells the
    /// list, whose row shows it, and the conversation's other view, whose composer follows
    /// ([`crate::timeline::TimelineEvent::Draft`]).
    pub fn save_draft(&self, parts: Vec<ComposerPart>) {
        let Some(draft) = locked(&self.inner.composer).draft(&to_core(parts)) else { return };
        let before = self.inner.files.load(&self.inner.key(), &self.inner.token);
        if before.as_ref() == Some(&draft) || (before.is_none() && draft.is_empty()) {
            return;
        }
        self.inner.files.save(&self.inner.key(), &self.inner.token, &draft);
        self.driver.set_draft(draft);
        self.inner.account.list_touched();
    }

    /// Return: the pasted files (sent first, the first carrying a reply), then the text as a new message or the edit,
    /// into the outbox in that order. The draft is emptied, but for an edit, after which it comes back
    /// ([`Conversation::restore_draft`]).
    pub fn submit(&self, parts: Vec<ComposerPart>, files: Vec<OutgoingFile>) -> Submitted {
        let text = composer::text_of(&to_core(parts));
        let submission = locked(&self.inner.composer).submit(&text, !files.is_empty());
        let mut sent = false;
        let mut thread_reply = None;
        if submission.shelf {
            for (at, file) in files.into_iter().enumerate() {
                let (reply_to, reply_from) = if at == 0 { (submission.files_reply_to, submission.files_reply_from.clone()) } else { (None, None) };
                thread_reply = thread_reply.or(reply_to);
                self.driver.send(Command::SendFile { source: file.reference, name: file.name, reply_to, reply_from });
                sent = true;
            }
        }
        let outcome = match submission.text {
            Submit::Nothing if sent => Submitted::Sent { into_open_thread: thread_reply.is_some_and(|id| self.inner.in_open_thread(id)) },
            Submit::Nothing => return Submitted::Nothing,
            Submit::Edit { id, text } => {
                self.driver.send(Command::Edit { id, text });
                Submitted::Edited
            }
            Submit::Send { text, reply_to, reply_from } => {
                self.send_reply(text, reply_to, reply_from);
                let reply_to = reply_to.or(thread_reply);
                Submitted::Sent { into_open_thread: reply_to.is_some_and(|id| self.inner.in_open_thread(id)) }
            }
        };
        // An edit leaves the draft of a new message as it was kept, to come back after it.
        if outcome != Submitted::Edited {
            self.save_draft(Vec::new());
        }
        self.driver.typed(false);
        outcome
    }

    /// Files chosen with the + button or dropped: sent at once, as choosing is the act of sending, the first taking
    /// the reply being written, which then ends (the app saves the draft again, without it). Whether the view goes to
    /// the foot.
    pub fn send_files(&self, files: Vec<OutgoingFile>) -> bool {
        let (reply_to, reply_from) = {
            let mut context = locked(&self.inner.composer);
            if context.editing.is_some() {
                (None, None)
            } else {
                let reply = (context.reply_to(), context.reply_from());
                context.clear();
                reply
            }
        };
        for (at, file) in files.into_iter().enumerate() {
            self.inner.account.came_back(&self.inner.token);
            let (reply_to, reply_from) = if at == 0 { (reply_to, reply_from.clone()) } else { (None, None) };
            self.driver.send(Command::SendFile { source: file.reference, name: file.name, reply_to, reply_from });
        }
        !reply_to.is_some_and(|id| self.inner.in_open_thread(id))
    }

    /// A recorded voice message (`vox_core::voice_recording`, the app's own file in `file.reference`): sent at once as
    /// Talk's voice message, taking the reply being written, which then ends, as a chosen file does. Whether the view
    /// goes to the foot.
    pub fn send_voice_message(&self, file: OutgoingFile) -> bool {
        let (reply_to, reply_from) = {
            let mut context = locked(&self.inner.composer);
            if context.editing.is_some() {
                (None, None)
            } else {
                let reply = (context.reply_to(), context.reply_from());
                context.clear();
                reply
            }
        };
        self.inner.account.came_back(&self.inner.token);
        self.driver.send(Command::SendVoiceMessage { source: file.reference, name: file.name, reply_to, reply_from });
        !reply_to.is_some_and(|id| self.inner.in_open_thread(id))
    }

    /// The people `query` (the word after `@`) matches here, for the mention list, oneself left out.
    pub async fn mention_choices(&self, query: String) -> Result<Vec<MentionChoice>, BridgeError> {
        let (client, token, own_user) = (self.inner.session.client.clone(), self.inner.token.clone(), self.inner.own_user.clone());
        cancellable(None, async move {
            let suggestions = client.mention_suggestions(&token, &query, 8).await?;
            Ok(composer::mention_choices(suggestions, &own_user)
                .into_iter()
                .map(|suggestion| MentionChoice { text: suggestion.mention_text(), id: suggestion.id, name: suggestion.label, source: suggestion.source, details: suggestion.details })
                .collect())
        })
        .await
    }

    /// Send Later: the text scheduled on the server for `send_at` (seconds since 1970), replying where a reply is
    /// being written. Once the server has it, the reply ends and the draft empties; the field is Swift's to empty.
    pub async fn send_later(&self, parts: Vec<ComposerPart>, send_at: i64) -> Result<(), BridgeError> {
        // A menu or sheet left open past the time chosen (`vox_core::send_later`).
        if let Some(why) = vox_core::send_later::refusal(send_at, vox_core::now_seconds()) {
            return Err(crate::scheduled::refused(why));
        }
        let text = composer::text_of(&to_core(parts)).trim().to_string();
        // A private reply's quote is of another conversation, which a scheduled message cannot carry: its text goes
        // alone (ROADMAP.md).
        let reply_to = {
            let context = locked(&self.inner.composer);
            context.reply_to().filter(|_| context.reply_from().is_none())
        };
        let (client, token) = (self.inner.session.client.clone(), self.inner.token.clone());
        let message = talk_api::scheduled::NewScheduledMessage { message: text, send_at, reply_to, ..Default::default() };
        cancellable(None, async move {
            client.schedule_message(&IntentTicket::person(), &token, &message).await?;
            Ok(())
        })
        .await?;
        locked(&self.inner.composer).clear();
        self.save_draft(Vec::new());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_cross_both_ways() {
        let parts = vec![ComposerPart::Text { text: "hi ".into() }, ComposerPart::Mention { text: "@bob".into(), name: "Bob".into() }];
        assert_eq!(composer_text(parts.clone()), "hi @bob");
        assert_eq!(composer_parts("hi @bob".into(), parts.clone()), parts);
        assert_eq!(mention_query("hi @bo".into()).as_deref(), Some("bo"));
        assert_eq!(spaced_text(Some("x".into()), "y".into()), " y");
    }
}
