//! Threads on the Mac (ROADMAP.md, M3, step 8; docs/mac-design.md, "Threads"): the conversation's recent threads for
//! the toolbar's list, one thread's messages for the thread pane, a reply from the pane, and a thread started with a
//! title (Talk's `threads`).
//!
//! **The rules are the core's** (`vox_core::threads`): the list's order (newest activity first), the reply count's
//! words, what a new thread needs, and the messages sent. Messages are sent straight to the server, as Linux's thread
//! view sends them; they come into the timeline with the chat's next answer, and the pane fetches the thread again.

use std::collections::HashSet;

use talk_api::chat::ActorType;
use talk_api::threads::ThreadInfo;
use vox_core::failure::Action;
use vox_core::rows;
use vox_core::threads::{self, ThreadList};

use crate::account::Account;
use crate::details::not_connected;
use crate::failure::worded;
use crate::scheduled::refused;
use crate::timeline::{Conversation, MessageView};
use crate::{cancellable, BridgeError};

/// How many threads the list asks for: the most Talk gives at once.
const RECENT: u32 = 50;
/// How many of a thread's messages the pane shows, newest last.
const THREAD_PAGE: u32 = 100;

/// A thread in the conversation's list.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThreadItem {
    /// Its first message's id.
    pub id: i64,
    pub title: String,
    pub replies: u32,
    /// "3 replies".
    pub replies_line: String,
    /// Its newest message's time, in seconds since 1970.
    pub last_activity: i64,
    /// Who wrote its newest message, where the server says.
    pub last_author: Option<String>,
}

impl ThreadItem {
    fn of(info: &ThreadInfo) -> Self {
        ThreadItem {
            id: info.thread.id,
            title: info.thread.title.clone(),
            replies: info.thread.num_replies,
            replies_line: threads::replies_line(info.thread.num_replies),
            last_activity: info.thread.last_activity,
            last_author: info.last.as_ref().map(rows::author_name),
        }
    }
}

/// Why a thread cannot be started with this title and first message, where it cannot ("Give the thread a title."):
/// shown in the sheet, with Start Thread dimmed.
#[uniffi::export]
pub fn thread_start_refusal(title: String, text: String) -> Option<String> {
    threads::start_refusal(&title, &text).map(str::to_string)
}

#[uniffi::export]
impl Account {
    /// The conversation's threads with the newest activity first, for the toolbar's list.
    pub async fn recent_threads(&self, token: String) -> Result<Vec<ThreadItem>, BridgeError> {
        let session = self.driver.session().ok_or_else(not_connected)?;
        let infos = cancellable(None, async move {
            session.client.recent_threads(&token, RECENT).await.map_err(|error| worded(Action::ShowThread, error))
        })
        .await?;
        let mut list = ThreadList::default();
        list.apply_infos(infos);
        Ok(list.ordered().into_iter().map(ThreadItem::of).collect())
    }

    /// One thread, for the pane's title and count.
    pub async fn thread(&self, token: String, thread_id: i64) -> Result<ThreadItem, BridgeError> {
        let session = self.driver.session().ok_or_else(not_connected)?;
        let info = cancellable(None, async move {
            session.client.thread(&token, thread_id).await.map_err(|error| worded(Action::ShowThread, error))
        })
        .await?;
        Ok(ThreadItem::of(&info))
    }

    /// Starts a thread: `text` sent as its first message under `title`. Refused before asking where the core refuses
    /// it ([`thread_start_refusal`]). The new thread's id.
    pub async fn start_thread(&self, token: String, title: String, text: String) -> Result<i64, BridgeError> {
        let first = threads::first_message(&title, &text).map_err(refused)?;
        let session = self.driver.session().ok_or_else(not_connected)?;
        let sent = cancellable(None, async move {
            session.client.send_message(&token, &first).await.map_err(|error| worded(Action::Send, error))
        })
        .await?;
        log::info!("threads: started a thread");
        Ok(sent.thread().unwrap_or(sent.id))
    }

    /// Replies in a thread from the thread pane. Nothing is sent for empty text.
    pub async fn reply_in_thread(&self, token: String, thread_id: i64, text: String) -> Result<(), BridgeError> {
        let Some(reply) = threads::reply(thread_id, &text) else { return Ok(()) };
        let session = self.driver.session().ok_or_else(not_connected)?;
        cancellable(None, async move { session.client.send_message(&token, &reply).await.map_err(|error| worded(Action::Send, error)) }).await?;
        log::info!("threads: replied in a thread");
        Ok(())
    }
}

#[uniffi::export]
impl Conversation {
    /// A thread's messages for the pane, oldest first, as bubbles show them (system messages and hidden ones left
    /// out), the newest hundred.
    pub async fn thread_messages(&self, thread_id: i64) -> Result<Vec<MessageView>, BridgeError> {
        let (client, token) = (self.inner.session.client.clone(), self.inner.token.clone());
        let page = cancellable(None, async move {
            client.thread_history(&token, thread_id, None, THREAD_PAGE).await.map_err(|error| worded(Action::ShowThread, error))
        })
        .await?;
        let own_user = &self.inner.own_user;
        let mut shown: Vec<MessageView> = Vec::new();
        let mut previous: Option<(String, i64)> = None;
        for message in page.messages.iter().rev().filter(|message| message.is_visible() && !message.is_system()) {
            let own = message.actor_type == ActorType::Users && &message.actor_id == own_user;
            let author = format!("{:?}/{}", message.actor_type, message.actor_id);
            let grouped = previous.as_ref().is_some_and(|(before, at)| *before == author && message.timestamp - at < rows::GROUP_SECONDS);
            shown.push(self.inner.message(message, grouped, own, &HashSet::new()));
            previous = Some((author, message.timestamp));
        }
        Ok(shown)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_thread_item_counts_in_words() {
        let info: ThreadInfo = serde_json::from_value(serde_json::json!({
            "thread": { "id": 10, "roomToken": "t", "title": "Plans", "lastMessageId": 12, "lastActivity": 99, "numReplies": 2 },
            "attendee": { "notificationLevel": 0 },
            "last": { "id": 12, "token": "t", "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob", "timestamp": 99,
                      "messageType": "comment", "message": "x", "threadId": 10, "isThread": true }
        }))
        .unwrap();
        let item = ThreadItem::of(&info);
        assert_eq!((item.id, item.title.as_str(), item.replies_line.as_str()), (10, "Plans", "2 replies"));
        assert_eq!(item.last_author.as_deref(), Some("Bob"));
    }

    #[test]
    fn a_thread_needs_its_title_and_first_message() {
        assert_eq!(thread_start_refusal(String::new(), "Hi".into()).as_deref(), Some("Give the thread a title."));
        assert_eq!(thread_start_refusal("Plans".into(), "Hi".into()), None);
    }
}
