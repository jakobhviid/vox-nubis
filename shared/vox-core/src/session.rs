//! One conversation, driven against the server: the [`Timeline`] fed by history and waiting, the outbox sent in
//! order, attachments uploaded, edits, deletions, reactions and the read marker sent, and link previews resolved.
//!
//! A session does one thing at a time and holds no task of its own: the app (or a test) calls
//! [`ChatSession::wait_for_new`] in a loop and the other methods as the person acts. Each method returns what it
//! changed ([`Applied`]), so the app redraws only that.

use talk_api::IntentTicket;
use crate::links::{preview_links, PreviewCache, PreviewState};
use crate::timeline::{Applied, Gap, GapEdge, OutgoingContent, OutgoingState, Timeline};
use std::time::Duration;
use talk_api::capabilities::TalkCapabilities;
use talk_api::chat::{ChatPage, SendMessage};
use talk_api::conversations::Conversation;
use talk_api::files::{AttachFailure, AttachTarget, AttachmentMeta};
use talk_api::Client;
use crate::i18n::{fill, tr, tr_n};

/// How many messages more than a cached run holds are asked for when it is asked for again: the server's events in it
/// (reactions, edits) count in the page without showing.
const REFRESH_MARGIN: u32 = 20;
/// How many recent messages are checked for unconfirmed messages' echoes before they are sent again.
const ECHO_CHECK_LIMIT: u32 = 100;
/// How long a posted file may wait for its echo before it is shown failed.
const UNCONFIRMED_FILE_SECONDS: i64 = 120;
/// How many times a file whose upload broke off on the way (the connection lost mid-file, not refused at the start)
/// goes again by itself before it is shown failed, so a file a link always drops is not sent round for good.
const UPLOAD_RETRIES: u32 = 3;

/// Where the outbox's files are read from (SPEC.md, "Sending"): a file waits in the outbox as the platform's own
/// reference to it (`OutgoingContent::File`'s `source`), kept through restarts, and is read when its turn comes. On
/// Linux the reference is the file's path ([`PathReferences`]). In the Mac's sandbox a path alone is not readable after
/// a restart, so there it is a security-scoped bookmark, which the platform resolves and holds open while the file is
/// read.
pub trait FileReferences: Send + Sync {
    /// Makes a kept reference readable: the path to read it at, until [`FileReferences::release`].
    fn open(&self, reference: &str) -> std::io::Result<std::path::PathBuf>;
    /// Reading it is done (sent, failed, or taken back).
    fn release(&self, _reference: &str) {}
}

/// References that are paths: Linux's.
pub struct PathReferences;

impl FileReferences for PathReferences {
    fn open(&self, reference: &str) -> std::io::Result<std::path::PathBuf> {
        Ok(std::path::PathBuf::from(reference))
    }
}

/// Opens a queued file by its reference ([`SendOutcome::NeedsFile`]'s `source`), for
/// [`ChatSession::send_file_stream`]: the file and its size. [`FileReferences::release`] it once sent.
pub async fn open_file(files: &dyn FileReferences, source: &str) -> std::io::Result<(tokio::fs::File, u64)> {
    let path = files.open(source)?;
    let file = tokio::fs::File::open(path).await?;
    let size = file.metadata().await?.len();
    Ok((file, size))
}

pub struct ChatSession {
    client: Client,
    token: String,
    user_id: String,
    talk: TalkCapabilities,
    timeline: Timeline,
    previews: PreviewCache,
    reference_api: bool,
    /// Link previews looked up from this computer where the server gave none (`set_local_previews`), and the links
    /// already looked up so.
    local_previews: bool,
    looked_up: std::collections::HashSet<String>,
    /// Files whose upload broke off on the way, and how often ([`UPLOAD_RETRIES`]).
    upload_retries: std::collections::HashMap<String, u32>,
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
    /// Nothing of it reached the server (the connection was refused, the server's name did not resolve): it waits
    /// its turn again, and goes by itself once the connection is back.
    Waiting { reference_id: String },
    /// The server refused it; it stays in the outbox, marked failed.
    Failed { reference_id: String, reason: String },
    /// The next message is a file: the app reads it (`source`, its own handle) and calls [`ChatSession::send_file`].
    NeedsFile { reference_id: String, source: String },
}

/// A queued file on its way ([`ChatSession::begin_upload`]): everything its upload needs, owned, so it runs beside the
/// session.
pub struct Upload {
    client: Client,
    token: String,
    user_id: String,
    folder: String,
    conversation_subfolders: bool,
    name: String,
    meta: AttachmentMeta,
}

impl Upload {
    /// Uploads the file from a stream of `size` bytes, chunked when large, calling `progress` as it goes, and posts it.
    /// A failure says whether it was posting the message ([`AttachFailure::posting`]).
    pub async fn run<R, P>(self, reader: R, size: u64, progress: P) -> Result<(), AttachFailure>
    where
        R: tokio::io::AsyncRead + Unpin + Send,
        P: FnMut(talk_api::files::Transfer) + Send,
    {
        let target = AttachTarget { token: &self.token, user_id: &self.user_id, folder: &self.folder, conversation_subfolders: self.conversation_subfolders };
        self.client.attach_stream_staged(&IntentTicket::person(), &target, &self.name, reader, size, &self.meta, progress).await.map(|_| ())
    }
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
            local_previews: false,
            looked_up: Default::default(),
            upload_retries: Default::default(),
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

    /// The newest messages, to open the conversation with ([`Timeline::apply_latest`]). The runs the cache kept
    /// besides the newest are asked for again then, once each, so what shows is what the server has
    /// ([`ChatSession::refresh_cached`]).
    pub async fn load_latest(&mut self, limit: u32) -> talk_api::Result<Applied> {
        let page = self.client.history(&self.token, None, limit).await?;
        let mut applied = self.timeline.apply_latest(page, limit as usize);
        let refreshed = self.refresh_cached().await;
        applied.added.extend(refreshed.added);
        applied.changed.extend(refreshed.changed);
        applied.removed.extend(refreshed.removed);
        Ok(applied)
    }

    /// Asks again for each run from the cache that no page has reached ([`Timeline::stale_runs`]): one history page
    /// before the id after its newest, as many as it holds and a few more (the server's events, a reaction say,
    /// count in a page without showing). One that fails stays as the cache had it, and is asked for at the next
    /// opening.
    pub async fn refresh_cached(&mut self) -> Applied {
        let mut applied = Applied::default();
        for (to, held) in self.timeline.stale_runs() {
            let limit = (held as u32 + REFRESH_MARGIN).min(talk_api::chat::MAX_LIMIT);
            match self.client.history(&self.token, Some(to.saturating_add(1)), limit).await {
                Ok(page) => {
                    let refreshed = self.timeline.apply_refresh(page, to, limit as usize);
                    applied.added.extend(refreshed.added);
                    applied.changed.extend(refreshed.changed);
                    applied.removed.extend(refreshed.removed);
                }
                Err(error) => {
                    eprintln!("vox-nubis: a cached run was not asked for again: {error}");
                    break;
                }
            }
        }
        applied
    }

    /// An older page, as the person scrolls up. Nothing when there is no more.
    pub async fn load_older(&mut self, limit: u32) -> talk_api::Result<Applied> {
        if !self.timeline.has_older() {
            return Ok(Applied::default());
        }
        let page = self.client.history(&self.token, self.timeline.older_offset(), limit).await?;
        Ok(self.timeline.apply_history(page, limit as usize))
    }

    /// Opens the timeline around a message it does not hold (a search hit, a pinned message, a quote's original):
    /// the newest messages first if none are loaded, then up to `limit` messages each side of it, as a run of their own
    /// with a gap to the newer ones where they do not meet ([`Timeline::apply_context`]). `None` when the server cannot
    /// (no `chat-get-context`); nothing to do when the message is held already.
    pub async fn load_around(&mut self, message_id: i64, limit: u32) -> talk_api::Result<Option<Applied>> {
        if !self.talk.has("chat-get-context") {
            return Ok(None);
        }
        if self.timeline.newest_seen().is_none() {
            self.load_latest(limit).await?;
        }
        if self.timeline.message(message_id).is_some() {
            return Ok(Some(Applied::default()));
        }
        let limit = limit.min(talk_api::chat::MAX_CONTEXT);
        let page = self.client.message_context(&self.token, message_id, limit).await?;
        Ok(Some(self.timeline.apply_context(page, message_id, limit as usize)))
    }

    /// Fills a gap by a page from one side, as the person scrolls into it ([`Timeline::apply_gap`]). Nothing when it is
    /// gone already.
    pub async fn fill_gap(&mut self, gap: Gap, edge: GapEdge, limit: u32) -> talk_api::Result<Applied> {
        if !self.timeline.gaps().contains(&gap) {
            return Ok(Applied::default());
        }
        let page = match edge {
            GapEdge::Older => self.client.messages_after(&self.token, gap.after, limit).await?,
            GapEdge::Newer => self.client.history(&self.token, Some(gap.before), limit).await?,
        };
        Ok(self.timeline.apply_gap(page, gap, edge, limit as usize))
    }

    /// Opens a thread under its first message, fetching its replies when fewer are held than it has, or closes it.
    pub async fn set_thread_open(&mut self, thread_id: i64, open: bool) -> talk_api::Result<Applied> {
        self.timeline.set_thread_open(thread_id, open);
        if !open || !self.timeline.thread_wants_replies(thread_id) {
            return Ok(Applied::default());
        }
        let page = self.client.thread_history(&self.token, thread_id, None, crate::timeline::INLINE_REPLIES as u32 + 2).await?;
        Ok(self.timeline.apply_thread(page))
    }

    /// Waits up to `wait` for new messages and applies them. Call it in a loop while the conversation is open.
    pub async fn wait_for_new(&mut self, wait: Duration) -> talk_api::Result<Applied> {
        let after = match self.timeline.newest_seen() {
            Some(after) => after,
            None => return self.load_latest(50).await,
        };
        let page = self.client.wait_for_messages(&self.token, after, self.timeline.last_common_read(), wait, 100).await?;
        let unconfirmed = self.timeline.unconfirmed().len();
        let applied = self.timeline.apply_new(page);
        self.told_echoes(unconfirmed);
        Ok(applied)
    }

    /// After new messages were applied, where `unconfirmed` messages were unconfirmed before: one whose echo came went
    /// into the conversation though its answer was lost, so the client says so as if it had been answered
    /// (`talk_api::Writing::Posted`).
    pub fn told_echoes(&self, unconfirmed: usize) {
        if self.timeline.unconfirmed().len() < unconfirmed {
            self.client.wrote(talk_api::Writing::Posted { token: &self.token });
        }
    }

    /// Queues a text message and returns its reference id; [`ChatSession::send_next`] sends it.
    pub fn queue_text(&mut self, text: &str, reply_to: Option<i64>, silent: bool) -> String {
        self.timeline.queue(OutgoingContent::Text(text.to_string()), reply_to, silent, crate::now_seconds())
    }

    /// Queues a file; `source` is the app's handle on it, and [`ChatSession::send_file`] sends it with its bytes.
    pub fn queue_file(&mut self, name: &str, source: &str, size: Option<u64>, caption: Option<String>, reply_to: Option<i64>) -> String {
        self.timeline.queue(
            OutgoingContent::File { name: name.to_string(), source: source.to_string(), size, caption, voice: false },
            reply_to,
            false,
            crate::now_seconds(),
        )
    }

    /// Queues a voice message (a recording the app made); [`ChatSession::send_file`] sends it like any file.
    pub fn queue_voice_message(&mut self, name: &str, source: &str, size: Option<u64>, reply_to: Option<i64>) -> String {
        self.timeline.queue(
            OutgoingContent::File { name: name.to_string(), source: source.to_string(), size, caption: None, voice: true },
            reply_to,
            false,
            crate::now_seconds(),
        )
    }

    /// Settles unconfirmed messages first: looks for their echoes in the recent messages, and queues again only
    /// those not there. Then sends the next queued text message, if any. Files go through
    /// [`ChatSession::send_file`], as their bytes come from the app.
    /// While the server cannot be reached to check for echoes, nothing goes: the unconfirmed message keeps its state,
    /// and the next try checks again.
    pub async fn send_next(&mut self) -> talk_api::Result<SendOutcome> {
        match self.settle_unconfirmed().await {
            Err(talk_api::Error::Network(_)) => return Ok(SendOutcome::Idle),
            settled => settled?,
        }
        let Some(next) = self.timeline.next_to_send().cloned() else { return Ok(SendOutcome::Idle) };
        let text = match &next.content {
            OutgoingContent::Text(text) => text,
            // A file waits its turn as text does, so messages keep their order; its bytes come from the app.
            OutgoingContent::File { source, .. } => return Ok(SendOutcome::NeedsFile { reference_id: next.reference_id.clone(), source: source.clone() }),
        };
        if text.chars().count() > self.talk.chat.max_length {
            // Translators: why a message was not sent, after "Not sent:". {count} is the server's limit.
            let reason = fill(tr_n("longer than the server's limit of {count} character", "longer than the server's limit of {count} characters", self.talk.chat.max_length as u64), &[("count", &self.talk.chat.max_length)]);
            self.timeline.set_state(&next.reference_id, OutgoingState::Failed { reason: reason.clone() });
            return Ok(SendOutcome::Failed { reference_id: next.reference_id, reason });
        }
        self.timeline.set_state(&next.reference_id, OutgoingState::Sending);
        let message = SendMessage {
            message: text.clone(),
            reply_to: next.reply_to,
            reply_to_token: next.reply_from.clone().filter(|_| next.reply_to.is_some()),
            reference_id: Some(next.reference_id.clone()),
            silent: next.silent && self.talk.has("silent-send"),
            ..Default::default()
        };
        match self.client.send_message(&IntentTicket::person(), &self.token, &message).await {
            Ok(sent) => {
                let message_id = sent.id;
                self.timeline.apply_message(sent);
                Ok(SendOutcome::Sent { reference_id: next.reference_id, message_id })
            }
            Err(error) => Ok(self.after_failure(&next.reference_id, &error)),
        }
    }

    /// Sends a queued file from a stream of `size` bytes, chunked when large, calling `progress` as it goes: what
    /// [`ChatSession::send_file`] does without holding the file in memory. The session waits for it; an app that
    /// goes on with other changes meanwhile uses [`ChatSession::begin_upload`] instead.
    pub async fn send_file_stream<R, P>(&mut self, reference_id: &str, reader: R, size: u64, progress: P) -> talk_api::Result<SendOutcome>
    where
        R: tokio::io::AsyncRead + Unpin + Send,
        P: FnMut(talk_api::files::Transfer) + Send,
    {
        let upload = match self.begin_upload(reference_id) {
            Ok(upload) => upload,
            Err(outcome) => return Ok(outcome),
        };
        let result = upload.run(reader, size, progress).await;
        Ok(self.finish_upload(reference_id, result))
    }

    /// Starts sending a queued file: marks it sending and gives what uploads it, which holds nothing of the session,
    /// so the app can run it beside the session's other work (a reaction or an edit need not wait for a large file).
    /// Nothing else in the outbox leaves meanwhile ([`Timeline::next_to_send`]), so messages keep their order. Hand
    /// the upload's result to [`ChatSession::finish_upload`]. `Err` is the outcome when there is nothing to upload.
    pub fn begin_upload(&mut self, reference_id: &str) -> Result<Upload, SendOutcome> {
        let Some(outgoing) = self.timeline.outbox().iter().find(|outgoing| outgoing.reference_id == reference_id).cloned() else {
            return Err(SendOutcome::Idle);
        };
        let OutgoingContent::File { name, caption, voice, .. } = &outgoing.content else { return Err(SendOutcome::Idle) };
        if !self.talk.attachments.allowed {
            // Translators: why a file was not sent, after "Not sent:".
            let reason = tr("the server does not allow attachments for this account").to_string();
            self.timeline.set_state(reference_id, OutgoingState::Failed { reason: reason.clone() });
            return Err(SendOutcome::Failed { reference_id: reference_id.to_string(), reason });
        }
        self.timeline.set_state(reference_id, OutgoingState::Sending);
        Ok(Upload {
            client: self.client.clone(),
            token: self.token.clone(),
            user_id: self.user_id.clone(),
            folder: self.talk.attachments.folder.clone(),
            conversation_subfolders: self.talk.attachments.conversation_subfolders,
            name: name.clone(),
            meta: AttachmentMeta {
                reference_id: reference_id.to_string(),
                caption: caption.clone().filter(|_| self.talk.has("media-caption")),
                reply_to: outgoing.reply_to,
                reply_to_token: outgoing.reply_from.clone().filter(|_| outgoing.reply_to.is_some()),
                silent: outgoing.silent,
                message_type: voice.then(|| talk_api::files::VOICE_MESSAGE.to_string()),
                ..Default::default()
            },
        })
    }

    /// An upload from [`ChatSession::begin_upload`] is done (PRINCIPLES.md, 2):
    /// - Posted: it waits for its echo (unconfirmed, so nothing overtakes it).
    /// - The connection refused at the start of any step: nothing of that step reached the server, and no message is
    ///   posted, so it waits its turn again, as a text does, and goes by itself once the connection is back.
    /// - The connection lost while the file went up: no message is posted either, so it goes again by itself, up to
    ///   [`UPLOAD_RETRIES`] times.
    /// - The connection lost while the message was posted: it may be posted, so it waits for its echo.
    /// - Refused by the server (too large, no permission), or the file unreadable: failed, for Retry or Discard.
    pub fn finish_upload(&mut self, reference_id: &str, result: Result<(), AttachFailure>) -> SendOutcome {
        let reference = reference_id.to_string();
        let failure = match result {
            Ok(()) => {
                self.upload_retries.remove(reference_id);
                self.timeline.touch(reference_id, crate::now_seconds());
                self.timeline.set_state(reference_id, OutgoingState::Unconfirmed);
                return SendOutcome::Unconfirmed { reference_id: reference };
            }
            Err(failure) => failure,
        };
        let network = matches!(failure.error, talk_api::Error::Network(_));
        if network && failure.error.nothing_sent() {
            self.timeline.set_state(reference_id, OutgoingState::Queued);
            return SendOutcome::Waiting { reference_id: reference };
        }
        if network && failure.posting {
            self.upload_retries.remove(reference_id);
            self.timeline.touch(reference_id, crate::now_seconds());
            self.timeline.set_state(reference_id, OutgoingState::Unconfirmed);
            return SendOutcome::Unconfirmed { reference_id: reference };
        }
        if network {
            let tries = self.upload_retries.entry(reference.clone()).or_default();
            *tries += 1;
            if *tries <= UPLOAD_RETRIES {
                self.timeline.set_state(reference_id, OutgoingState::Queued);
                return SendOutcome::Waiting { reference_id: reference };
            }
        }
        self.upload_retries.remove(reference_id);
        let reason = crate::failure::why(crate::failure::Action::SendFile, &failure.error);
        self.timeline.set_state(reference_id, OutgoingState::Failed { reason: reason.clone() });
        SendOutcome::Failed { reference_id: reference, reason }
    }

    /// Sends a queued file with its bytes: uploads it and posts it. Its message arrives by waiting, as the share's
    /// answer is not a chat message; until then it stays pending, confirmed by its reference id.
    pub async fn send_file(&mut self, reference_id: &str, bytes: Vec<u8>) -> talk_api::Result<SendOutcome> {
        let size = bytes.len() as u64;
        self.send_file_stream(reference_id, std::io::Cursor::new(bytes), size, |_| {}).await
    }

    /// After a text's send failed: refused by the server (a 4xx answer, the credential) is failed; refused at the
    /// connection (nothing reached the server) waits its turn again; anything else (the connection lost after the
    /// request went, a timeout, a server error, an answer that could not be read) may have reached the server, so it
    /// is unconfirmed and settled by its echo before it is sent again (PRINCIPLES.md, 2).
    fn after_failure(&mut self, reference_id: &str, error: &talk_api::Error) -> SendOutcome {
        let refused = match error {
            talk_api::Error::Status { status, .. } => (400..500).contains(status) && !matches!(status, 408 | 425 | 429),
            // A refused certificate stopped the connection before anything was sent.
            talk_api::Error::Unauthorized { .. } | talk_api::Error::SignedOut { .. } | talk_api::Error::Address(_) | talk_api::Error::UntrustedCertificate(_) => true,
            _ => false,
        };
        if refused {
            let reason = crate::failure::why(crate::failure::Action::Send, error);
            self.timeline.set_state(reference_id, OutgoingState::Failed { reason: reason.clone() });
            SendOutcome::Failed { reference_id: reference_id.to_string(), reason }
        } else if error.nothing_sent() {
            self.timeline.set_state(reference_id, OutgoingState::Queued);
            SendOutcome::Waiting { reference_id: reference_id.to_string() }
        } else {
            self.timeline.set_state(reference_id, OutgoingState::Unconfirmed);
            SendOutcome::Unconfirmed { reference_id: reference_id.to_string() }
        }
    }

    /// Looks for unconfirmed messages' echoes among the recent messages; those not found go back in the queue.
    async fn settle_unconfirmed(&mut self) -> talk_api::Result<()> {
        if self.timeline.unconfirmed().is_empty() {
            return Ok(());
        }
        let recent = self.client.history(&self.token, None, ECHO_CHECK_LIMIT).await?;
        let unconfirmed = self.timeline.unconfirmed().len();
        self.timeline.apply_new(ChatPage { messages: recent.messages.into_iter().rev().collect(), last_given: None, last_common_read: None });
        self.told_echoes(unconfirmed);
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
        // A posted file whose echo has not come in two minutes is shown failed, so the queue moves and the person
        // decides (Retry or Discard).
        let now = crate::now_seconds();
        let stale: Vec<String> = self
            .timeline
            .unconfirmed()
            .iter()
            .filter(|outgoing| matches!(outgoing.content, OutgoingContent::File { .. }) && now - outgoing.queued_at > UNCONFIRMED_FILE_SECONDS)
            .map(|outgoing| outgoing.reference_id.clone())
            .collect();
        for reference_id in stale {
            // Translators: why a file was not sent, after "Not sent:": the server never said it arrived.
            self.timeline.set_state(&reference_id, OutgoingState::Failed { reason: tr("the server has not confirmed the file").into() });
        }
        Ok(())
    }

    /// Edits a message; the timeline shows the edit at once.
    pub async fn edit(&mut self, message_id: i64, text: &str) -> talk_api::Result<Applied> {
        let change = self.client.edit_message(&IntentTicket::person(), &self.token, message_id, text).await?;
        Ok(self.timeline.apply_message(change))
    }

    /// Deletes a message; the timeline shows it deleted at once.
    pub async fn delete(&mut self, message_id: i64) -> talk_api::Result<Applied> {
        let change = self.client.delete_message(&IntentTicket::person(), &self.token, message_id).await?;
        Ok(self.timeline.apply_message(change))
    }

    /// Adds or takes back one's reaction. The timeline shows the message's reactions from the server's answer at
    /// once; the reaction's system message, which waiting brings, says the same again.
    pub async fn toggle_reaction(&mut self, message_id: i64, emoji: &str) -> talk_api::Result<Applied> {
        let mine = self.timeline.message(message_id).is_some_and(|message| message.reactions_self.iter().any(|own| own == emoji));
        let answer = if mine {
            self.client.unreact(&IntentTicket::person(), &self.token, message_id, emoji).await?
        } else {
            self.client.react(&IntentTicket::person(), &self.token, message_id, emoji).await?
        };
        let (reactions, own) = reaction_counts(&answer, &self.user_id);
        Ok(self.timeline.set_reactions(message_id, reactions, own))
    }

    /// Pins a message for everyone, until `until` or for good (moderators; capability `pinned-messages`). The
    /// timeline shows it pinned at once.
    pub async fn pin(&mut self, message_id: i64, until: Option<i64>) -> talk_api::Result<Applied> {
        let answer = self.client.pin_message(&IntentTicket::person(), &self.token, message_id, until).await?;
        Ok(answer.map(|change| self.timeline.apply_message(change)).unwrap_or_default())
    }

    /// Unpins a message for everyone.
    pub async fn unpin(&mut self, message_id: i64) -> talk_api::Result<Applied> {
        let answer = self.client.unpin_message(&IntentTicket::person(), &self.token, message_id).await?;
        Ok(answer.map(|change| self.timeline.apply_message(change)).unwrap_or_default())
    }

    /// Clears the history for everyone (moderators; capability `clear-history`). The timeline drops what came before.
    pub async fn clear_history(&mut self) -> talk_api::Result<Applied> {
        let change = self.client.clear_history(&IntentTicket::person(), &self.token).await?;
        Ok(self.timeline.apply_message(change))
    }

    /// Moves the read marker to the newest message held, one's own sent ones too ([`Timeline::read_marker`]), as
    /// writing in a conversation reads it.
    pub async fn mark_read(&mut self) -> talk_api::Result<Option<i64>> {
        let Some(newest) = self.timeline.read_marker() else { return Ok(None) };
        let read_after_writing = talk_api::IntentTicket::consequence(talk_api::ConsequenceRule::ReadAfterWriting);
        self.client.mark_read(&read_after_writing, &self.token, newest).await?;
        Ok(Some(newest))
    }

    /// Moves the read marker to what the person has seen, message `seen` and those before it
    /// ([`Timeline::read_marker_for`]); the marker sent, `None` before the server has given anything.
    pub async fn mark_read_up_to(&mut self, seen: i64) -> talk_api::Result<Option<i64>> {
        let Some(marker) = self.timeline.read_marker_for(seen) else { return Ok(None) };
        self.client.mark_read(&IntentTicket::seen(), &self.token, marker).await?;
        Ok(Some(marker))
    }

    /// Marks the conversation unread from message `id` (Mark Unread from Here): the read marker goes back to the
    /// message before it ([`Timeline::marker_before`]), which Talk takes behind where it was. The marker sent and the
    /// conversation as the server has it after (servers with `federation-v1`); `None` for a message not held.
    pub async fn mark_unread_from(&mut self, id: i64) -> talk_api::Result<Option<(i64, Option<Conversation>)>> {
        let Some(marker) = self.timeline.marker_before(id) else { return Ok(None) };
        let conversation = self.client.mark_read(&IntentTicket::person(), &self.token, marker).await?;
        Ok(Some((marker, conversation)))
    }

    /// Puts the read marker at `marker` exactly, behind or ahead of where it is (Undo after Mark Unread from Here).
    pub async fn move_read_marker(&mut self, marker: i64) -> talk_api::Result<Option<Conversation>> {
        self.client.mark_read(&IntentTicket::person(), &self.token, marker).await
    }

    /// The preview card for a message's link, resolving it on first ask. `None` for a message without one, or
    /// when the server has no reference API.
    /// Whether link previews the server does not give (or gives without a picture) are looked up from this computer,
    /// fetching the page without the account's credentials (`talk_api::pages`). Off unless the person turns it on.
    pub fn set_local_previews(&mut self, on: bool) {
        self.local_previews = on;
    }

    pub async fn preview_for(&mut self, message_id: i64) -> talk_api::Result<Option<PreviewState>> {
        if !self.reference_api && !self.local_previews {
            return Ok(None);
        }
        let Some(message) = self.timeline.message(message_id) else { return Ok(None) };
        if message.is_system() || message.is_deleted() {
            return Ok(None);
        }
        let links = preview_links(&message.message);
        let Some(link) = links.first().cloned() else { return Ok(None) };
        if self.reference_api {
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
        }
        if self.local_previews && crate::links::wants_page(self.previews.get(&link)) && self.looked_up.insert(link.clone()) {
            let state = self.previews.get(&link).cloned();
            let completed = match talk_api::pages::look_up(&link).await {
                Ok(head) => crate::links::with_page(state, &link, &head),
                Err(_) => state.unwrap_or(PreviewState::None),
            };
            self.previews.put(&link, completed);
        }
        Ok(self.previews.get(&link).cloned())
    }
}

/// Each emoji's count, and those among them that are `user_id`'s own, from who reacted with what.
fn reaction_counts(reactions: &talk_api::reactions::Reactions, user_id: &str) -> (std::collections::BTreeMap<String, u32>, Vec<String>) {
    let counts = reactions.0.iter().map(|(emoji, reactors)| (emoji.clone(), reactors.len() as u32)).filter(|(_, count)| *count > 0).collect();
    let own = reactions
        .0
        .iter()
        .filter(|(_, reactors)| reactors.iter().any(|reactor| reactor.actor_type == "users" && reactor.actor_id == user_id))
        .map(|(emoji, _)| emoji.clone())
        .collect();
    (counts, own)
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::reactions::{Reactions, Reactor};

    fn reactor(actor_type: &str, actor_id: &str) -> Reactor {
        Reactor { actor_type: actor_type.into(), actor_id: actor_id.into(), actor_display_name: String::new(), timestamp: 0 }
    }

    #[test]
    fn reaction_counts_find_ones_own() {
        let answer = Reactions(std::collections::BTreeMap::from([
            ("👍".to_string(), vec![reactor("users", "alice"), reactor("users", "bob")]),
            ("🎉".to_string(), vec![reactor("guests", "bob")]),
            ("😮".to_string(), vec![]),
        ]));
        let (counts, own) = reaction_counts(&answer, "bob");
        assert_eq!(counts, std::collections::BTreeMap::from([("👍".to_string(), 2), ("🎉".to_string(), 1)]));
        assert_eq!(own, vec!["👍".to_string()], "a guest with the same id is someone else");
    }

    fn talk() -> TalkCapabilities {
        TalkCapabilities {
            version: "21.0.0".into(),
            features: Default::default(),
            chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::json!({}),
        }
    }

    /// A server address where nothing listens: every connection is refused.
    fn refused_server() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        drop(listener);
        address
    }

    /// A server that reads each request and hangs up without answering: the request reached it, the answer is lost.
    async fn hanging_up_server() -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            use tokio::io::AsyncReadExt;
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = [0u8; 4096];
                let _ = socket.read(&mut request).await;
            }
        });
        address
    }

    fn session(server: &str) -> ChatSession {
        let client = Client::new(server, "test").unwrap().signed_in(talk_api::Credentials { login_name: "alice".into(), app_password: "none".into() });
        ChatSession::new(client, talk(), false, "alice", "room")
    }

    fn state_of(session: &ChatSession, reference_id: &str) -> OutgoingState {
        session.timeline().outbox().iter().find(|outgoing| outgoing.reference_id == reference_id).unwrap().state.clone()
    }

    /// An error whose request went and whose answer was lost.
    async fn lost_answer(server: &str) -> talk_api::Error {
        let client = Client::new(server, "test").unwrap();
        client.fetch_own(&client.base().join("status.php").unwrap()).await.unwrap_err()
    }

    #[tokio::test]
    async fn a_refused_connection_waits_to_send_and_a_lost_answer_is_unconfirmed() {
        let mut offline = session(&refused_server());
        let text = offline.queue_text("hello", None, false);
        assert_eq!(offline.send_next().await.unwrap(), SendOutcome::Waiting { reference_id: text.clone() });
        assert_eq!(state_of(&offline, &text), OutgoingState::Queued);
        assert_eq!(crate::labels::pending_state(&state_of(&offline, &text)), "Waiting to send");
        assert_eq!(offline.send_next().await.unwrap(), SendOutcome::Waiting { reference_id: text.clone() }, "tried again, still once");

        let mut lost = session(&hanging_up_server().await);
        let text = lost.queue_text("hello", None, false);
        assert_eq!(lost.send_next().await.unwrap(), SendOutcome::Unconfirmed { reference_id: text.clone() });
        assert_eq!(crate::labels::pending_state(&state_of(&lost, &text)), "Not confirmed by the server yet");
        // The echo cannot be checked either: nothing goes, and it stays unconfirmed (never sent twice blindly).
        assert_eq!(lost.send_next().await.unwrap(), SendOutcome::Idle);
        assert_eq!(state_of(&lost, &text), OutgoingState::Unconfirmed);
    }

    #[tokio::test]
    async fn a_file_offline_waits_in_order_with_the_text_after_it() {
        let mut offline = session(&refused_server());
        let file = offline.queue_file("notes.txt", "/tmp/notes.txt", Some(5), None, None);
        let text = offline.queue_text("about the notes", None, false);
        let needs = SendOutcome::NeedsFile { reference_id: file.clone(), source: "/tmp/notes.txt".into() };
        assert_eq!(offline.send_next().await.unwrap(), needs);
        let outcome = offline.send_file_stream(&file, std::io::Cursor::new(b"notes".to_vec()), 5, |_| {}).await.unwrap();
        assert_eq!(outcome, SendOutcome::Waiting { reference_id: file.clone() });
        assert_eq!((state_of(&offline, &file), state_of(&offline, &text)), (OutgoingState::Queued, OutgoingState::Queued));
        assert_eq!(offline.send_next().await.unwrap(), needs, "the file again, the text still after it");
        // Refused at every try: it waits as long as that lasts, never failing by itself.
        for _ in 0..UPLOAD_RETRIES + 2 {
            let outcome = offline.send_file_stream(&file, std::io::Cursor::new(b"notes".to_vec()), 5, |_| {}).await.unwrap();
            assert_eq!(outcome, SendOutcome::Waiting { reference_id: file.clone() });
        }
    }

    #[tokio::test]
    async fn a_file_lost_on_the_way_goes_again_and_one_lost_posting_waits_for_its_echo() {
        let server = hanging_up_server().await;
        let mut chat = session(&refused_server());
        let file = chat.queue_file("notes.txt", "/tmp/notes.txt", Some(5), None, None);
        // Lost while the file went up: nothing posted, so it goes again by itself, a few times.
        for _ in 0..UPLOAD_RETRIES {
            let failure = AttachFailure { error: lost_answer(&server).await, posting: false };
            assert_eq!(chat.finish_upload(&file, Err(failure)), SendOutcome::Waiting { reference_id: file.clone() });
        }
        let failure = AttachFailure { error: lost_answer(&server).await, posting: false };
        assert!(matches!(chat.finish_upload(&file, Err(failure)), SendOutcome::Failed { .. }), "then the person decides");
        assert!(matches!(state_of(&chat, &file), OutgoingState::Failed { .. }));

        // Lost while posting: it may be in the conversation, so its echo settles it.
        chat.timeline_mut().retry(&file);
        let failure = AttachFailure { error: lost_answer(&server).await, posting: true };
        assert_eq!(chat.finish_upload(&file, Err(failure)), SendOutcome::Unconfirmed { reference_id: file.clone() });

        // Refused by the server: failed at once, for Retry or Discard.
        let too_large = chat.queue_file("big.bin", "/tmp/big.bin", Some(5), None, None);
        let failure = AttachFailure { error: talk_api::Error::Status { what: "uploading", status: 413, message: None }, posting: false };
        assert!(matches!(chat.finish_upload(&too_large, Err(failure)), SendOutcome::Failed { .. }));
    }
}
