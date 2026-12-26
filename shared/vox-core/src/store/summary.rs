//! The account's summary (docs/store.md, stage 4a): what the Mac's menu bar item and Dock badge, and Linux's top bar
//! icon and launcher count, show, worked out from the list as it shows (`AccountList::list`, what was done here
//! included), so a conversation marked read here leaves the count at once and one muted elsewhere at the next list.
//! The count is of conversations with unread messages that alert ([`alerts`], as each one's notification level
//! allows), archived ones too, whatever the list's filter shows. A breakout room counts in its main conversation,
//! which the sidebar lists in its stead: a room with such messages counts its main conversation once, with the main
//! conversation's own and its other rooms'. The badge is the most pressing state: a call ringing, then the call this
//! client is in, then unread messages.
//!
//! The Archived filter's badge is not here: it follows a list view's filter and Count Every Unread
//! ([`crate::store::views::rows`]), and two views may differ.

use crate::conversations::{alerts, ConversationList};
use crate::sidebar::row_token;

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

/// What the menu bar item, the Dock icon and the top bar icon show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AccountSummary {
    /// How many conversations have unread messages that alert, a breakout room's in its main conversation: the Dock
    /// icon's badge and the launcher's count, and the menus' "New Messages in 3 Conversations".
    pub unread_conversations: usize,
    /// The newest of them, which that menu item opens: for a breakout room, its main conversation, whose bar leads to
    /// the room.
    pub first_unread: Option<String>,
    pub badge: Badge,
}

/// The summary of `list` (as it shows). `ringing`: a call rings here; `in_call`: this client is in a call.
pub fn summary(list: &ConversationList, ringing: bool, in_call: bool) -> AccountSummary {
    let mut unread: Vec<_> = list.all().filter(|conversation| conversation.unread_messages > 0 && alerts(conversation)).collect();
    unread.sort_by(|left, right| right.last_activity.cmp(&left.last_activity).then_with(|| left.token.cmp(&right.token)));
    // Where each counts: a room in its main conversation, while the list has it; a conversation of its own otherwise.
    let mut counted: Vec<&str> = Vec::new();
    for conversation in unread {
        let token = row_token(list, conversation);
        if !counted.contains(&token) {
            counted.push(token);
        }
    }
    AccountSummary { unread_conversations: counted.len(), first_unread: counted.first().map(|token| token.to_string()), badge: badge(ringing, in_call, !counted.is_empty()) }
}

/// The most pressing state: `ringing`, a call rings here; `in_call`, this client is in a call; `unread`, conversations
/// have unread messages that alert.
pub fn badge(ringing: bool, in_call: bool, unread: bool) -> Badge {
    if ringing {
        Badge::Ringing
    } else if in_call {
        Badge::InCall
    } else if unread {
        Badge::Unread
    } else {
        Badge::None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list_filter::Show;
    use crate::store::views::{rows, ListView};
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
        let view = summary(&shown, false, false);
        assert_eq!(view.unread_conversations, 4, "a one-to-one, a mention, a group on every message, an archived one-to-one");
        assert_eq!(view.first_unread.as_deref(), Some("archived"), "the newest");
        assert_eq!(view.badge, Badge::Unread);
    }

    #[test]
    fn the_most_pressing_badge_wins() {
        let quiet = list(vec![conversation("group", 2, 40, 5, false, 0)]);
        assert_eq!(summary(&quiet, false, false), AccountSummary { unread_conversations: 0, first_unread: None, badge: Badge::None });
        let unread = list(vec![conversation("bob", 1, 10, 3, false, 0)]);
        assert_eq!(summary(&unread, false, true).badge, Badge::InCall);
        assert_eq!(summary(&unread, true, true).badge, Badge::Ringing);
    }

    fn room(token: &str, main: &str, activity: i64, unread: u32) -> Conversation {
        let mut room = conversation(token, 2, activity, unread, true, 0);
        room.object_type = "room".into();
        room.object_id = main.into();
        room
    }

    #[test]
    fn breakout_rooms_are_counted_in_their_main_conversation() {
        let quiet_main = list(vec![conversation("main", 2, 5, 0, false, 0), room("room", "main", 10, 2)]);
        let view = summary(&quiet_main, false, false);
        assert_eq!((view.unread_conversations, view.first_unread.as_deref()), (1, Some("main")), "the room's message counts, opening its main conversation");
        assert_eq!(view.badge, Badge::Unread);
        let both = list(vec![conversation("main", 2, 5, 3, true, 0), room("one", "main", 10, 2), room("two", "main", 20, 1), conversation("bob", 1, 1, 1, false, 0)]);
        assert_eq!(summary(&both, false, false).unread_conversations, 2, "the main conversation and its rooms once, and Bob");
        let orphan = list(vec![room("room", "gone", 10, 2)]);
        assert_eq!(summary(&orphan, false, false).first_unread.as_deref(), Some("room"), "without its main conversation, a room counts as itself");
    }

    /// The Dock's and the top bar's count follows each conversation's notification level and not the filter; the
    /// Archived badge follows the filter (none while Archived shows) and Count Every Unread.
    #[test]
    fn the_badge_counts_follow_the_filter_and_the_setting() {
        let archived = |token: &str, kind: u8, mention: bool, level: u8| {
            let mut conversation = conversation(token, kind, 30, 2, mention, level);
            conversation.is_archived = true;
            conversation
        };
        let conversations = vec![
            conversation("bob", 1, 10, 3, false, 0),
            conversation("group", 2, 20, 5, false, 0),
            archived("old-bob", 1, false, 0),
            archived("old-group", 2, false, 0),
        ];
        let shown = list(conversations.clone());
        for show in [Show::All, Show::Unread, Show::Archived] {
            assert_eq!(summary(&shown, false, false).unread_conversations, 2, "{show:?}: Bob and the archived one-to-one, whatever shows");
        }
        let badge = |list: &ConversationList, show: Show, count_all: bool| {
            let rows = rows(list, &ListView { show, count_all, ..ListView::default() }, &[]);
            (rows.archived_badge, rows.archived_attention)
        };
        assert_eq!(badge(&shown, Show::All, false), (1, true), "what needs the person");
        assert_eq!(badge(&shown, Show::Unread, true), (2, true), "or every unread one");
        assert_eq!(badge(&shown, Show::Archived, false), (0, false), "none while Archived shows");
        assert_eq!(badge(&shown, Show::Archived, true), (0, false));

        // Bob set to Off and the group to every message, elsewhere: the next list moves the count.
        let mut changed = conversations;
        changed[0].notification_level = 3;
        changed[1].notification_level = 1;
        let shown = list(changed);
        let summary = summary(&shown, false, false);
        assert_eq!((summary.unread_conversations, summary.first_unread.as_deref()), (2, Some("old-bob")), "the group and the archived one-to-one");
    }
}
