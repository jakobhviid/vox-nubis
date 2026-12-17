//! One conversation, driven against the server: the [`Timeline`] fed by history and waiting, the outbox sent in
//! order, attachments uploaded, edits, deletions, reactions and the read marker sent, and link previews resolved.
//!
//! A session does one thing at a time and holds no task of its own: the app (or a test) calls
//! [`ChatSession::wait_for_new`] in a loop and the other methods as the person acts. Each method returns what it
//! changed ([`Applied`]), so the app redraws only that.

use crate::links::{preview_links, PreviewCache, PreviewState};
use crate::timeline::{Applied, OutgoingContent, OutgoingState, Timeline};
use std::time::Duration;
use talk_api::capabilities::TalkCapabilities;
use talk_api::chat::{ChatPage, SendMessage};
use talk_api::files::{AttachTarget, AttachmentMeta};
use talk_api::Client;

/// How many recent messages are checked for unconfirmed messages' echoes before they are sent again.
const ECHO_CHECK_LIMIT: u32 = 100;

pub struct ChatSession {
    client: Client,
    token: String,
    user_id: String,
    talk: TalkCapabilities,
    timeline: Timeline,
    previews: PreviewCache,
    reference_api: bool,
}

/// What sending the next message came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    /// Nothing to send, or the queue waits on an unconfirmed message.
    Idle,
    /// Sent and confirmed by the server's answer.
    Sent { reference_id: String, message_id: i64 },
    /// The connection failed: the message is unconfirmed until the server's recent messages are checked.
    Unconfirmed { reference_id: String },
    /// The server refused it; it stays in the outbox, marked failed.
    Failed { reference_id: String, reason: String },
}

impl ChatSession {
    pub fn new(client: Client, talk: TalkCapabilities, reference_api: bool, user_id: &str, token: &str) -> Self {
        Self {
            client,
            token: token.to_string(),
            user_id: user_id.to_string(),
            talk,
            timeline: Timeline::new(),
            previews: PreviewCache::default(),
            reference_api,
        }
    }

    pub fn token(&self) -> &str {
        &self.token
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timeline
    }

    pub fn timeline_mut(&mut self) -> &mut Timeline {
        &mut self.timeline
    }

    /// The newest messages, to open the conversation with.
    pub async fn load_latest(&mut self, limit: u32) -> talk_api::Result<Applied> {
        let page = self.client.history(&self.token, None, limit).await?;
        Ok(self.timeline.apply_history(page, limit as usize))
    }

    /// An older page, as the person scrolls up. Nothing when there is no more.
    pub async fn load_older(&mut self, limit: u32) -> talk_api::Result<Applied> {
        if !self.timeline.has_older() {
            return Ok(Applied::default());
        }
        let page = self.client.history(&self.token, self.timeline.older_offset(), limit).await?;
        Ok(self.timeline.apply_history(page, limit as usize))
    }

    /// Waits up to `wait` for new messages and applies them. Call it in a loop while the conversation is open.
    pub async fn wait_for_new(&mut self, wait: Duration) -> talk_api::Result<Applied> {
        let after = match self.timeline.newest_seen() {
            Some(after) => after,
            None => return self.load_latest(50).await,
        };
        let page = self.client.wait_for_messages(&self.token, after, self.timeline.last_common_read(), wait, 100).await?;
        Ok(self.timeline.apply_new(page))
    }

    /// Queues a text message and returns its reference id; [`ChatSession::send_next`] sends it.
    pub fn queue_text(&mut self, text: &str, reply_to: Option<i64>, silent: bool) -> String {
        self.timeline.queue(OutgoingContent::Text(text.to_string()), reply_to, silent, crate::now_seconds())
    }

    /// Queues a file; `source` is the app's handle on it, and [`ChatSession::send_file`] sends it with its bytes.
    pub fn queue_file(&mut self, name: &str, source: &str, size: Option<u64>, caption: Option<String>, reply_to: Option<i64>) -> String {
        self.timeline.queue(
            OutgoingContent::File { name: name.to_string(), source: source.to_string(), size, caption },
            reply_to,
            false,
            crate::now_seconds(),
        )
    }

    /// Settles unconfirmed messages first: looks for their echoes in the recent messages, and queues again only
    /// those not there. Then sends the next queued text message, if any. Files go through
    /// [`ChatSession::send_file`], as their bytes come from the app.
    pub async fn send_next(&mut self) -> talk_api::Result<SendOutcome> {
        self.settle_unconfirmed().await?;
        let Some(next) = self.timeline.next_to_send().cloned() else { return Ok(SendOutcome::Idle) };
        let OutgoingContent::Text(text) = &next.content else { return Ok(SendOutcome::Idle) };
        if text.chars().count() > self.talk.chat.max_length {
            let reason = format!("longer than the server's limit of {} characters", self.talk.chat.max_length);
            self.timeline.set_state(&next.reference_id, OutgoingState::Failed { reason: reason.clone() });
            return Ok(SendOutcome::Failed { reference_id: next.reference_id, reason });
        }
        self.timeline.set_state(&next.reference_id, OutgoingState::Sending);
        let message = SendMessage {
            message: text.clone(),
            reply_to: next.reply_to,
            reference_id: Some(next.reference_id.clone()),
            silent: next.silent && self.talk.has("silent-send"),
        };
        match self.client.send_message(&self.token, &message).await {
            Ok(sent) => {
                let message_id = sent.id;
                self.timeline.apply_message(sent);
                Ok(SendOutcome::Sent { reference_id: next.reference_id, message_id })
            }
            Err(error) => Ok(self.after_failure(&next.reference_id, &error)),
        }
    }

    /// Sends a queued file with its bytes: uploads it and posts it. Its message arrives by waiting, as the share's
    /// answer is not a chat message; until then it stays pending, confirmed by its reference id.
    pub async fn send_file(&mut self, reference_id: &str, bytes: Vec<u8>) -> talk_api::Result<SendOutcome> {
        let Some(outgoing) = self.timeline.outbox().iter().find(|outgoing| outgoing.reference_id == reference_id).cloned() else {
            return Ok(SendOutcome::Idle);
        };
        let OutgoingContent::File { name, caption, .. } = &outgoing.content else { return Ok(SendOutcome::Idle) };
        if !self.talk.attachments.allowed {
            let reason = "the server does not allow attachments for this account".to_string();
            self.timeline.set_state(reference_id, OutgoingState::Failed { reason: reason.clone() });
            return Ok(SendOutcome::Failed { reference_id: reference_id.to_string(), reason });
        }
        self.timeline.set_state(reference_id, OutgoingState::Sending);
        let target = AttachTarget {
            token: &self.token,
            user_id: &self.user_id,
            folder: &self.talk.attachments.folder,
            conversation_subfolders: self.talk.attachments.conversation_subfolders,
        };
        let meta = AttachmentMeta {
            reference_id: reference_id.to_string(),
            caption: caption.clone().filter(|_| self.talk.has("media-caption")),
            reply_to: outgoing.reply_to,
            silent: outgoing.silent,
            message_type: None,
        };
        match self.client.attach_file(&target, name, bytes, &meta).await {
            // Posted: the echo confirms it. Marked unconfirmed meanwhile, so nothing overtakes it.
            Ok(_) => {
                self.timeline.set_state(reference_id, OutgoingState::Unconfirmed);
                Ok(SendOutcome::Unconfirmed { reference_id: reference_id.to_string() })
            }
            Err(error) => Ok(self.after_failure(reference_id, &error)),
        }
    }

    fn after_failure(&mut self, reference_id: &str, error: &talk_api::Error) -> SendOutcome {
        if error.is_transient() {
            self.timeline.set_state(reference_id, OutgoingState::Unconfirmed);
            SendOutcome::Unconfirmed { reference_id: reference_id.to_string() }
        } else {
            let reason = error.to_string();
            self.timeline.set_state(reference_id, OutgoingState::Failed { reason: reason.clone() });
            SendOutcome::Failed { reference_id: reference_id.to_string(), reason }
        }
    }

    /// Looks for unconfirmed messages' echoes among the recent messages; those not found go back in the queue.
    async fn settle_unconfirmed(&mut self) -> talk_api::Result<()> {
        if self.timeline.unconfirmed().is_empty() {
            return Ok(());
        }
        let recent = self.client.history(&self.token, None, ECHO_CHECK_LIMIT).await?;
        self.timeline.apply_new(ChatPage { messages: recent.messages.into_iter().rev().collect(), last_given: None, last_common_read: None });
        // Files are confirmed by their echo alone: a file posted a moment ago may not show yet, and uploading it
        // twice is worse than waiting. Only text goes back in the queue.
        let unconfirmed_texts: Vec<String> = self
            .timeline
            .unconfirmed()
            .iter()
            .filter(|outgoing| matches!(outgoing.content, OutgoingContent::Text(_)))
            .map(|outgoing| outgoing.reference_id.clone())
            .collect();
        for reference_id in unconfirmed_texts {
            self.timeline.set_state(&reference_id, OutgoingState::Queued);
        }
        Ok(())
    }

    /// Edits a message; the timeline shows the edit at once.
    pub async fn edit(&mut self, message_id: i64, text: &str) -> talk_api::Result<Applied> {
        let change = self.client.edit_message(&self.token, message_id, text).await?;
        Ok(self.timeline.apply_message(change))
    }

    /// Deletes a message; the timeline shows it deleted at once.
    pub async fn delete(&mut self, message_id: i64) -> talk_api::Result<Applied> {
        let change = self.client.delete_message(&self.token, message_id).await?;
        Ok(self.timeline.apply_message(change))
    }

    /// Adds or takes back one's reaction. The timeline's counts follow from the reaction's system message, which
    /// waiting brings.
    pub async fn toggle_reaction(&mut self, message_id: i64, emoji: &str) -> talk_api::Result<()> {
        let mine = self.timeline.message(message_id).is_some_and(|message| message.reactions_self.iter().any(|own| own == emoji));
        if mine {
            self.client.unreact(&self.token, message_id, emoji).await?;
        } else {
            self.client.react(&self.token, message_id, emoji).await?;
        }
        Ok(())
    }

    /// Moves the read marker to the newest message shown, when the person has seen it.
    pub async fn mark_read(&mut self) -> talk_api::Result<()> {
        if let Some(newest) = self.timeline.newest_seen() {
            self.client.mark_read(&self.token, newest).await?;
        }
        Ok(())
    }

    /// The preview card for a message's link, resolving it on first ask. `None` for a message without one, or
    /// when the server has no reference API.
    pub async fn preview_for(&mut self, message_id: i64) -> talk_api::Result<Option<PreviewState>> {
        if !self.reference_api {
            return Ok(None);
        }
        let Some(message) = self.timeline.message(message_id) else { return Ok(None) };
        if message.is_system() || message.is_deleted() {
            return Ok(None);
        }
        let links = preview_links(&message.message);
        let Some(link) = links.first().cloned() else { return Ok(None) };
        let unknown = self.previews.claim_unknown(&links);
        if !unknown.is_empty() {
            match self.client.resolve_links(&unknown, unknown.len() as u32).await {
                Ok(resolved) => self.previews.settle(&unknown, resolved),
                Err(error) => {
                    self.previews.release(&unknown);
                    return Err(error);
                }
            }
        }
        Ok(self.previews.get(&link).cloned())
    }
}
