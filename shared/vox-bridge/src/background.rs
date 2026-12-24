//! Running in the background on the Mac (ROADMAP.md, M3, step 10; docs/mac-design.md, "Running in the background"):
//! what the menu bar item and the Dock icon's badge show, and the menu's words. What counts is the core's
//! (`vox_core::background`, the count Linux's top bar icon marks); Swift draws it as it comes.

use vox_core::background::{self as core_background, Badge};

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
}

impl From<core_background::Background> for BackgroundView {
    fn from(view: core_background::Background) -> Self {
        let count = view.unread_conversations;
        Self {
            unread_conversations: u32::try_from(count).unwrap_or(u32::MAX),
            first_unread: view.first_unread,
            badge: view.badge.into(),
            open_title: core_background::open_title(),
            new_messages_title: if count == 0 { String::new() } else { core_background::new_messages_title(count) },
            quit_title: core_background::quit_title(),
        }
    }
}

#[uniffi::export]
impl Account {
    /// What the menu bar item and the Dock icon show now, read again with each `ListUpdated`. The call badges wait
    /// for calls on the Mac (step 12): until then no call rings or is joined here as the menu would show it.
    pub fn background(&self) -> BackgroundView {
        let list = self.driver.list();
        core_background::background(&list, false, false).into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_view_carries_the_count_and_the_words() {
        let view = BackgroundView::from(core_background::Background { unread_conversations: 2, first_unread: Some("t".into()), badge: Badge::Unread });
        assert_eq!((view.unread_conversations, view.first_unread.as_deref(), view.badge), (2, Some("t"), MenuBarBadge::Unread));
        assert_eq!(view.new_messages_title, "New Messages in 2 Conversations");
        assert_eq!((view.open_title.as_str(), view.quit_title.as_str()), ("Open Vox Nubis", "Quit Vox Nubis"));
        let none = BackgroundView::from(core_background::Background { unread_conversations: 0, first_unread: None, badge: Badge::None });
        assert_eq!((none.new_messages_title.as_str(), none.badge), ("", MenuBarBadge::None));
    }
}
