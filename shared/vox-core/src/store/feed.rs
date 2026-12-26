//! The feed (docs/store.md, 7; D7): the core wakes an app once, and the app takes what changed since its last take,
//! as diffs of the rows it draws. Stage 1 has the conversation list's.
//!
//! **A wake, then a take.** The account's driver wakes every list feed as its list changes
//! (`AccountDriver::watch_list`); at most one wake is outstanding until the app takes ([`ListFeed::wake`]), so a busy
//! main thread gets one larger diff, never a queue of them. The take works the view's rows out from the list as it is
//! then and diffs them against what this feed delivered last ([`crate::store::views::diff`]): several changes between
//! two takes are one diff. A feed's rows are the core's ([`crate::store::views::Row`]) or a platform's records made from
//! them (the Mac's, through the bridge): whatever is diffed is what was delivered.

use super::keys::ConversationKey;
use super::views::{self, Keyed, ListDiff, ListRows, ListView};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// Told that something changed for a feed; called on the core's runtime or the caller's thread. Take it to the app's
/// own thread, and take there.
pub trait Listener: Send + Sync {
    fn changed(&self);
}

/// One subscription to the conversation list's view.
pub struct ListFeed<R> {
    listener: Box<dyn Listener>,
    woken: AtomicBool,
    state: Mutex<FeedState<R>>,
}

struct FeedState<R> {
    view: ListView,
    /// What was delivered last; none before the first take, or after a view of another kind.
    delivered: Option<ListRows<R>>,
}

impl<R: Keyed> ListFeed<R> {
    pub fn new(listener: Box<dyn Listener>, view: ListView) -> Self {
        Self { listener, woken: AtomicBool::new(false), state: Mutex::new(FeedState { view, delivered: None }) }
    }

    /// Something the view may show changed: the listener hears, unless a wake is outstanding already.
    pub fn wake(&self) {
        if !self.woken.swap(true, Ordering::AcqRel) {
            self.listener.changed();
        }
    }

    /// The view's parameters now. Changing what shows (another filter) delivers the filter's rows anew, as nothing the
    /// last filter showed holds in it.
    pub fn set_view(&self, view: ListView) {
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.view.show != view.show || state.view.accounts != view.accounts {
            if let Some(delivered) = state.delivered.as_mut() {
                delivered.shown.clear();
            }
        }
        state.view = view;
    }

    pub fn view(&self) -> ListView {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).view.clone()
    }

    /// Delivers anew at the next take: everything, no diff (a new sign-in, say).
    pub fn reset(&self) {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner).delivered = None;
    }

    /// What changed since the last take, from the rows `make` works out for the view (given the filter's rows this
    /// feed delivered last, by key).
    pub fn take(&self, make: impl FnOnce(&ListView, &[ConversationKey]) -> ListRows<R>) -> ListDiff<R> {
        self.woken.store(false, Ordering::Release);
        let mut state = self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let shown_before: Vec<ConversationKey> = state.delivered.as_ref().map(|rows| rows.shown.iter().map(|row| row.key().clone()).collect()).unwrap_or_default();
        let now = make(&state.view, &shown_before);
        let diff = views::diff(state.delivered.as_ref(), &now);
        state.delivered = Some(now);
        diff
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conversations::ConversationList;
    use crate::list_filter::Show;
    use std::sync::atomic::AtomicUsize;
    use std::sync::Arc;
    use talk_api::conversations::Conversation;

    fn ann() -> crate::store::AccountKey {
        crate::store::AccountKey::from_kept("ann@cloud.example.com")
    }

    struct Counting(Arc<AtomicUsize>);

    impl Listener for Counting {
        fn changed(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    fn conversation(token: &str, unread: u32) -> Conversation {
        serde_json::from_value(serde_json::json!({ "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3,
            "lastActivity": 1, "unreadMessages": unread }))
        .unwrap()
    }

    #[test]
    fn one_wake_until_the_take_and_one_diff_for_many_changes() {
        let wakes = Arc::new(AtomicUsize::new(0));
        let feed: ListFeed<views::Row> = ListFeed::new(Box::new(Counting(wakes.clone())), ListView::default());
        let mut list = ConversationList::default();
        list.upsert(conversation("a", 0));
        let first = feed.take(|view, shown| views::rows(&[(ann(), &list)], view, shown));
        assert!(first.reset);
        feed.wake();
        feed.wake();
        list.upsert(conversation("b", 0));
        list.upsert(conversation("a", 2));
        feed.wake();
        assert_eq!(wakes.load(Ordering::SeqCst), 1, "one wake outstanding");
        let second = feed.take(|view, shown| views::rows(&[(ann(), &list)], view, shown));
        assert!(!second.reset);
        assert_eq!(second.conversations.inserted.len(), 1);
        assert_eq!(second.conversations.changed.len(), 1, "two changes, one diff");
        feed.wake();
        assert_eq!(wakes.load(Ordering::SeqCst), 2, "woken again after the take");
    }

    #[test]
    fn the_selected_row_stays_through_the_feed() {
        let feed: ListFeed<views::Row> = ListFeed::new(Box::new(Counting(Arc::default())), ListView { show: Show::Unread, selected: Some("a".into()), ..ListView::default() });
        let mut list = ConversationList::default();
        list.upsert(conversation("a", 1));
        feed.take(|view, shown| views::rows(&[(ann(), &list)], view, shown));
        list.upsert(conversation("a", 0));
        let read = feed.take(|view, shown| views::rows(&[(ann(), &list)], view, shown));
        assert_eq!(read.shown.order, [ann().conversation("a")], "kept while selected");
        feed.set_view(ListView { selected: None, ..feed.view() });
        let moved = feed.take(|view, shown| views::rows(&[(ann(), &list)], view, shown));
        assert_eq!(moved.shown.removed, [ann().conversation("a")]);
    }
}
