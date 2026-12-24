//! Running in the background on the Mac (docs/mac-design.md, "Running in the background"): what the menu bar item
//! and the Dock icon's badge show, from the conversation list, and the menu's own words. The count is the one Linux's
//! top bar icon marks: conversations with unread messages that alert ([`alerts`], as each one's notification level
//! allows), archived ones too. The badge is the most pressing state, as Linux's icon has it: a call ringing, then the
//! call this client is in, then unread messages.

use crate::conversations::{alerts, ConversationList};
use crate::i18n::{fill, tr, tr_n};
use crate::product;
use crate::sidebar::listed;

/// The menu bar item's badge, the most pressing first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Badge {
    /// A call rings here: a handset cut out of a disc.
    Ringing,
    /// This client is in a call: a handset.
    InCall,
    /// Unread messages that alert: a dot.
    Unread,
    None,
}

/// What the menu bar item and the Dock icon show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Background {
    /// How many conversations have unread messages that alert: the Dock icon's badge, and the menu's "New Messages in
    /// 3 Conversations".
    pub unread_conversations: usize,
    /// The newest of them, which that menu item opens.
    pub first_unread: Option<String>,
    pub badge: Badge,
}

/// The background's view of `list`. `ringing`: a call rings here; `in_call`: this client is in a call.
pub fn background(list: &ConversationList, ringing: bool, in_call: bool) -> Background {
    let mut unread: Vec<_> =
        list.all().filter(|conversation| listed(conversation) && conversation.unread_messages > 0 && alerts(conversation)).collect();
    unread.sort_by(|left, right| right.last_activity.cmp(&left.last_activity).then_with(|| left.token.cmp(&right.token)));
    let badge = if ringing {
        Badge::Ringing
    } else if in_call {
        Badge::InCall
    } else if unread.is_empty() {
        Badge::None
    } else {
        Badge::Unread
    };
    Background { unread_conversations: unread.len(), first_unread: unread.first().map(|conversation| conversation.token.clone()), badge }
}

/// The menu's item that shows the main window: "Open Vox Nubis".
pub fn open_title() -> String {
    // The same item of Linux's top bar icon.
    fill(tr("Open {app}"), &[("app", &product::NAME)])
}

/// The menu's item that opens the newest conversation with unread messages, while there are some.
pub fn new_messages_title(conversations: usize) -> String {
    // Translators: an item of the Mac's menu bar icon's menu, shown while conversations have unread messages that
    // notify; it opens the newest of them. {count} is how many conversations.
    let text = tr_n("New Messages in {count} Conversation", "New Messages in {count} Conversations", conversations as u64);
    fill(text, &[("count", &conversations)])
}

/// The menu's last item.
pub fn quit_title() -> String {
    fill(tr("Quit {app}"), &[("app", &product::NAME)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::conversations::{Conversation, ConversationList as Fetched};

    fn conversation(token: &str, kind: u8, activity: i64, unread: u32, mention: bool, level: u8) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": kind, "displayName": token, "participantType": 3, "lastActivity": activity,
            "unreadMessages": unread, "unreadMention": mention, "notificationLevel": level
        }))
        .unwrap()
    }

    fn list(conversations: Vec<Conversation>) -> ConversationList {
        let mut list = ConversationList::default();
        list.apply(Fetched { conversations, talk_hash: None, modified_before: Some(1) }, None, 0);
        list
    }

    #[test]
    fn counts_conversations_whose_messages_alert() {
        let mut archived = conversation("archived", 1, 50, 2, false, 0);
        archived.is_archived = true;
        let shown = list(vec![
            conversation("bob", 1, 10, 3, false, 0),
            conversation("group", 2, 40, 5, false, 0),
            conversation("mentioned", 2, 20, 1, true, 0),
            conversation("loud", 2, 30, 1, false, 1),
            conversation("muted", 1, 60, 4, false, 3),
            conversation("read", 1, 70, 0, false, 0),
            archived,
        ]);
        let view = background(&shown, false, false);
        assert_eq!(view.unread_conversations, 4, "a one-to-one, a mention, a group on every message, an archived one-to-one");
        assert_eq!(view.first_unread.as_deref(), Some("archived"), "the newest");
        assert_eq!(view.badge, Badge::Unread);
    }

    #[test]
    fn the_most_pressing_badge_wins() {
        let quiet = list(vec![conversation("group", 2, 40, 5, false, 0)]);
        assert_eq!(background(&quiet, false, false), Background { unread_conversations: 0, first_unread: None, badge: Badge::None });
        let unread = list(vec![conversation("bob", 1, 10, 3, false, 0)]);
        assert_eq!(background(&unread, false, true).badge, Badge::InCall);
        assert_eq!(background(&unread, true, true).badge, Badge::Ringing);
    }

    #[test]
    fn breakout_rooms_are_counted_in_their_main_conversation() {
        let mut room = conversation("room", 2, 10, 2, true, 0);
        room.object_type = "room".into();
        room.object_id = "main".into();
        assert_eq!(background(&list(vec![room]), false, false).unread_conversations, 0);
    }

    #[test]
    fn the_menu_says_how_many() {
        assert_eq!(new_messages_title(1), "New Messages in 1 Conversation");
        assert_eq!(new_messages_title(3), "New Messages in 3 Conversations");
        assert_eq!((open_title().as_str(), quit_title().as_str()), ("Open Vox Nubis", "Quit Vox Nubis"));
    }
}
