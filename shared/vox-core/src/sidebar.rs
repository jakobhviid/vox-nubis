//! The sidebar's conversation list in its sections, as the Mac shows it (docs/mac-design.md, "The sidebar"), on the
//! rules Linux's list follows (`vox-nubis`'s `render_list`): breakout rooms are reached from their main conversation
//! and not listed; a search filters by name and finds archived conversations too, after the rest; favourites come
//! first in every order ([`ConversationList::ordered_by`]); the Archived badge counts what needs the person
//! ([`archived_badge`]); the filter's rows are [`crate::list_filter::rows`] ([`Sections::shown`]). Go to Conversation
//! (⌘K) ranks its matches here ([`quick_switch`]), and rows that hold still under the pointer keep their places here
//! ([`held_order`]).

use crate::conversations::{alerts, archived_badge, ConversationList, SortOrder};
use crate::list_filter::ListFilter;
use quickpick::{Candidate, Entry, Kind, Pattern, Query, Ranker, Store};
use talk_api::conversations::{Conversation, ConversationType};

/// How long rows hold still after the pointer moved over the list, so a click aimed at one row never opens another:
/// a list that changes meanwhile keeps the rows shown in their places until the pointer rests or leaves.
pub const POINTER_REST: std::time::Duration = std::time::Duration::from_secs(4);

/// The list in the sidebar's sections, each in the chosen order.
#[derive(Debug, Default)]
pub struct Sections<'a> {
    /// Talk's favourites, the same on every device.
    pub favorites: Vec<&'a Conversation>,
    /// The rest not archived; while searching, the archived matches after them.
    pub conversations: Vec<&'a Conversation>,
    /// While the filter narrows the list (Unread, Mentions, Favorites, Archived), its rows alone
    /// ([`crate::list_filter::rows`]); empty for All Conversations and while searching, which finds every one.
    pub shown: Vec<&'a Conversation>,
    /// The filter's Archived badge ([`archived_badge`]): what in them needs the person, or with `count_all` every
    /// unread one.
    pub archived_badge: usize,
    /// Whether something archived needs the person (a mention, a one-to-one's message, a call): the badge in the
    /// accent colour.
    pub archived_attention: bool,
}

/// Whether a conversation has a row of its own: breakout rooms are reached from their main conversation, as in
/// Talk's web client.
pub fn listed(conversation: &Conversation) -> bool {
    conversation.breakout_parent().is_none()
}

/// The row a conversation shows in, by token: a breakout room's main conversation while the list has it, else its
/// own. The background's count ([`crate::background`]) and the rows' badges ([`row_unread`]) both count by it.
pub fn row_token<'a>(list: &ConversationList, conversation: &'a Conversation) -> &'a str {
    conversation.breakout_parent().filter(|main| list.get(main).is_some_and(listed)).unwrap_or(conversation.token.as_str())
}

/// What a row's unread badge shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowUnread {
    pub messages: u32,
    pub mentioned: bool,
}

/// The most a capsule counts: above it, "99+".
pub const CAPSULE_MOST: u32 = 99;

/// A row's unread count as a capsule (DESIGN.md, "Presence and unread"): unread is a count, never a dot, which on a
/// picture means presence. The capsule says the count ("7", "99+" above [`CAPSULE_MOST`]) or "@" while one was
/// mentioned, and is in the accent colour while its messages alert the person (the notification level: all messages,
/// or mentions with one among them), grey otherwise (mentions only with none, or notifications off). A screen reader
/// hears the count in words (`conversations::unread_words`), mention or not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Capsule {
    pub text: String,
    pub accent: bool,
}

impl Capsule {
    /// The capsule for `unread` messages in `conversation` (its level decides the colour); none while nothing is unread.
    pub fn of(conversation: &Conversation, unread: RowUnread) -> Option<Self> {
        use talk_api::conversations::NotificationLevel;
        if unread.messages == 0 {
            return None;
        }
        let accent = match conversation.notifications().effective(conversation.kind) {
            NotificationLevel::Never => false,
            NotificationLevel::Always => true,
            _ => unread.mentioned,
        };
        Some(Capsule { text: capsule_text(unread.messages, unread.mentioned), accent })
    }
}

/// A capsule's text: "@" while one was mentioned, the count up to [`CAPSULE_MOST`], "99+" above.
pub fn capsule_text(count: u32, mentioned: bool) -> String {
    if mentioned {
        "@".to_string()
    } else if count > CAPSULE_MOST {
        format!("{CAPSULE_MOST}+")
    } else {
        count.to_string()
    }
}

/// A row's unread badge: the conversation's own unread messages, and those of its breakout rooms that alert
/// ([`alerts`]), which the background counts in it too; a mention in a room marks the row as mentioned. A room's
/// messages that do not alert stay in the room, so a moderator's main conversation does not fill with every room's
/// talk.
pub fn row_unread(list: &ConversationList, conversation: &Conversation) -> RowUnread {
    let mut unread = RowUnread { messages: conversation.unread_messages, mentioned: conversation.unread_mention };
    let rooms = list.all().filter(|room| room.token != conversation.token && room.unread_messages > 0 && alerts(room) && row_token(list, room) == conversation.token);
    for room in rooms {
        unread.messages = unread.messages.saturating_add(room.unread_messages);
        unread.mentioned |= room.unread_mention;
    }
    unread
}

/// A conversation as the engine matches it by name, its id its token; archived, a tier lower.
fn candidate(conversation: &Conversation) -> Candidate {
    Candidate::new(Entry::new(conversation.token.clone(), Kind::Place, conversation.display_name.clone()).rank_offset(u8::from(conversation.is_archived)))
}

/// Whether a conversation's name matches what is typed in the search field, as Go To matches it (`quickpick`): every
/// word, in any order, folded ("aarhus" finds "Århus"), at a word's start, inside a word, or as its initials.
pub fn matches(conversation: &Conversation, filter: &str) -> bool {
    matches_pattern(conversation, &Pattern::new(filter))
}

fn matches_pattern(conversation: &Conversation, pattern: &Pattern) -> bool {
    pattern.is_empty() || pattern.matches(&candidate(conversation)).is_some()
}

/// What the sidebar asks the list for: its order (`manual`, the person's own order by token for
/// [`SortOrder::Manual`]), the search's text (empty: no search), the filter with the open row and the rows it showed
/// last ([`crate::list_filter::rows`]), and whether the Archived badge counts every unread one (`count_all`).
#[derive(Clone, Debug, Default)]
pub struct Wanted<'w> {
    pub order: SortOrder,
    pub manual: &'w [String],
    pub search: &'w str,
    pub filter: ListFilter,
    pub open: Option<&'w str>,
    pub shown: &'w [String],
    pub count_all: bool,
}

/// The list in its sections, as `wanted` asks.
pub fn sections<'a>(list: &'a ConversationList, wanted: &Wanted) -> Sections<'a> {
    let archived: Vec<&Conversation> = list.archived().into_iter().filter(|conversation| listed(conversation)).collect();
    let badge = archived_badge(archived.iter().copied(), wanted.count_all);
    let attention = archived_badge(archived.iter().copied(), false) > 0;
    let pattern = Pattern::new(wanted.search);
    let found = |conversation: &&Conversation| listed(conversation) && matches_pattern(conversation, &pattern);
    let (favorites, mut conversations): (Vec<&Conversation>, Vec<&Conversation>) =
        list.ordered_by(wanted.order, wanted.manual).into_iter().filter(found).partition(|conversation| conversation.is_favorite);
    let searching = !wanted.search.trim().is_empty();
    let shown = if searching {
        conversations.extend(archived.iter().copied().filter(found));
        Vec::new()
    } else if wanted.filter.narrows() {
        crate::list_filter::rows(list, wanted.order, wanted.manual, &wanted.filter, wanted.open, wanted.shown)
    } else {
        Vec::new()
    };
    Sections { favorites, conversations, shown, archived_badge: badge, archived_attention: attention }
}

/// The conversations the desktop's own index may hold (the Mac's Spotlight; SPEC.md, "The Mac's own integration"):
/// those the list shows as rows, by name and picture, but never one marked sensitive, whose name the person keeps out
/// of what others see, nor the changelog, which is Talk's news and no conversation of the person's. The system keeps
/// its index outside the app, so what goes in is only what may be seen on the Mac's own search.
pub fn system_indexed(list: &ConversationList) -> Vec<&Conversation> {
    list.all()
        .filter(|conversation| listed(conversation) && !conversation.is_sensitive && conversation.kind != ConversationType::Changelog)
        .collect()
}

/// Go to Conversation's matches for what is typed, at most `limit`, ranked as Go To ranks them (`quickpick`: the
/// whole name, then its start or initials, then word starts, then anywhere; archived ones a tier lower); with nothing
/// typed, the unread first, then the most recent.
pub fn quick_switch<'a>(list: &'a ConversationList, term: &str, limit: usize) -> Vec<&'a Conversation> {
    let listed: Vec<&Conversation> = list.all().filter(|conversation| listed(conversation)).collect();
    let query = Query::parse(term);
    if query.pattern.is_empty() {
        let mut found = listed;
        found.sort_by(|left, right| {
            (right.unread_messages > 0)
                .cmp(&(left.unread_messages > 0))
                .then(right.last_activity.cmp(&left.last_activity))
                .then_with(|| left.display_name.to_lowercase().cmp(&right.display_name.to_lowercase()))
        });
        found.truncate(limit);
        return found;
    }
    let query = Query { commands_only: false, ..query };
    let candidates: Vec<Candidate> = listed.iter().map(|conversation| candidate(conversation)).collect();
    let store = Store::new();
    let by_token: std::collections::HashMap<&str, &Conversation> = listed.iter().map(|conversation| (conversation.token.as_str(), *conversation)).collect();
    Ranker::new(&store, std::time::SystemTime::now())
        .rank(&query, &candidates)
        .iter()
        .filter_map(|hit| by_token.get(hit.id()).copied())
        .take(limit)
        .collect()
}

/// The order to show while the pointer is over the list ([`POINTER_REST`]): the rows `shown` keep their places, those
/// gone leave, and new ones come in below them, so nothing under the pointer moves. `wanted` is the order the list
/// would have; it takes over once the pointer rests.
pub fn held_order(shown: &[String], wanted: &[String]) -> Vec<String> {
    let mut order: Vec<String> = shown.iter().filter(|token| wanted.contains(token)).cloned().collect();
    order.extend(wanted.iter().filter(|token| !shown.contains(token)).cloned());
    order
}

/// Next or Previous Conversation (and Unread, given only the unread rows): the conversation `by` rows on from `open`
/// among `shown`, the list as shown, wrapping round; the first (or, going back, the last) when none of them is open.
/// None when nothing is shown.
pub fn step(shown: &[String], open: Option<&str>, by: isize) -> Option<String> {
    if shown.is_empty() {
        return None;
    }
    let count = shown.len() as isize;
    let next = match open.and_then(|open| shown.iter().position(|token| token == open)) {
        Some(at) => (at as isize + by).rem_euclid(count),
        None if by > 0 => 0,
        None => count - 1,
    };
    shown.get(next as usize).cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::list_filter::Show;
    use talk_api::conversations::ConversationList as Fetched;

    fn conversation(token: &str, name: &str, activity: i64, favorite: bool, archived: bool, unread: u32) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": name, "participantType": 3, "lastActivity": activity,
            "isFavorite": favorite, "isArchived": archived, "unreadMessages": unread
        }))
        .unwrap()
    }

    #[test]
    fn a_capsule_counts_says_at_for_a_mention_and_is_blue_while_it_alerts() {
        let with = |kind: u8, level: u8| -> Conversation {
            serde_json::from_value(serde_json::json!({
                "id": 1, "token": "t", "type": kind, "displayName": "T", "participantType": 3, "lastActivity": 1,
                "unreadMessages": 3, "notificationLevel": level
            }))
            .unwrap()
        };
        let unread = |messages: u32, mentioned: bool| RowUnread { messages, mentioned };
        assert_eq!(Capsule::of(&with(2, 0), unread(0, false)), None, "nothing when read");
        // A group by default alerts on mentions: grey for plain messages, the accent and "@" for a mention.
        assert_eq!(Capsule::of(&with(2, 0), unread(3, false)), Some(Capsule { text: "3".into(), accent: false }));
        assert_eq!(Capsule::of(&with(2, 0), unread(3, true)), Some(Capsule { text: "@".into(), accent: true }));
        // A one-to-one, and a group on all messages, alert on every message.
        assert_eq!(Capsule::of(&with(1, 0), unread(3, false)).map(|capsule| capsule.accent), Some(true));
        assert_eq!(Capsule::of(&with(2, 1), unread(120, false)), Some(Capsule { text: "99+".into(), accent: true }));
        // Notifications off: grey, a mention too.
        assert_eq!(Capsule::of(&with(1, 3), unread(3, true)), Some(Capsule { text: "@".into(), accent: false }));
        assert_eq!(capsule_text(99, false), "99");
        assert_eq!(capsule_text(100, false), "99+");
    }

    fn list(conversations: Vec<Conversation>) -> ConversationList {
        let mut list = ConversationList::default();
        list.apply(Fetched { conversations, talk_hash: None, modified_before: Some(1) }, None, 0);
        list
    }

    fn tokens(conversations: &[&Conversation]) -> Vec<String> {
        conversations.iter().map(|conversation| conversation.token.clone()).collect()
    }

    fn room(token: &str, main: &str, unread: u32, mention: bool, level: u8) -> Conversation {
        let mut room = conversation(token, token, 1, false, false, unread);
        room.object_type = "room".into();
        room.object_id = main.into();
        room.unread_mention = mention;
        room.notification_level = level;
        room
    }

    #[test]
    fn the_systems_index_leaves_out_sensitive_conversations_breakout_rooms_and_the_changelog() {
        let mut secret = conversation("secret", "Board", 3, false, false, 0);
        secret.is_sensitive = true;
        let mut news = conversation("news", "Talk updates", 2, false, false, 0);
        news.kind = ConversationType::Changelog;
        let all = list(vec![
            conversation("team", "Team", 5, true, false, 0),
            conversation("old", "Old project", 1, false, true, 0),
            secret,
            news,
            room("room", "team", 0, false, 0),
        ]);
        let mut indexed = tokens(&system_indexed(&all));
        indexed.sort();
        assert_eq!(indexed, vec!["old", "team"], "the archived one stays findable; sensitive, the changelog and a breakout room do not go in");
    }

    #[test]
    fn a_breakout_rooms_unread_that_alerts_shows_in_its_main_conversations_row() {
        let rooms = list(vec![
            conversation("main", "Workshop", 5, false, false, 0),
            room("mentioned", "main", 2, true, 0),
            room("chatter", "main", 7, false, 0),
            room("loud", "main", 1, false, 1),
            room("orphan", "gone", 3, true, 0),
        ]);
        let main = rooms.get("main").unwrap();
        assert_eq!(row_unread(&rooms, main), RowUnread { messages: 3, mentioned: true }, "the mention's room and the room on every message, not the chatter");
        let summary = crate::store::summary::summary(&rooms, false, false);
        assert_eq!(summary.unread_conversations, 2, "the main conversation, and the room without one");
        assert_eq!(row_token(&rooms, rooms.get("mentioned").unwrap()), "main");
        assert_eq!(row_token(&rooms, rooms.get("orphan").unwrap()), "orphan", "a room whose main conversation is not in the list is its own row");
        let read = list(vec![conversation("main", "Workshop", 5, false, false, 4), room("mentioned", "main", 0, false, 0)]);
        assert_eq!(row_unread(&read, read.get("main").unwrap()), RowUnread { messages: 4, mentioned: false }, "read in the room, the main conversation's own");
    }

    #[test]
    fn the_sections_split_favourites_the_rest_the_archive_and_the_unread() {
        let mut room = conversation("room", "Room 1", 9, false, false, 0);
        room.object_type = "room".into();
        room.object_id = "design".into();
        let mut mention = conversation("old", "Old project", 1, false, true, 2);
        mention.unread_mention = true;
        let all = list(vec![
            conversation("design", "Design review", 5, true, false, 1),
            conversation("lunch", "Lunch", 7, false, false, 0),
            conversation("release", "Release planning", 8, false, false, 3),
            mention,
            conversation("quiet", "Quiet archive", 2, false, true, 4),
            room,
        ]);
        let shown = sections(&all, &Wanted::default());
        assert_eq!(tokens(&shown.favorites), ["design"]);
        assert_eq!(tokens(&shown.conversations), ["release", "lunch"], "the breakout room is not listed");
        assert!(shown.shown.is_empty(), "All Conversations has no rows of its own");
        assert_eq!((shown.archived_badge, shown.archived_attention), (1, true));
        assert_eq!(sections(&all, &Wanted { count_all: true, ..Default::default() }).archived_badge, 2);
        let filtered = |show| tokens(&sections(&all, &Wanted { filter: ListFilter::new(show), ..Default::default() }).shown);
        assert_eq!(filtered(Show::Archived), ["quiet", "old"]);
        assert_eq!(filtered(Show::Unread), ["design", "release"], "favourites first, archived ones left out");
    }

    #[test]
    fn a_search_filters_by_name_and_finds_the_archive_after_the_rest() {
        let all = list(vec![
            conversation("design", "Design review", 5, true, false, 1),
            conversation("review", "Code Review", 7, false, false, 0),
            conversation("old", "Old review", 9, false, true, 0),
            conversation("lunch", "Lunch", 8, false, false, 0),
        ]);
        let search = |search, show| sections(&all, &Wanted { search, filter: ListFilter::new(show), ..Default::default() });
        let shown = search(" REVIEW", Show::All);
        assert_eq!(tokens(&shown.favorites), ["design"]);
        assert_eq!(tokens(&shown.conversations), ["review", "old"]);
        assert!(shown.shown.is_empty());
        assert_eq!(tokens(&search("review design", Show::All).favorites), ["design"], "words in any order");
        let in_unread = search("review", Show::Unread);
        assert_eq!((tokens(&in_unread.favorites), tokens(&in_unread.conversations)), (vec!["design".to_string()], vec!["review".to_string(), "old".to_string()]), "a search finds every one, whatever the filter");
        assert!(in_unread.shown.is_empty());
    }

    #[test]
    fn go_to_conversation_ranks_as_go_to_does_and_shows_unread_then_recent_with_nothing_typed() {
        let all = list(vec![
            conversation("a", "Weekly sync", 9, false, false, 0),
            conversation("b", "Sync notes", 1, false, false, 0),
            conversation("c", "Async ideas", 5, false, true, 2),
            conversation("d", "Lunch", 10, false, false, 0),
            conversation("e", "Århus kontoret", 3, false, false, 0),
        ]);
        assert_eq!(tokens(&quick_switch(&all, "sync", 10)), ["b", "a", "c"], "the start, a word's start, then inside a word");
        assert_eq!(tokens(&quick_switch(&all, "aarhus", 10)), ["e"]);
        assert_eq!(tokens(&quick_switch(&all, "ak", 10)), ["e"], "initials");
        assert_eq!(tokens(&quick_switch(&all, "", 2)), ["c", "d"], "nothing typed: unread, then recent");
    }

    #[test]
    fn rows_under_the_pointer_keep_their_places() {
        let shown: Vec<String> = ["a", "b", "c"].map(String::from).to_vec();
        let wanted: Vec<String> = ["new", "c", "a"].map(String::from).to_vec();
        assert_eq!(held_order(&shown, &wanted), ["a", "c", "new"]);
    }

    #[test]
    fn stepping_wraps_round_and_starts_at_an_end() {
        let shown: Vec<String> = ["a", "b", "c"].iter().map(|token| token.to_string()).collect();
        assert_eq!(step(&shown, Some("b"), 1).as_deref(), Some("c"));
        assert_eq!(step(&shown, Some("c"), 1).as_deref(), Some("a"), "past the last, the first");
        assert_eq!(step(&shown, Some("a"), -1).as_deref(), Some("c"), "before the first, the last");
        assert_eq!(step(&shown, None, 1).as_deref(), Some("a"), "none open: the first going on");
        assert_eq!(step(&shown, Some("gone"), -1).as_deref(), Some("c"), "one not shown: the last going back");
        assert_eq!(step(&[], Some("a"), 1), None);
    }
}
