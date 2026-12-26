//! Running in the background (docs/mac-design.md and DESIGN.md, "Running in the background"): what the Mac's menu
//! bar item and Dock badge, and Linux's top bar icon and launcher count, show, from the conversation list, and their
//! menus' own words. The count is of conversations with unread messages that alert ([`alerts`], as each one's
//! notification level allows), archived ones too. A breakout room counts in its main conversation, which the sidebar
//! lists in its stead: a room with such messages counts its main conversation once, with the main conversation's own
//! and its other rooms'. The badge is the most pressing state: a call ringing, then the call this client is in, then
//! unread messages.

use crate::conversations::{alerts, ConversationList};
use crate::i18n::{fill, tr, tr_n};
use crate::product;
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

/// What the menu bar item and the Dock icon show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Background {
    /// How many conversations have unread messages that alert, a breakout room's in its main conversation: the Dock
    /// icon's badge and the launcher's count, and the menus' "New Messages in 3 Conversations".
    pub unread_conversations: usize,
    /// The newest of them, which that menu item opens: for a breakout room, its main conversation, whose bar leads to
    /// the room.
    pub first_unread: Option<String>,
    pub badge: Badge,
}

/// The background's view of `list`. `ringing`: a call rings here; `in_call`: this client is in a call.
pub fn background(list: &ConversationList, ringing: bool, in_call: bool) -> Background {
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
    Background { unread_conversations: counted.len(), first_unread: counted.first().map(|token| token.to_string()), badge: badge(ringing, in_call, !counted.is_empty()) }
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

/// The menu's item that shows the main window: "Open Vox Nubis".
pub fn open_title() -> String {
    // Translators: an item of the top bar icon's menu (the menu bar icon's on the Mac) that opens the window. {app} is
    // Vox Nubis.
    fill(tr("Open {app}"), &[("app", &product::NAME)])
}

/// The menu's item that opens the newest conversation with unread messages, while there are some.
pub fn new_messages_title(conversations: usize) -> String {
    // Translators: an item of the top bar icon's menu (the menu bar icon's on the Mac), and its tooltip, while
    // conversations have unread messages that notify; the item opens the newest of them. {count} is how many
    // conversations.
    let text = tr_n("New Messages in {count} Conversation", "New Messages in {count} Conversations", conversations as u64);
    fill(text, &[("count", &conversations)])
}

/// The menu's line for the call this client is in: "Call: Design review", or with how long it has run where the menu
/// says it ("Call: Design review · 12:04", the Mac's).
pub fn call_line(name: &str, length: Option<&str>) -> String {
    match length {
        // Translators: the top bar icon's tooltip and menu while one is in a call: {name} is the conversation's name.
        None => fill(tr("Call: {name}"), &[("name", &name)]),
        // Translators: the menu bar item's line for the call one is in, on the Mac: {name} is the conversation's name,
        // {length} how long the call has run (12:04).
        Some(length) => fill(tr("Call: {name} · {length}"), &[("name", &name), ("length", &length)]),
    }
}

/// The menu's last item.
pub fn quit_title() -> String {
    // Translators: the last item of the top bar icon's menu. {app} is Vox Nubis.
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
    fn the_call_line_names_the_conversation_and_its_length() {
        assert_eq!(call_line("Design review", None), "Call: Design review");
        assert_eq!(call_line("Design review", Some("12:04")), "Call: Design review · 12:04");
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

    fn room(token: &str, main: &str, activity: i64, unread: u32) -> Conversation {
        let mut room = conversation(token, 2, activity, unread, true, 0);
        room.object_type = "room".into();
        room.object_id = main.into();
        room
    }

    #[test]
    fn breakout_rooms_are_counted_in_their_main_conversation() {
        let quiet_main = list(vec![conversation("main", 2, 5, 0, false, 0), room("room", "main", 10, 2)]);
        let view = background(&quiet_main, false, false);
        assert_eq!((view.unread_conversations, view.first_unread.as_deref()), (1, Some("main")), "the room's message counts, opening its main conversation");
        assert_eq!(view.badge, Badge::Unread);
        let both = list(vec![conversation("main", 2, 5, 3, true, 0), room("one", "main", 10, 2), room("two", "main", 20, 1), conversation("bob", 1, 1, 1, false, 0)]);
        assert_eq!(background(&both, false, false).unread_conversations, 2, "the main conversation and its rooms once, and Bob");
        let orphan = list(vec![room("room", "gone", 10, 2)]);
        assert_eq!(background(&orphan, false, false).first_unread.as_deref(), Some("room"), "without its main conversation, a room counts as itself");
    }

    #[test]
    fn the_menu_says_how_many() {
        assert_eq!(new_messages_title(1), "New Messages in 1 Conversation");
        assert_eq!(new_messages_title(3), "New Messages in 3 Conversations");
        assert_eq!((open_title().as_str(), quit_title().as_str()), ("Open Vox Nubis", "Quit Vox Nubis"));
    }
}
