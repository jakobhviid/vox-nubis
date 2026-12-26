//! Views over the store (docs/store.md, 2.5): a query with parameters, whose result the feed diffs against what was
//! delivered ([`crate::store::feed`]). Stage 1 has the conversation list's.
//!
//! **The list's view** ([`ListView`]): what to show (the filter's Show: All Conversations, Unread, Mentions,
//! Favorites, Archived; and a tag, which no app offers yet), the order (Talk's orders, Vox Nubis's, the person's own),
//! the search's text, the row selected (Unread and Mentions keep it once read, until the selection moves: the rule
//! of `list_filter::rows`, given what this view delivered last), and whether the Archived badge counts every unread
//! one. The rows come in the sidebar's sections (`sidebar::sections`): the order held under the pointer stays the
//! apps' (it is about the pointer).
//!
//! **Diffs** ([`diff`]): per section, what was removed, inserted, moved and changed, and the order now, so an app
//! keeps its rows by token and redraws only what changed; a row that only moved is not sent again.

use crate::conversations::{ConversationList, SortOrder};
use crate::list_filter::{ListFilter, Show};
use crate::sidebar::{self, RowUnread};
use talk_api::conversations::Conversation;

/// What the list's view asks for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListView {
    pub order: SortOrder,
    /// The person's own order, by token, for [`SortOrder::Manual`].
    pub manual: Vec<String>,
    /// The search field's text; empty for none. A search finds every conversation, archived ones too, unfiltered.
    pub search: String,
    pub show: Show,
    /// Only the conversations under this tag of the account's (Talk 24's tags); none for every one.
    pub tag: Option<String>,
    /// The conversation selected (open), whose row Unread and Mentions keep once it is read.
    pub selected: Option<String>,
    /// The Archived badge counts every unread archived conversation, not only those that need the person.
    pub count_all: bool,
}

/// A row as the core makes it: the conversation as it shows, and its unread badge with its breakout rooms'.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub conversation: Conversation,
    pub unread: RowUnread,
}

/// What a diff keys rows by and compares them on.
pub trait Keyed: Clone + PartialEq {
    fn key(&self) -> &str;
}

impl Keyed for Row {
    fn key(&self) -> &str {
        &self.conversation.token
    }
}

/// The list in its sections, as a view asks.
#[derive(Clone, Debug, PartialEq)]
pub struct ListRows<R> {
    pub favorites: Vec<R>,
    /// The rest not archived; while searching, the archived matches after them.
    pub conversations: Vec<R>,
    /// While the filter narrows the list, its rows alone; empty for All Conversations and while searching.
    pub shown: Vec<R>,
    /// The Archived filter's badge (`sidebar::Sections::archived_badge`), zero while Archived shows.
    pub archived_badge: usize,
    pub archived_attention: bool,
}

impl<R> Default for ListRows<R> {
    fn default() -> Self {
        Self { favorites: Vec::new(), conversations: Vec::new(), shown: Vec::new(), archived_badge: 0, archived_attention: false }
    }
}

impl<R> ListRows<R> {
    /// The same sections with each row made into another kind (the bridge's records).
    pub fn map<T>(self, mut make: impl FnMut(R) -> T) -> ListRows<T> {
        ListRows {
            favorites: self.favorites.into_iter().map(&mut make).collect(),
            conversations: self.conversations.into_iter().map(&mut make).collect(),
            shown: self.shown.into_iter().map(&mut make).collect(),
            archived_badge: self.archived_badge,
            archived_attention: self.archived_attention,
        }
    }
}

/// The list's rows for `view`. `shown_before`: the filter's rows this view delivered last, by token, for the
/// selected row staying once read; empty after the filter changed.
pub fn rows(list: &ConversationList, view: &ListView, shown_before: &[String]) -> ListRows<Row> {
    // The selected row is its conversation's, a breakout room's main conversation's (rooms have no row).
    let selected = view.selected.as_deref().map(|token| list.get(token).map_or(token, |conversation| sidebar::row_token(list, conversation)).to_string());
    let wanted = sidebar::Wanted {
        order: view.order,
        manual: &view.manual,
        search: &view.search,
        filter: ListFilter::new(view.show),
        open: selected.as_deref(),
        shown: shown_before,
        count_all: view.count_all,
    };
    let sections = sidebar::sections(list, &wanted);
    let tagged = |conversation: &&Conversation| view.tag.as_ref().is_none_or(|tag| conversation.tag_ids.contains(tag));
    let row = |conversation: &Conversation| Row { conversation: conversation.clone(), unread: sidebar::row_unread(list, conversation) };
    let make = |conversations: Vec<&Conversation>| conversations.into_iter().filter(tagged).map(row).collect::<Vec<Row>>();
    ListRows {
        favorites: make(sections.favorites),
        conversations: make(sections.conversations),
        shown: make(sections.shown),
        // The badge leads to Archived: none while it shows.
        archived_badge: if view.show == Show::Archived { 0 } else { sections.archived_badge },
        archived_attention: view.show != Show::Archived && sections.archived_attention,
    }
}

/// One section's changes from what was delivered to now.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionDiff<R> {
    /// Rows gone from the section, by token.
    pub removed: Vec<String>,
    /// Rows new in it, with their place.
    pub inserted: Vec<(usize, R)>,
    /// Rows still in it whose place among the rows kept changed, by token, with their place now.
    pub moved: Vec<(String, usize)>,
    /// Rows still in it that changed (whether they moved or not).
    pub changed: Vec<R>,
    /// The section's rows now, by token, in order.
    pub order: Vec<String>,
}

impl<R> SectionDiff<R> {
    /// Nothing changed in the section.
    pub fn is_empty(&self) -> bool {
        self.removed.is_empty() && self.inserted.is_empty() && self.moved.is_empty() && self.changed.is_empty()
    }
}

/// The list's changes from what was delivered to now.
#[derive(Clone, Debug, PartialEq)]
pub struct ListDiff<R> {
    /// Everything is new (the first take, or a new view of another kind): the sections' rows are all in `inserted`.
    pub reset: bool,
    pub favorites: SectionDiff<R>,
    pub conversations: SectionDiff<R>,
    pub shown: SectionDiff<R>,
    pub archived_badge: usize,
    pub archived_attention: bool,
}

impl<R> ListDiff<R> {
    /// Nothing changed at all.
    pub fn is_empty(&self) -> bool {
        !self.reset && self.favorites.is_empty() && self.conversations.is_empty() && self.shown.is_empty()
    }
}

/// One section's diff from `before` to `after`.
pub fn section_diff<R: Keyed>(before: &[R], after: &[R]) -> SectionDiff<R> {
    let after_keys: Vec<&str> = after.iter().map(Keyed::key).collect();
    let removed: Vec<String> = before.iter().map(Keyed::key).filter(|key| !after_keys.contains(key)).map(str::to_string).collect();
    let before_by_key: std::collections::HashMap<&str, &R> = before.iter().map(|row| (row.key(), row)).collect();
    let mut inserted = Vec::new();
    let mut changed = Vec::new();
    for (place, row) in after.iter().enumerate() {
        match before_by_key.get(row.key()) {
            None => inserted.push((place, row.clone())),
            Some(known) if *known != row => changed.push(row.clone()),
            Some(_) => {}
        }
    }
    // Moved: the fewest rows kept whose moving gives the new order, those outside the longest run of rows kept that
    // are in their old order still.
    let old_place: std::collections::HashMap<&str, usize> = before.iter().enumerate().map(|(place, row)| (row.key(), place)).collect();
    let kept: Vec<(usize, &str)> = after_keys.iter().enumerate().filter_map(|(place, key)| old_place.get(key).map(|_| (place, *key))).collect();
    let staying = longest_in_order(&kept.iter().map(|(_, key)| old_place[key]).collect::<Vec<usize>>());
    let moved = kept.iter().enumerate().filter(|(index, _)| !staying.contains(index)).map(|(_, (place, key))| ((*key).to_string(), *place)).collect();
    SectionDiff { removed, inserted, moved, changed, order: after_keys.into_iter().map(str::to_string).collect() }
}

/// The indices of a longest strictly rising run (not necessarily adjacent) in `values`.
fn longest_in_order(values: &[usize]) -> std::collections::HashSet<usize> {
    // Patience sorting: `tails[length]` is the index ending the best run of `length + 1` found so far.
    let mut tails: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = vec![None; values.len()];
    for (index, value) in values.iter().enumerate() {
        let at = tails.partition_point(|tail| values[*tail] < *value);
        previous[index] = at.checked_sub(1).map(|before| tails[before]);
        if at == tails.len() {
            tails.push(index);
        } else {
            tails[at] = index;
        }
    }
    let mut run = std::collections::HashSet::new();
    let mut next = tails.last().copied();
    while let Some(index) = next {
        run.insert(index);
        next = previous[index];
    }
    run
}

/// The list's diff from what was delivered (`None`: nothing yet, a reset) to `after`.
pub fn diff<R: Keyed>(before: Option<&ListRows<R>>, after: &ListRows<R>) -> ListDiff<R> {
    let empty = ListRows::default();
    let reset = before.is_none();
    let before = before.unwrap_or(&empty);
    ListDiff {
        reset,
        favorites: section_diff(&before.favorites, &after.favorites),
        conversations: section_diff(&before.conversations, &after.conversations),
        shown: section_diff(&before.shown, &after.shown),
        archived_badge: after.archived_badge,
        archived_attention: after.archived_attention,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::conversations::ConversationList as Fetched;

    fn conversation(token: &str, kind: u8, activity: i64, unread: u32) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": kind, "displayName": token, "participantType": 3, "lastActivity": activity,
            "unreadMessages": unread
        }))
        .unwrap()
    }

    fn list(conversations: Vec<Conversation>) -> ConversationList {
        let mut list = ConversationList::default();
        list.apply(Fetched { conversations, talk_hash: None, modified_before: Some(1) }, None, 0);
        list
    }

    fn tokens(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(Keyed::key).collect()
    }

    /// One of each: a favourite read, a group with plain unread messages, a group with a mention, an unread
    /// one-to-one, an important group with unread messages, a read group under a tag, and two archived ones, one with
    /// a mention.
    fn sample() -> ConversationList {
        let mut favorite = conversation("favorite", 2, 1, 0);
        favorite.is_favorite = true;
        let mut mention = conversation("mention", 2, 6, 2);
        mention.unread_mention = true;
        let mut important = conversation("important", 2, 3, 1);
        important.is_important = true;
        let mut read = conversation("read", 2, 4, 0);
        read.tag_ids = vec!["work".into()];
        let mut archived = conversation("archived", 2, 9, 1);
        archived.is_archived = true;
        archived.unread_mention = true;
        let mut quiet = conversation("quiet", 2, 8, 3);
        quiet.is_archived = true;
        list(vec![favorite, conversation("chatter", 2, 7, 5), mention, conversation("direct", 1, 5, 1), important, read, archived, quiet])
    }

    #[test]
    fn the_filters_sections_and_counts() {
        let all = sample();
        let view = |show: Show| ListView { show, ..ListView::default() };
        let every = rows(&all, &view(Show::All), &[]);
        assert_eq!(tokens(&every.favorites), ["favorite"]);
        assert_eq!(tokens(&every.conversations), ["chatter", "mention", "direct", "read", "important"]);
        assert!(every.shown.is_empty(), "All Conversations draws the sections");
        assert_eq!((every.archived_badge, every.archived_attention), (1, true), "the badge counts what needs the person");
        let counting_all = rows(&all, &ListView { count_all: true, ..view(Show::All) }, &[]);
        assert_eq!(counting_all.archived_badge, 2, "or every unread one");
        assert_eq!(tokens(&rows(&all, &view(Show::Unread), &[]).shown), ["chatter", "mention", "direct", "important"]);
        assert_eq!(tokens(&rows(&all, &view(Show::Mentions), &[]).shown), ["mention", "direct", "important"]);
        assert_eq!(tokens(&rows(&all, &view(Show::Favorites), &[]).shown), ["favorite"]);
        assert_eq!(tokens(&rows(&all, &view(Show::Archived), &[]).shown), ["archived", "quiet"]);
        let tagged = rows(&all, &ListView { tag: Some("work".into()), ..view(Show::All) }, &[]);
        assert_eq!((tokens(&tagged.favorites), tokens(&tagged.conversations)), (vec![], vec!["read"]), "a tag narrows every section");
        let by_name = rows(&all, &ListView { order: SortOrder::Name, ..view(Show::Unread) }, &[]);
        assert_eq!(tokens(&by_name.shown), ["chatter", "direct", "important", "mention"], "in the order chosen");
        let searching = rows(&all, &ListView { search: "qu".into(), ..view(Show::Unread) }, &[]);
        assert_eq!(tokens(&searching.conversations), ["quiet"], "a search finds archived ones, unfiltered");
        assert!(searching.shown.is_empty());
        let mention = every.conversations.iter().find(|row| row.key() == "mention").unwrap();
        assert_eq!(mention.unread, RowUnread { messages: 2, mentioned: true });
    }

    #[test]
    fn show_unread_keeps_the_selected_row_until_the_selection_moves() {
        let mut all = list(vec![conversation("a", 2, 3, 2), conversation("b", 2, 2, 1), conversation("c", 2, 1, 4)]);
        let view = ListView { show: Show::Unread, selected: Some("b".into()), ..ListView::default() };
        let first = rows(&all, &view, &[]);
        assert_eq!(tokens(&first.shown), ["a", "b", "c"]);
        // "b" is read while it is selected: it keeps its place.
        all.upsert(conversation("b", 2, 2, 0));
        let delivered: Vec<String> = first.shown.iter().map(|row| row.key().to_string()).collect();
        let read = rows(&all, &view, &delivered);
        assert_eq!(tokens(&read.shown), ["a", "b", "c"]);
        assert_eq!(read.shown[1].unread.messages, 0, "shown read, in its place");
        // The selection moves on: it goes.
        let moved = ListView { selected: Some("c".into()), ..view };
        let delivered: Vec<String> = read.shown.iter().map(|row| row.key().to_string()).collect();
        assert_eq!(tokens(&rows(&all, &moved, &delivered).shown), ["a", "c"]);
    }

    #[test]
    fn the_list_view_moves_rows_rather_than_replacing_them() {
        let mut all = list(vec![conversation("a", 2, 3, 0), conversation("b", 2, 2, 0), conversation("c", 2, 1, 0)]);
        let view = ListView::default();
        let before = rows(&all, &view, &[]);
        let first = diff(None, &before);
        assert!(first.reset);
        assert_eq!(first.conversations.inserted.len(), 3, "the first take has every row");
        // "c" gets a message: it moves to the top, unchanged otherwise but for its activity.
        let mut newer = conversation("c", 2, 9, 0);
        all.upsert(newer.clone());
        let after = rows(&all, &view, &[]);
        let moved = diff(Some(&before), &after);
        assert!(!moved.reset);
        assert!(moved.conversations.removed.is_empty() && moved.conversations.inserted.is_empty(), "{moved:?}");
        assert_eq!(moved.conversations.moved, [("c".to_string(), 0)]);
        assert_eq!(moved.conversations.order, ["c", "a", "b"]);
        assert_eq!(tokens(&moved.conversations.changed), ["c"], "its activity changed");
        // Only the order changes (by name now, the rows themselves the same): no row is sent again.
        let by_name = ListView { order: SortOrder::Name, ..ListView::default() };
        let named = rows(&all, &by_name, &[]);
        let reordered = diff(Some(&after), &named);
        assert!(reordered.conversations.changed.is_empty() && reordered.conversations.inserted.is_empty());
        assert_eq!(reordered.conversations.order, ["a", "b", "c"]);
        assert!(!reordered.conversations.moved.is_empty());
        // Nothing at all changed: an empty diff.
        assert!(diff(Some(&named), &rows(&all, &by_name, &[])).is_empty());
        newer.is_archived = true;
        all.upsert(newer);
        let archived = diff(Some(&named), &rows(&all, &by_name, &[]));
        assert_eq!(archived.conversations.removed, ["c"]);
        assert_eq!(archived.archived_badge, 0, "read, so nothing needs the person");
    }
}
