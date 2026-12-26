//! Threads on the Mac (ROADMAP.md, M3, step 8; docs/mac-design.md, "Threads"): the conversation's recent threads for
//! the toolbar's list, one thread's messages for the thread pane, a reply from the pane, a thread started with a
//! title, a thread renamed, and how a thread notifies (following it, Talk's `threads`).
//!
//! **The rules are the core's** (`vox_core::threads`): the list's order (newest activity first), the reply count's
//! words, what a new thread needs, and the messages sent. Messages are sent straight to the server, as Linux's thread
//! view sends them; they come into the timeline with the chat's next answer, and the pane fetches the thread again.

use talk_api::IntentTicket;
use std::collections::HashSet;

use talk_api::chat::ActorType;
use talk_api::threads::ThreadInfo;
use vox_core::failure::Action;
use vox_core::rows;
use vox_core::threads::{self, ThreadList};

use crate::account::Account;
use crate::details::ready_session;
use crate::failure::worded;
use crate::scheduled::refused;
use crate::timeline::{locked, Conversation, MessageView};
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
    /// The account may rename it (`vox_core::allowed::Here::rename_thread`): it wrote its first message, or is an
    /// owner or moderator, where it may write. The rename's menus show only where this is true.
    pub renamable: bool,
    /// How it notifies the account: its place in [`thread_levels`] (Default, All Messages, Mentions Only, Off).
    pub level: u32,
}

/// One page of a thread's messages for the pane, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThreadPage {
    pub messages: Vec<MessageView>,
    /// Older messages are there: the pane asks for them with the oldest's id as it scrolls to the top.
    pub has_older: bool,
}

/// A thread's new replies counted: "2 new replies" (`vox_core::threads::new_replies_line`).
#[uniffi::export]
pub fn thread_new_replies_line(count: u32) -> String {
    threads::new_replies_line(count)
}

/// How a thread may notify, in the bell menu's order (`vox_core::threads::THREAD_LEVELS`), translated.
#[uniffi::export]
pub fn thread_levels() -> Vec<String> {
    threads::THREAD_LEVELS.iter().map(|(label, _)| vox_core::i18n::tr(label).to_string()).collect()
}

impl ThreadItem {
    /// `here` is the conversation's (none where the account does not hold it), `own_user` the account's user id.
    fn of(info: &ThreadInfo, here: Option<&vox_core::allowed::Here>, own_user: &str) -> Self {
        ThreadItem {
            id: info.thread.id,
            title: info.thread.title.clone(),
            replies: info.thread.num_replies,
            replies_line: threads::replies_line(info.thread.num_replies),
            last_activity: info.thread.last_activity,
            last_author: info.last.as_ref().map(rows::author_name),
            renamable: here.is_some_and(|here| here.rename_thread(threads::own_first(info, own_user))),
            level: threads::thread_level_index(info.attendee.notification_level) as u32,
        }
    }
}

/// Why a thread cannot be started with this title and first message, where it cannot ("Give the thread a title."):
/// shown in the sheet, with Start Thread dimmed.
#[uniffi::export]
pub fn thread_start_refusal(title: String, text: String) -> Option<String> {
    threads::start_refusal(&title, &text).map(str::to_string)
}

/// Why a thread cannot be renamed to this title, where it cannot ("Give the thread a title."): shown in the rename
/// sheet, with Rename dimmed. Rename is dimmed too, without words, while [`thread_new_title`] is none.
#[uniffi::export]
pub fn thread_rename_refusal(title: String) -> Option<String> {
    threads::rename_refusal(&title).map(str::to_string)
}

/// The title a rename sends: the one typed, trimmed, where it may be sent and differs from `current`.
#[uniffi::export]
pub fn thread_new_title(title: String, current: String) -> Option<String> {
    threads::new_title(&title, &current)
}

#[uniffi::export]
impl Account {
    /// Whether the account may rename a thread of conversation `token` (`vox_core::allowed::Here::rename_thread`):
    /// its first message's author, or an owner or moderator, where they may write. Asked as the thread's menu or pane
    /// opens, with the thread as the server has it now.
    pub async fn can_rename_thread(&self, token: String, thread_id: i64) -> Result<bool, BridgeError> {
        let Some(conversation) = self.driver.conversation(&token) else { return Ok(false) };
        let session = ready_session(&self.driver).await?;
        let here = vox_core::allowed::Here::of(&conversation, &session.capabilities(&conversation));
        if here.rename_thread(false) {
            return Ok(true);
        }
        if !here.rename_thread(true) {
            return Ok(false);
        }
        let own_user = session.account.user_id.clone();
        let info = cancellable(None, async move {
            session.client.thread(&token, thread_id).await.map_err(|error| worded(Action::ShowThread, error))
        })
        .await?;
        Ok(threads::own_first(&info, &own_user))
    }

    /// Renames a thread: the title as [`thread_new_title`] gives it, refused before asking where the core refuses
    /// it. The thread as the server answers it; every client then follows the rename (`thread_renamed`).
    pub async fn rename_thread(&self, token: String, thread_id: i64, title: String) -> Result<ThreadItem, BridgeError> {
        if let Some(why) = threads::rename_refusal(&title) {
            return Err(refused(why));
        }
        let title = title.trim().to_string();
        let session = ready_session(&self.driver).await?;
        let (here, own_user) = self.here_and_user(&token, &session);
        let info = cancellable(None, async move {
            session.client.rename_thread(&IntentTicket::person(), &token, thread_id, &title).await.map_err(|error| worded(Action::RenameThread, error))
        })
        .await?;
        log::info!("threads: renamed a thread");
        Ok(ThreadItem::of(&info, here.as_ref(), &own_user))
    }

    /// The conversation's threads with the newest activity first, for the toolbar's list.
    pub async fn recent_threads(&self, token: String) -> Result<Vec<ThreadItem>, BridgeError> {
        let session = ready_session(&self.driver).await?;
        let (here, own_user) = self.here_and_user(&token, &session);
        let infos = cancellable(None, async move {
            session.client.recent_threads(&token, RECENT).await.map_err(|error| worded(Action::ShowThread, error))
        })
        .await?;
        let mut list = ThreadList::default();
        list.apply_infos(infos);
        Ok(list.ordered().into_iter().map(|info| ThreadItem::of(info, here.as_ref(), &own_user)).collect())
    }

    /// One thread, for the pane's title and count.
    pub async fn thread(&self, token: String, thread_id: i64) -> Result<ThreadItem, BridgeError> {
        let session = ready_session(&self.driver).await?;
        let (here, own_user) = self.here_and_user(&token, &session);
        let info = cancellable(None, async move {
            session.client.thread(&token, thread_id).await.map_err(|error| worded(Action::ShowThread, error))
        })
        .await?;
        Ok(ThreadItem::of(&info, here.as_ref(), &own_user))
    }

    /// Starts a thread: `text` sent as its first message under `title`. Refused before asking where the core refuses
    /// it ([`thread_start_refusal`]). The new thread's id.
    pub async fn start_thread(&self, token: String, title: String, text: String) -> Result<i64, BridgeError> {
        let first = threads::first_message(&title, &text).map_err(refused)?;
        let session = ready_session(&self.driver).await?;
        let sent = cancellable(None, async move {
            session.client.send_message(&IntentTicket::person(), &token, &first).await.map_err(|error| worded(Action::Send, error))
        })
        .await?;
        log::info!("threads: started a thread");
        Ok(sent.thread().unwrap_or(sent.id))
    }

    /// Follows a thread or not: how it notifies the account, by its place in [`thread_levels`]. The thread as the
    /// server answers it.
    pub async fn set_thread_level(&self, token: String, thread_id: i64, level: u32) -> Result<ThreadItem, BridgeError> {
        let Some((_, level)) = threads::THREAD_LEVELS.get(level as usize).copied() else { return Err(refused("no such level")) };
        let session = ready_session(&self.driver).await?;
        let (here, own_user) = self.here_and_user(&token, &session);
        let info = cancellable(None, async move {
            session.client.set_thread_notification_level(&IntentTicket::person(), &token, thread_id, level).await.map_err(|error| worded(Action::ThreadNotifications, error))
        })
        .await?;
        log::info!("threads: changed how a thread notifies");
        Ok(ThreadItem::of(&info, here.as_ref(), &own_user))
    }

    /// Replies in a thread from the thread pane. Nothing is sent for empty text.
    pub async fn reply_in_thread(&self, token: String, thread_id: i64, text: String) -> Result<(), BridgeError> {
        let Some(message) = threads::reply(thread_id, &text) else { return Ok(()) };
        ready_session(&self.driver).await?;
        let conversation = self.driver.key(&token).ok_or_else(crate::details::not_connected)?;
        // The store's outbox sends it, as a message from the composer: kept until the server has it.
        let driver = self.driver.clone();
        let origin = vox_core::store::Origin::Person(vox_core::store::Gesture::Key);
        let acted = cancellable(None, async move {
            driver.act_and_wait(origin, vox_core::store::Action::Send { conversation, message }).await.map_err(|error| worded(Action::Send, error))
        })
        .await?;
        if let Some(why) = acted.not_sent {
            let reason = vox_core::i18n::fill(vox_core::i18n::tr("{failed}: {why}."), &[("failed", &Action::Send.failed()), ("why", &why)]);
            return Err(refused(&reason));
        }
        log::info!("threads: replied in a thread (sent {}, waiting {})", acted.message.is_some(), acted.waiting);
        Ok(())
    }
}

impl Account {
    /// What the account may do in conversation `token` (none where the list does not hold it), and its user id: what
    /// a thread's `renamable` is read from.
    fn here_and_user(&self, token: &str, session: &vox_core::driver::Session) -> (Option<vox_core::allowed::Here>, String) {
        let here = self.driver.conversation(token).map(|conversation| vox_core::allowed::Here::of(&conversation, &session.capabilities(&conversation)));
        (here, session.account.user_id.clone())
    }
}

#[uniffi::export]
impl Conversation {
    /// A page of a thread's messages for the pane, oldest first, as bubbles show them (system messages and hidden ones
    /// left out): the newest hundred, or with `before` the hundred before that message.
    pub async fn thread_messages(&self, thread_id: i64, before: Option<i64>) -> Result<ThreadPage, BridgeError> {
        let (client, token) = (self.inner.session.client.clone(), self.inner.token.clone());
        let page = cancellable(None, async move {
            client.thread_history(&token, thread_id, before, THREAD_PAGE).await.map_err(|error| worded(Action::ShowThread, error))
        })
        .await?;
        let has_older = page.messages.len() as u32 >= THREAD_PAGE;
        locked(&self.inner.shown).thread_pages.extend(page.messages.iter().map(|message| (message.id, message.clone())));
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
        Ok(ThreadPage { messages: shown, has_older })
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
        let item = ThreadItem::of(&info, None, "bob");
        assert_eq!((item.id, item.title.as_str(), item.replies_line.as_str()), (10, "Plans", "2 replies"));
        assert_eq!(item.last_author.as_deref(), Some("Bob"));
        assert!(!item.renamable, "not renamable where the conversation is not held");
    }

    #[test]
    fn a_thread_needs_its_title_and_first_message() {
        assert_eq!(thread_start_refusal(String::new(), "Hi".into()).as_deref(), Some("Give the thread a title."));
        assert_eq!(thread_start_refusal("Plans".into(), "Hi".into()), None);
    }

    #[test]
    fn a_rename_needs_a_new_title() {
        assert_eq!(thread_rename_refusal("  ".into()).as_deref(), Some("Give the thread a title."));
        assert_eq!(thread_rename_refusal("Budget".into()), None);
        assert_eq!(thread_new_title(" Budget 2027 ".into(), "Budget".into()).as_deref(), Some("Budget 2027"));
        assert_eq!(thread_new_title("Budget".into(), "Budget".into()), None);
    }
}
