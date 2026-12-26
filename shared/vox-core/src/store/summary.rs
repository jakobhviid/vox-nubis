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

use super::keys::{AccountKey, ConversationKey};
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

/// The summary over the accounts the list's filter keeps (`list_filter::Accounts`, docs/store.md 9): what the Dock's
/// and the top bar's count and the menus show with more than one account. One account's is its own summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppSummary {
    /// The accounts' counts added: their conversations are their own.
    pub unread_conversations: usize,
    /// The newest conversation counted, on whichever account.
    pub first_unread: Option<ConversationKey>,
    pub badge: Badge,
}

/// One account's part of the [`AppSummary`]: its summary, and when its newest counted conversation was last active.
#[derive(Clone, Debug)]
pub struct Part {
    pub account: AccountKey,
    pub summary: AccountSummary,
    pub newest: Option<i64>,
    pub ringing: bool,
}

/// The accounts' summaries merged, in the order they signed in (the first wins a tie for the newest). `in_call`:
/// this client is in a call, on any account.
pub fn merged(parts: &[Part], in_call: bool) -> AppSummary {
    let unread_conversations = parts.iter().map(|part| part.summary.unread_conversations).sum();
    let mut first: Option<(&Part, i64)> = None;
    for part in parts.iter().filter(|part| part.summary.first_unread.is_some()) {
        let newest = part.newest.unwrap_or(i64::MIN);
        if first.is_none_or(|(_, best)| newest > best) {
            first = Some((part, newest));
        }
    }
    let first_unread = first.and_then(|(part, _)| part.summary.first_unread.as_ref().map(|token| part.account.conversation(token.as_str())));
    let ringing = parts.iter().any(|part| part.ringing);
    AppSummary { unread_conversations, first_unread, badge: badge(ringing, in_call, unread_conversations > 0) }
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
            let rows = rows(&[(AccountKey::from_kept("ann@cloud.example.com"), list)], &ListView { show, count_all, ..ListView::default() }, &[]);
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

    #[test]
    fn the_summary_of_two_accounts_adds_their_counts_and_follows_the_filter() {
        let work = AccountKey::from_kept("ann@work.example.com");
        let home = AccountKey::from_kept("ann@home.example.org");
        let at_work = list(vec![conversation("bob", 1, 10, 3, false, 0), conversation("design", 2, 40, 1, true, 0)]);
        let at_home = list(vec![conversation("mum", 1, 30, 1, false, 0)]);
        let part = |account: &AccountKey, list: &ConversationList, ringing: bool| {
            let summary = summary(list, ringing, false);
            let newest = summary.first_unread.as_deref().and_then(|token| list.get(token)).map(|conversation| conversation.last_activity);
            Part { account: account.clone(), summary, newest, ringing }
        };
        let both = merged(&[part(&work, &at_work, false), part(&home, &at_home, false)], false);
        assert_eq!(both.unread_conversations, 3);
        assert_eq!(both.first_unread, Some(work.conversation("design")), "the newest of either");
        assert_eq!(both.badge, Badge::Unread);
        let home_alone = merged(&[part(&home, &at_home, false)], false);
        assert_eq!((home_alone.unread_conversations, home_alone.first_unread), (1, Some(home.conversation("mum"))), "the filter on home alone");
        assert_eq!(merged(&[part(&work, &at_work, false), part(&home, &at_home, true)], false).badge, Badge::Ringing, "a ring on either");
        assert_eq!(merged(&[], true), AppSummary { unread_conversations: 0, first_unread: None, badge: Badge::InCall });
    }
}
