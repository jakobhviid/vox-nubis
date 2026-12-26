//! Threads on the Mac (ROADMAP.md, M3, step 8; docs/mac-design.md, "Threads"): the conversation's recent threads for
//! the toolbar's list, one thread's messages for the thread pane, a reply from the pane, a thread started with a
//! title, a thread renamed, and how a thread notifies (following it, Talk's `threads`).
//!
//! **What they draw is the store's** (`vox_core::store::threads`): the list as last kept, then as fetched and as the
//! timeline changes it ([`Conversation::threads`]), and a thread's page as the store holds it
//! ([`Conversation::thread_page`]), drawn again as the view hears `TimelineEvent::Threads`. Renaming a thread and its
//! level are the store's intents, shown at once ([`Account::rename_thread`], [`Account::set_thread_level`]). **The
//! rules are the core's** (`vox_core::threads`): the list's order (newest activity first), the reply count's words,
//! what a new thread needs, and the messages sent. A reply and a new thread are sends, straight to the server as
//! Linux's thread view sends them; they come into the timeline with the chat's next answer, and the store's page with
//! it.

use talk_api::IntentTicket;
use std::collections::HashSet;

use talk_api::threads::ThreadInfo;
use vox_core::failure::Action;
use vox_core::rows;
use vox_core::store::intents::Gesture;
use vox_core::threads;

use crate::account::Account;
use crate::details::ready_session;
use crate::failure::worded;
use crate::scheduled::refused;
use crate::timeline::{locked, Conversation, MessageView};
use crate::{cancellable, BridgeError};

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
    /// Replies not seen yet (the store's read state): its title bold, an accent dot and "2 new replies".
    pub new_replies: u32,
    /// A rename or a level set here waits for the server.
    pub pending: bool,
}

/// The conversation's threads as the store has them, for the Threads popover ([`Conversation::threads`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThreadsList {
    /// Newest activity first; none while nothing is known (no list kept and no answer yet).
    pub threads: Option<Vec<ThreadItem>>,
    /// The list is the one kept from the last run, not yet fetched.
    pub cached: bool,
    /// The last fetch failed, in the core's words.
    pub failure: Option<String>,
}

/// One thread as the store holds it for the pane ([`Conversation::thread_page`]): its messages oldest first.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ThreadPage {
    /// The thread itself, where known: the pane's title, count and bell.
    pub info: Option<ThreadItem>,
    pub messages: Vec<MessageView>,
    /// Older messages are there: the pane asks for them ([`Conversation::older_thread`]) as it scrolls to the top.
    pub has_older: bool,
    /// The newest page is not in from the server yet: what shows is the timeline's.
    pub loading: bool,
    /// The last fetch failed, in the core's words.
    pub failure: Option<String>,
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
    fn of(info: &ThreadInfo, here: Option<&vox_core::allowed::Here>, own: &vox_core::store::identities::Own) -> Self {
        Self::shown(info, here, own, 0, false)
    }

    fn shown(info: &ThreadInfo, here: Option<&vox_core::allowed::Here>, own: &vox_core::store::identities::Own, new_replies: u32, pending: bool) -> Self {
        ThreadItem {
            id: info.thread.id,
            title: info.thread.title.clone(),
            replies: info.thread.num_replies,
            replies_line: threads::replies_line(info.thread.num_replies),
            last_activity: info.thread.last_activity,
            last_author: info.last.as_ref().map(rows::author_name),
            renamable: here.is_some_and(|here| here.rename_thread(threads::own_first(info, own))),
            level: threads::thread_level_index(info.attendee.notification_level) as u32,
            new_replies,
            pending,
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
    /// Renames a thread, as the store's intent: the title shows at once in the popover and the pane (told with
    /// `TimelineEvent::Threads`), and the thread as the server answers it, or why it refused, comes back; every client
    /// then follows the rename (`thread_renamed`). Refused before asking where the core refuses the title
    /// ([`thread_rename_refusal`]).
    pub async fn rename_thread(&self, token: String, thread_id: i64, title: String) -> Result<ThreadItem, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.rename_thread(token, thread_id, title)).await,
        };
        if let Some(why) = threads::rename_refusal(&title) {
            return Err(refused(why));
        }
        ready_session(&self.driver).await?;
        let (here, own_user) = self.here_and_user(&token);
        let driver = self.driver.clone();
        let acted = cancellable(None, async move { driver.rename_thread(&token, thread_id, &title, Gesture::Menu).await.map_err(|error| worded(Action::RenameThread, error)) }).await?;
        log::info!("threads: renamed a thread");
        acted.thread.map(|info| ThreadItem::of(&info, here.as_ref(), &own_user)).ok_or_else(|| refused("replaced by a newer rename"))
    }

    /// Follows a thread or not: how it notifies the account, by its place in [`thread_levels`], as the store's
    /// intent, shown at once and waiting for the server while it cannot be reached. The thread as the server answers
    /// it.
    pub async fn set_thread_level(&self, token: String, thread_id: i64, level: u32) -> Result<ThreadItem, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.set_thread_level(token, thread_id, level)).await,
        };
        let Some((_, level)) = threads::THREAD_LEVELS.get(level as usize).copied() else { return Err(refused("no such level")) };
        ready_session(&self.driver).await?;
        let (here, own_user) = self.here_and_user(&token);
        let driver = self.driver.clone();
        let acted = cancellable(None, async move { driver.set_thread_level(&token, thread_id, level, Gesture::Menu).await.map_err(|error| worded(Action::ThreadNotifications, error)) }).await?;
        log::info!("threads: changed how a thread notifies");
        acted.thread.map(|info| ThreadItem::of(&info, here.as_ref(), &own_user)).ok_or_else(|| refused("replaced by a newer level"))
    }

    /// Starts a thread: `text` sent as its first message under `title`. Refused before asking where the core refuses
    /// it ([`thread_start_refusal`]). The new thread's id.
    pub async fn start_thread(&self, token: String, title: String, text: String) -> Result<i64, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.start_thread(token, title, text)).await,
        };
        let first = threads::first_message(&title, &text).map_err(refused)?;
        let session = ready_session(&self.driver).await?;
        let sent = cancellable(None, async move {
            session.client.send_message(&IntentTicket::person(), &token, &first).await.map_err(|error| worded(Action::Send, error))
        })
        .await?;
        log::info!("threads: started a thread");
        Ok(sent.thread().unwrap_or(sent.id))
    }

    /// Replies in a thread from the thread pane. Nothing is sent for empty text.
    pub async fn reply_in_thread(&self, token: String, thread_id: i64, text: String) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.reply_in_thread(token, thread_id, text)).await,
        };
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
    fn here_and_user(&self, token: &str) -> (Option<vox_core::allowed::Here>, vox_core::store::identities::Own) {
        let here = self.driver.key(token).and_then(|key| self.driver.here(&key));
        (here, self.driver.own())
    }
}

#[uniffi::export]
impl Conversation {
    /// The Threads popover opened: the store holds the conversation's threads, the list kept from the last run where
    /// nothing is known yet, then the server's; the view hears `TimelineEvent::Threads` as they change.
    pub fn want_threads(&self) {
        self.inner.account.want_threads(&self.inner.token);
    }

    /// The conversation's threads as the store has them now, newest activity first, each with its new replies.
    pub fn threads(&self) -> ThreadsList {
        let inner = &self.inner;
        let here = self.here_now();
        let Some(view) = inner.account.threads(&inner.token) else { return ThreadsList { threads: None, cached: false, failure: None } };
        let threads = view.threads.map(|rows| rows.iter().map(|row| ThreadItem::shown(&row.info, here.as_ref(), &inner.own, row.new_replies, row.pending)).collect());
        ThreadsList { threads, cached: view.cached, failure: view.failed }
    }

    /// The pane shows thread `thread_id`: the store holds it (what the timeline has of it at once, then the server's
    /// newest page and the thread), and the view hears `TimelineEvent::Threads` as it changes.
    pub fn want_thread(&self, thread_id: i64) {
        self.inner.account.want_thread(&self.inner.token, thread_id);
    }

    /// The pane no longer shows thread `thread_id`.
    pub fn unwant_thread(&self, thread_id: i64) {
        self.inner.account.unwant_thread(&self.inner.token, thread_id);
    }

    /// The page before the oldest message the pane shows, where there are older ones.
    pub fn older_thread(&self, thread_id: i64) {
        self.inner.account.older_thread(&self.inner.token, thread_id);
    }

    /// Thread `thread_id` as the store holds it for the pane, its messages oldest first as bubbles show them (system
    /// messages and hidden ones left out); none while the pane did not want it.
    pub fn thread_page(&self, thread_id: i64) -> Option<ThreadPage> {
        let inner = &self.inner;
        let page = inner.account.thread_page(&inner.token, thread_id)?;
        locked(&inner.shown).thread_pages.extend(page.messages.iter().map(|message| (message.id, message.clone())));
        let here = self.here_now();
        let own_user = &inner.own;
        let mut shown: Vec<MessageView> = Vec::new();
        let mut previous: Option<(String, i64)> = None;
        for message in page.messages.iter().filter(|message| message.is_visible() && !message.is_system()) {
            let own = own_user.is_account(message);
            let author = format!("{:?}/{}", message.actor_type, message.actor_id);
            let grouped = previous.as_ref().is_some_and(|(before, at)| *before == author && message.timestamp - at < rows::GROUP_SECONDS);
            shown.push(inner.message(message, grouped, own, &HashSet::new()));
            previous = Some((author, message.timestamp));
        }
        let info = page.info.as_ref().map(|info| ThreadItem::shown(info, here.as_ref(), own_user, 0, page.pending));
        Some(ThreadPage { info, messages: shown, has_older: page.has_older, loading: page.loading, failure: page.failed })
    }
}

impl Conversation {
    /// What the account may do here now, as the store has it.
    fn here_now(&self) -> Option<vox_core::allowed::Here> {
        self.inner.account.open_view(&self.inner.token).map(|view| view.here)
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
        let item = ThreadItem::of(&info, None, &vox_core::store::identities::Own::user("bob"));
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
