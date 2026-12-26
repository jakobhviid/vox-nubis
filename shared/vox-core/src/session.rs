//! One conversation, driven against the server: the [`Timeline`] fed by history and waiting, pins, clearing the
//! history and the read marker sent, and link previews resolved. Messages, edits, deletions and reactions are the
//! account's store's intents (`store::intents`, sent by `crate::sending`).
//!
//! A session does one thing at a time and holds no task of its own: the app (or a test) calls
//! [`ChatSession::wait_for_new`] in a loop and the other methods as the person acts. Each method returns what it
//! changed ([`Applied`]), so the app redraws only that.

use talk_api::IntentTicket;
use crate::links::{preview_links, PreviewCache, PreviewState};
use crate::timeline::{Applied, Gap, GapEdge, Timeline};
use std::time::Duration;
use talk_api::capabilities::TalkCapabilities;
use talk_api::Client;

/// How many messages more than a cached run holds are asked for when it is asked for again: the server's events in it
/// (reactions, edits) count in the page without showing.
const REFRESH_MARGIN: u32 = 20;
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
    /// The file was posted: what the platform made for it (a smaller copy) may go.
    fn sent(&self, _reference: &str) {}
}

/// References that are paths: Linux's.
pub struct PathReferences;

impl FileReferences for PathReferences {
    fn open(&self, reference: &str) -> std::io::Result<std::path::PathBuf> {
        Ok(std::path::PathBuf::from(reference))
    }
}

/// Opens a queued file by its reference (`OutgoingContent::File`'s `source`) to send it: the file and its size.
/// [`FileReferences::release`] it once sent.
pub async fn open_file(files: &dyn FileReferences, source: &str) -> std::io::Result<(tokio::fs::File, u64)> {
    let path = files.open(source)?;
    let file = tokio::fs::File::open(path).await?;
    let size = file.metadata().await?.len();
    Ok((file, size))
}

pub struct ChatSession {
    client: Client,
    token: String,
    talk: TalkCapabilities,
    timeline: Timeline,
    previews: PreviewCache,
    reference_api: bool,
    /// Link previews looked up from this computer where the server gave none (`set_local_previews`), and the links
    /// already looked up so.
    local_previews: bool,
    looked_up: std::collections::HashSet<String>,
}

impl ChatSession {
    pub fn new(client: Client, talk: TalkCapabilities, reference_api: bool, _user_id: &str, token: &str) -> Self {
        Self {
            client,
            token: token.to_string(),
            talk,
            timeline: Timeline::new(),
            previews: PreviewCache::default(),
            reference_api,
            local_previews: false,
            looked_up: Default::default(),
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
                    log::warn!("a cached run was not asked for again: {error}");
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
        Ok(self.timeline.apply_new(page))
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
