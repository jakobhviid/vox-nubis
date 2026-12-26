//! The conversation list's filter (SPEC.md, "The conversation list's filter"), one rule for both apps: the button at
//! the sidebar's top shows the list's conversations or only some of them ([`Show`]), one choice at a time, never
//! combined. Which rows each choice keeps, the row one opened staying while it is read, and what is remembered across
//! launches are decided here, as pure functions over the list ([`rows`]), so a later store and a filter by account sit
//! on top of them: [`ListFilter`] is the filter's whole state, where an Accounts section's choice joins `show`.
//!
//! - **All Conversations:** every conversation not archived (each app draws its favourites as it does).
//! - **Unread:** those with something unread, a breakout room's alerting messages counted in its main conversation
//!   ([`crate::sidebar::row_unread`]).
//! - **Mentions:** unread mentions, and unread messages in one-to-ones and in conversations marked important, as Talk
//!   web's "unread mentions" filter keeps them.
//! - **Favorites:** Talk's favourites, as ordinary rows.
//! - **Archived:** the archived conversations, offered only where the server archives ([`Show::offered`]).
//!
//! The first four leave archived conversations out, as Talk's counters do. Every choice is in the list's order. A
//! search is not filtered: it finds every conversation, archived ones marked.

use talk_api::conversations::{Conversation, ConversationType};

use crate::conversations::{ConversationList, SortOrder};
use crate::i18n::{tr, tr_in};
use crate::store::AccountKey;
use crate::sidebar::{listed, row_unread};

/// What the list shows: the filter's Show section, one at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Show {
    #[default]
    All,
    Unread,
    Mentions,
    Favorites,
    Archived,
}

impl Show {
    /// Every choice, in the menu's order.
    pub const ALL: [Show; 5] = [Self::All, Self::Unread, Self::Mentions, Self::Favorites, Self::Archived];

    /// Its name in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Unread => "unread",
            Self::Mentions => "mentions",
            Self::Favorites => "favorites",
            Self::Archived => "archived",
        }
    }

    /// From its name in the settings; All for anything else.
    pub fn parse(key: &str) -> Self {
        Self::ALL.into_iter().find(|show| show.key() == key).unwrap_or_default()
    }

    /// Whether the choice is kept for the next launch: every one but Archived, so the app always opens on
    /// conversations that are not archived. Choosing Archived leaves the one kept before as it was.
    pub fn remembered(self) -> bool {
        self != Self::Archived
    }

    /// The choice to open with, from the one kept (`key`): never Archived.
    pub fn at_launch(key: &str) -> Self {
        Some(Self::parse(key)).filter(|show| show.remembered()).unwrap_or_default()
    }

    /// Whether the menu offers it: Archived only where the server archives (`can_archive`), or while it shows.
    pub fn offered(self, can_archive: bool, current: Show) -> bool {
        self != Self::Archived || can_archive || current == Self::Archived
    }

    /// Whether the row one opened stays while this choice shows, once it no longer belongs (read), until another is
    /// opened: Unread and Mentions, as Messages keeps a read conversation in its Unread.
    pub fn holds_open_row(self) -> bool {
        matches!(self, Self::Unread | Self::Mentions)
    }

    /// Whether `conversation` belongs among this choice's rows.
    pub fn keeps(self, list: &ConversationList, conversation: &Conversation) -> bool {
        if self == Self::Archived {
            return conversation.is_archived;
        }
        if conversation.is_archived {
            return false;
        }
        match self {
            Self::All => true,
            Self::Unread => row_unread(list, conversation).messages > 0,
            Self::Mentions => {
                let unread = row_unread(list, conversation);
                let personal = matches!(conversation.kind, ConversationType::OneToOne | ConversationType::FormerOneToOne) || conversation.is_important;
                unread.mentioned || conversation.unread_mention_direct || (unread.messages > 0 && personal)
            }
            Self::Favorites => conversation.is_favorite,
            Self::Archived => unreachable!("decided above"),
        }
    }

    /// Its name in the menu, and over the list while it shows.
    pub fn title(self) -> &'static str {
        match self {
            // Translators: the conversation list's filter (the button at the sidebar's top and the Mac's View >
            // Show): every conversation not archived.
            Self::All => tr("All Conversations"),
            // Translators: the conversation list's filter: the conversations with unread messages.
            Self::Unread => tr_in("filter", "Unread"),
            // Translators: the conversation list's filter: unread mentions, and unread messages in one-to-ones and
            // important conversations.
            Self::Mentions => tr_in("filter", "Mentions"),
            // Translators: the conversation list's filter: the favourite conversations.
            Self::Favorites => tr_in("filter", "Favorites"),
            // Translators: the conversation list's filter: the archived conversations.
            Self::Archived => tr_in("filter", "Archived"),
        }
    }

    /// What the list says while this choice keeps nothing: a title, and a line under it. None for All, whose empty
    /// list says nothing of a filter.
    pub fn empty(self) -> Option<(&'static str, &'static str)> {
        Some(match self {
            Self::All => return None,
            // Translators: the conversation list filtered to its unread conversations, while there are none; the
            // line under it.
            Self::Unread => (tr("No Unread Conversations"), tr("Conversations with new messages show here.")),
            // Translators: the conversation list filtered to its unread mentions, while there are none; the line
            // under it.
            Self::Mentions => (tr("No Unread Mentions"), tr("Unread mentions, direct messages and important conversations show here.")),
            // Translators: the conversation list filtered to its favourites, while there are none; the line under it.
            Self::Favorites => (tr("No Favorites"), tr("Add a conversation to Favorites from its menu.")),
            // Translators: the conversation list filtered to its archived conversations, while there are none; the
            // line under it.
            Self::Archived => (tr("No Archived Conversations"), tr("Archive a conversation from its menu to tidy the list.")),
        })
    }
}

/// Whose conversations the list shows: the filter's Accounts section (ROADMAP.md, "More than one account"), set by
/// hand on Linux and by a Focus filter on the Mac. The Dock's and the top bar's count and the summary follow it
/// (`store::app::AppStore::summary`). With one account signed in, All and One are the same list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Accounts {
    #[default]
    All,
    One(AccountKey),
    /// The accounts a Focus filter keeps (the Mac), more than one.
    Several(Vec<AccountKey>),
}

impl Accounts {
    /// Whether account `key`'s conversations show.
    pub fn keeps(&self, key: &AccountKey) -> bool {
        match self {
            Self::All => true,
            Self::One(one) => one == key,
            Self::Several(kept) => kept.contains(key),
        }
    }

    /// The accounts shown with the filter chosen by hand (`self`) while a Focus filter keeps `focus` (the Mac's Focus
    /// filters, docs/store.md, D51): the hand's account where the Focus keeps it, else the Focus's accounts; the
    /// hand's choice alone without a Focus. The hand's choice is kept apart, and comes back as the Focus ends.
    pub fn under_focus(&self, focus: Option<&[AccountKey]>) -> Accounts {
        let Some(focus) = focus.filter(|focus| !focus.is_empty()) else { return self.clone() };
        match self {
            Self::One(one) if focus.contains(one) => Self::One(one.clone()),
            _ if focus.len() == 1 => Self::One(focus[0].clone()),
            _ => Self::Several(focus.to_vec()),
        }
    }
}

/// The filter's whole state: what shows ([`Show`]), and whose ([`Accounts`]).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListFilter {
    pub show: Show,
    pub accounts: Accounts,
}

impl ListFilter {
    /// `show`, of every account.
    pub fn new(show: Show) -> Self {
        Self { show, accounts: Accounts::All }
    }

    /// Whether it shows less than every conversation: the button is filled, and the list is titled with Show All.
    pub fn narrows(&self) -> bool {
        self.show != Show::All || self.accounts != Accounts::All
    }
}

/// The rows the filter keeps, each listed conversation once (breakout rooms are reached from their main conversation),
/// in `order` (`manual`, the person's own order for [`SortOrder::Manual`]), favourites first as the list has them.
///
/// The row one opened stays ([`Show::holds_open_row`]): `open` is the row of the conversation open (its main
/// conversation's for a breakout room, `sidebar::row_token`), and `shown` the rows this filter showed last, empty
/// right after the filter changed. Open and shown before, but no longer belonging (read meanwhile), it keeps its
/// place among them, so the keyboard steps on from where it was; once another is opened it goes.
pub fn rows<'a>(list: &'a ConversationList, order: SortOrder, manual: &[String], filter: &ListFilter, open: Option<&str>, shown: &[String]) -> Vec<&'a Conversation> {
    let show = filter.show;
    let ordered = if show == Show::Archived { list.archived_by(order, manual) } else { list.ordered_by(order, manual) };
    let mut rows: Vec<&Conversation> = ordered.into_iter().filter(|conversation| listed(conversation) && show.keeps(list, conversation)).collect();
    if !show.holds_open_row() {
        return rows;
    }
    let held = open.filter(|token| !rows.iter().any(|row| row.token == *token)).and_then(|token| {
        let at = shown.iter().position(|kept| kept == token)?;
        let conversation = list.get(token).filter(|conversation| listed(conversation) && !conversation.is_archived)?;
        Some((at, conversation))
    });
    if let Some((at, conversation)) = held {
        rows.insert(at.min(rows.len()), conversation);
    }
    rows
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

    fn tokens(rows: &[&Conversation]) -> Vec<String> {
        rows.iter().map(|row| row.token.clone()).collect()
    }

    /// A list with one of each: a favourite read, a group with plain unread messages, a group with a mention, an
    /// unread one-to-one, an important group with unread messages, a read group, and an archived one with a mention.
    fn sample() -> ConversationList {
        let mut favorite = conversation("favorite", 2, 1, 0);
        favorite.is_favorite = true;
        let mut mention = conversation("mention", 2, 6, 2);
        mention.unread_mention = true;
        let mut important = conversation("important", 2, 3, 1);
        important.is_important = true;
        let mut archived = conversation("archived", 2, 9, 1);
        archived.is_archived = true;
        archived.unread_mention = true;
        let mut favorite_archived = conversation("favorite-archived", 2, 8, 0);
        favorite_archived.is_archived = true;
        favorite_archived.is_favorite = true;
        list(vec![
            favorite,
            conversation("chatter", 2, 7, 5),
            mention,
            conversation("direct", 1, 5, 1),
            important,
            conversation("read", 2, 4, 0),
            archived,
            favorite_archived,
        ])
    }

    fn shown(list: &ConversationList, show: Show) -> Vec<String> {
        tokens(&rows(list, SortOrder::LatestActivity, &[], &ListFilter::new(show), None, &[]))
    }

    #[test]
    fn each_choice_keeps_its_rows_in_the_lists_order_and_only_archived_has_the_archived() {
        let all = sample();
        assert_eq!(shown(&all, Show::All), ["favorite", "chatter", "mention", "direct", "read", "important"], "favourites first, then the newest");
        assert_eq!(shown(&all, Show::Unread), ["chatter", "mention", "direct", "important"]);
        assert_eq!(shown(&all, Show::Mentions), ["mention", "direct", "important"], "a mention, a one-to-one, an important one; not plain chatter");
        assert_eq!(shown(&all, Show::Favorites), ["favorite"], "an archived favourite is archived");
        assert_eq!(shown(&all, Show::Archived), ["favorite-archived", "archived"], "favourites first there too");
        let by_name = rows(&all, SortOrder::Name, &[], &ListFilter::new(Show::Unread), None, &[]);
        assert_eq!(tokens(&by_name), ["chatter", "direct", "important", "mention"], "in the order chosen");
        let archived_by_name = rows(&all, SortOrder::Name, &[], &ListFilter::new(Show::Archived), None, &[]);
        assert_eq!(tokens(&archived_by_name), ["favorite-archived", "archived"], "Archived in it too");
    }

    #[test]
    fn a_breakout_room_counts_in_its_main_conversation_and_has_no_row() {
        let mut room = conversation("room", 2, 9, 2);
        room.object_type = "room".into();
        room.object_id = "main".into();
        room.unread_mention = true;
        let rooms = list(vec![conversation("main", 2, 1, 0), room]);
        assert_eq!(shown(&rooms, Show::Unread), ["main"]);
        assert_eq!(shown(&rooms, Show::Mentions), ["main"]);
        assert_eq!(shown(&rooms, Show::All), ["main"]);
    }

    #[test]
    fn the_row_one_opened_stays_in_its_place_once_read_until_another_is_opened() {
        let before = list(vec![conversation("a", 2, 9, 1), conversation("b", 1, 8, 1), conversation("c", 1, 7, 1)]);
        let filter = ListFilter::new(Show::Mentions);
        let shown_before = tokens(&rows(&before, SortOrder::LatestActivity, &[], &filter, Some("b"), &[]));
        assert_eq!(shown_before, ["b", "c"], "a group's plain message is no mention");
        // b is read while open.
        let after = list(vec![conversation("a", 2, 9, 1), conversation("b", 1, 8, 0), conversation("c", 1, 7, 1)]);
        let held = rows(&after, SortOrder::LatestActivity, &[], &filter, Some("b"), &shown_before);
        assert_eq!(tokens(&held), ["b", "c"], "kept where it was");
        let unread = ListFilter::new(Show::Unread);
        assert_eq!(tokens(&rows(&after, SortOrder::LatestActivity, &[], &unread, Some("b"), &["a".into(), "b".into(), "c".into()])), ["a", "b", "c"]);
        // Another opened: it goes.
        assert_eq!(tokens(&rows(&after, SortOrder::LatestActivity, &[], &filter, Some("c"), &shown_before)), ["c"]);
        // Not shown by this filter before (just switched, or opened from elsewhere): not added.
        assert_eq!(tokens(&rows(&after, SortOrder::LatestActivity, &[], &filter, Some("b"), &[])), ["c"]);
        // Archived meanwhile: it goes, as Archived is where it is now.
        let mut gone = conversation("b", 1, 8, 0);
        gone.is_archived = true;
        let archived = list(vec![gone, conversation("c", 1, 7, 1)]);
        assert_eq!(tokens(&rows(&archived, SortOrder::LatestActivity, &[], &filter, Some("b"), &shown_before)), ["c"]);
        // Other choices hold nothing.
        let favorites = ListFilter::new(Show::Favorites);
        assert!(rows(&after, SortOrder::LatestActivity, &[], &favorites, Some("b"), &shown_before).is_empty());
    }

    #[test]
    fn every_choice_but_archived_is_remembered_and_archived_is_offered_where_the_server_archives() {
        for show in Show::ALL {
            assert_eq!(Show::parse(show.key()), show);
            assert_eq!(Show::at_launch(show.key()), if show == Show::Archived { Show::All } else { show });
        }
        assert_eq!(Show::at_launch("something else"), Show::All);
        assert!(!Show::Archived.remembered() && Show::Mentions.remembered());
        assert!(!Show::Archived.offered(false, Show::All));
        assert!(Show::Archived.offered(true, Show::All));
        assert!(Show::Archived.offered(false, Show::Archived), "while it shows");
        assert!(Show::Favorites.offered(false, Show::All));
        assert!(!ListFilter::default().narrows() && ListFilter::new(Show::Unread).narrows());
        let work = AccountKey::from_kept("ann@work.example.com");
        assert!(ListFilter { show: Show::All, accounts: Accounts::One(work.clone()) }.narrows(), "one account's alone");
        assert!(Accounts::All.keeps(&work) && Accounts::One(work.clone()).keeps(&work));
        assert!(!Accounts::One(work).keeps(&AccountKey::from_kept("ann@home.example.org")));
        assert!(Show::All.empty().is_none() && Show::ALL.iter().skip(1).all(|show| show.empty().is_some()));
    }

    #[test]
    fn a_focus_keeps_its_accounts_and_the_hands_choice_within_them() {
        let (work, home, club) = (AccountKey::from_kept("ann@work.example.com"), AccountKey::from_kept("ann@home.example.org"), AccountKey::from_kept("ann@club.example.net"));
        // No Focus: the hand's choice.
        assert_eq!(Accounts::One(home.clone()).under_focus(None), Accounts::One(home.clone()));
        assert_eq!(Accounts::All.under_focus(Some(&[])), Accounts::All, "a Focus keeping none filters nothing");
        // A Focus of one account: that one, whatever the hand chose.
        assert_eq!(Accounts::All.under_focus(Some(std::slice::from_ref(&work))), Accounts::One(work.clone()));
        assert_eq!(Accounts::One(home.clone()).under_focus(Some(std::slice::from_ref(&work))), Accounts::One(work.clone()));
        // Of two: both, or the hand's one where the Focus keeps it.
        let two = [work.clone(), club.clone()];
        let both = Accounts::All.under_focus(Some(&two));
        assert!(both.keeps(&work) && both.keeps(&club) && !both.keeps(&home));
        assert_eq!(Accounts::One(club.clone()).under_focus(Some(&two)), Accounts::One(club));
        assert_eq!(Accounts::One(home).under_focus(Some(&two)), Accounts::Several(two.to_vec()));
    }
}
