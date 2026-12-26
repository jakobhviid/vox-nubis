//! Running in the background on the Mac (ROADMAP.md, M3, step 10; docs/mac-design.md, "Running in the background"):
//! what the menu bar item and the Dock icon's badge show, and the menu's words. What counts is the store's
//! (`vox_core::store::summary`, the count Linux's top bar icon marks), and so are the call rows' words: the ring's from
//! the core's announcement, the call's line from `background::call_line`; Swift draws it as it comes.

use vox_core::background as core_background;
use vox_core::store::summary::{AppSummary, Badge};

use crate::account::Account;

/// The menu bar item's badge, the most pressing first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MenuBarBadge {
    Ringing,
    InCall,
    Unread,
    None,
}

impl From<Badge> for MenuBarBadge {
    fn from(badge: Badge) -> Self {
        match badge {
            Badge::Ringing => Self::Ringing,
            Badge::InCall => Self::InCall,
            Badge::Unread => Self::Unread,
            Badge::None => Self::None,
        }
    }
}

/// A call ringing here, as the menu bar item's menu offers it: "Bob is calling" with Answer, Answer with Video and
/// Decline (Join, Join with Video and Dismiss for a group's call).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BackgroundRing {
    pub token: String,
    pub title: String,
    pub answer: String,
    pub answer_with_video: String,
    pub decline: String,
}

/// The call this client is in or joining, as the menu bar item's menu offers it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BackgroundCall {
    pub token: String,
    /// The conversation's name, for its line (`background_call_line`).
    pub name: String,
}

/// What the menu bar item and the Dock icon show, with the menu's words in the person's language.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BackgroundView {
    /// Conversations with unread messages that alert: the Dock icon's badge (zero shows none).
    pub unread_conversations: u32,
    /// The newest of them, which "New Messages in N Conversations" opens.
    pub first_unread: Option<String>,
    pub badge: MenuBarBadge,
    /// "Open Vox Nubis".
    pub open_title: String,
    /// "New Messages in 3 Conversations"; empty while there are none.
    pub new_messages_title: String,
    /// "Quit Vox Nubis".
    pub quit_title: String,
    /// A call ringing here, the first if several do: the badge says so, the Dock icon bounces, the menu offers it.
    pub ringing: Option<BackgroundRing>,
    /// The call this client is in or joining.
    pub call: Option<BackgroundCall>,
}

/// The menu bar item's line for the call this client is in, with how long it has run once connected: "Call: Design
/// review · 12:04", or "Call: Design review".
#[uniffi::export]
pub fn background_call_line(name: String, seconds: Option<u64>) -> String {
    core_background::call_line(&name, seconds.map(vox_core::mini_call::length).as_deref())
}

/// The summary over every account (`vox_core::store::app::AppStore::summary`); Swift opens the newest by its token,
/// the app showing one account.
impl From<AppSummary> for BackgroundView {
    fn from(view: AppSummary) -> Self {
        let count = view.unread_conversations;
        Self {
            unread_conversations: u32::try_from(count).unwrap_or(u32::MAX),
            first_unread: view.first_unread.map(|key| key.token),
            badge: view.badge.into(),
            open_title: core_background::open_title(),
            new_messages_title: if count == 0 { String::new() } else { core_background::new_messages_title(count) },
            quit_title: core_background::quit_title(),
            ringing: None,
            call: None,
        }
    }
}

#[uniffi::export]
impl Account {
    /// What the menu bar item and the Dock icon show now, read again with each `ListUpdated`, each ring's start and
    /// end and each change of this client's call: the store's summary (`AccountDriver::summary`), the call ringing
    /// here (the core's ringer, the first in the list if several ring) and the call this client is in or joining
    /// (`CallControls`).
    pub fn background(&self) -> BackgroundView {
        // Every account's ringing and call, named as Swift names them (`crate::app`).
        let mut ringing = None;
        for (key, driver) in self.app.store.drivers() {
            let list = driver.list();
            let ringing_tokens = driver.ringing();
            ringing = list.all().find(|conversation| ringing_tokens.contains(&conversation.token)).map(|conversation| {
                let announcement = vox_core::calls::announce(conversation);
                let (answer, answer_with_video, decline) = announcement.buttons();
                BackgroundRing {
                    token: self.app.named(&key.conversation(&conversation.token)),
                    title: announcement.notification_title(),
                    answer: answer.to_string(),
                    answer_with_video: answer_with_video.to_string(),
                    decline: decline.to_string(),
                }
            });
            if ringing.is_some() {
                break;
            }
        }
        let call = self.app.store.calls().current_call().and_then(|key| {
            let conversation = self.app.store.conversation(&key)?;
            Some(BackgroundCall { name: conversation.display_name.clone(), token: self.app.named(&key) })
        });
        // The count follows the filter's account, as the list does (docs/store.md, D27).
        let accounts = match self.app.account_filter() {
            Some(key) if self.app.kept_accounts().len() > 1 => vox_core::list_filter::Accounts::One(vox_core::store::AccountKey::from_kept(key)),
            _ => vox_core::list_filter::Accounts::All,
        };
        let summary = self.app.store.summary(&accounts);
        let first_unread = summary.first_unread.as_ref().map(|key| self.app.named(key));
        let mut view = BackgroundView::from(summary);
        view.first_unread = first_unread;
        view.ringing = ringing;
        view.call = call;
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_carries_the_count_and_the_words() {
        let first = vox_core::store::AccountKey::from_kept("ann@cloud.example").conversation("t");
        let view = BackgroundView::from(AppSummary { unread_conversations: 2, first_unread: Some(first), badge: Badge::Unread });
        assert_eq!((view.unread_conversations, view.first_unread.as_deref(), view.badge), (2, Some("t"), MenuBarBadge::Unread));
        assert_eq!(view.new_messages_title, "New Messages in 2 Conversations");
        assert_eq!((view.open_title.as_str(), view.quit_title.as_str()), ("Open Vox Nubis", "Quit Vox Nubis"));
        let none = BackgroundView::from(AppSummary { unread_conversations: 0, first_unread: None, badge: Badge::None });
        assert_eq!((none.new_messages_title.as_str(), none.badge), ("", MenuBarBadge::None));
        assert_eq!((none.ringing, none.call), (None, None));
    }

    #[test]
    fn the_call_line_has_the_length_once_known() {
        assert_eq!(background_call_line("Design review".into(), Some(724)), "Call: Design review · 12:04");
        assert_eq!(background_call_line("Design review".into(), None), "Call: Design review");
    }
}
