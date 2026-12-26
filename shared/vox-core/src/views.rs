//! The places one open conversation shows (ARCHITECTURE.md, "One conversation in two places"): the main window's
//! timeline, and the call window's chat panel (Linux) or Chat inspector (the Mac) for the call's conversation. One
//! [`crate::conversation::ConversationDriver`] runs the conversation for all of them, so there is one timeline, one
//! outbox, one wait for new messages and one signaling session however many places show it; this module decides who
//! hears what, and keeps what a view joining late needs.
//!
//! **Who hears what:**
//! - The timeline, the typing line, previews, an upload's progress, a read marker the server took, Mark Unread from
//!   Here's marker, a failure of the connection being over, and the conversation gone: every view.
//! - The answer to one view's command (a problem, a change said in passing, a message taken back into the composer, a
//!   message gone to, an edit refused, Mark Unread from Here failing, the page into a gap it asked for): that view
//!   alone, or the first view left when it has closed meanwhile, so a message taken back is never lost.
//! - What only the app does once (the conversation fetched again after a refusal, the account signed out, a problem
//!   nobody asked about, such as the outbox's retries): the first view.
//! - The draft and the "New Messages" line, as one view changes them: the other views.
//!
//! **What the views share:** the conversation shows while any view shows (the shorter wait), the person looks while
//! any view shows in a window with the focus (the session's state, `crate::attention`),
//! one's own typing is told while any view's composer has text, and the draft (its text and the reply being written)
//! and the "New Messages" line are the conversation's, kept here for a view that joins.

use crate::conversation::{ConversationEvent, ConversationPlatform, ConversationStore, PreparedFile, Snapshot};
use crate::drafts::Draft;
use crate::session::FileReferences;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// A view's number among the conversation's views.
pub(crate) type ViewId = u64;

/// Who hears an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Audience {
    All,
    /// The view whose command it answers; the first view when that one has closed, or nobody asked.
    Asker,
    First,
}

/// Who hears `event`, by the rules in the module's docs.
fn audience(event: &ConversationEvent) -> Audience {
    match event {
        ConversationEvent::Timeline(_)
        | ConversationEvent::Typing(_)
        | ConversationEvent::Preview { .. }
        | ConversationEvent::Progress { .. }
        | ConversationEvent::ReadChanged
        | ConversationEvent::Changed
        | ConversationEvent::ProblemOver(_)
        | ConversationEvent::Gone => Audience::All,
        ConversationEvent::Problem(_)
        | ConversationEvent::Done(_)
        | ConversationEvent::TakenBack { .. }
        | ConversationEvent::Revealed { .. }
        | ConversationEvent::EditFailed { .. } => Audience::Asker,
        // Told by the views themselves, to the others (`Views::set_draft`, `Views::move_line`).
        ConversationEvent::Draft(_) | ConversationEvent::Line(_) => Audience::All,
        ConversationEvent::SignedOut => Audience::First,
    }
}

struct View {
    id: ViewId,
    platform: Arc<dyn ConversationPlatform>,
    shown: bool,
    /// Its window has the focus.
    focused: bool,
    has_text: bool,
}

struct State {
    /// In the order they joined: the first is the one that opened the conversation, or the oldest left.
    views: Vec<View>,
    next: ViewId,
    /// The timeline and the typing line as last told, for a view that joins.
    timeline: Option<Snapshot>,
    typing: String,
    /// The draft as a view last wrote it; `None` until one did.
    draft: Option<Draft>,
    /// The "New Messages" line: after this message, as the first view placed it or a view moved it since.
    line: Option<i64>,
}

/// The conversation's views, and what they share.
pub(crate) struct Views {
    state: Mutex<State>,
    /// The account's store, told what the conversation's driver learns before any view hears it
    /// ([`ConversationStore`]); none where the driver runs alone (the contract tests).
    store: Option<Arc<dyn ConversationStore>>,
    token: String,
}

impl Views {
    /// The views with their first, which is `0`.
    pub(crate) fn new(first: Arc<dyn ConversationPlatform>, shown: bool, token: &str, store: Option<Arc<dyn ConversationStore>>) -> Self {
        let view = View { id: 0, platform: first, shown, focused: shown, has_text: false };
        let state = State { views: vec![view], next: 1, timeline: None, typing: String::new(), draft: None, line: None };
        Self { state: Mutex::new(state), store, token: token.to_string() }
    }

    /// Writing read the conversation up to `marker`: the store takes it, and tells every view
    /// ([`ConversationEvent::ReadChanged`]).
    pub(crate) fn read_by_writing(&self, marker: i64) {
        if let Some(store) = &self.store {
            store.read_by_writing(&self.token, marker);
        }
    }

    /// The conversation is stale: the store fetches it, and every view follows ([`ConversationEvent::Changed`]).
    pub(crate) fn stale(&self) {
        if let Some(store) = &self.store {
            store.stale(&self.token);
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Another view: it hears the timeline and the typing line as they are, at once, from the caller's thread.
    pub(crate) fn add(&self, platform: Arc<dyn ConversationPlatform>, shown: bool) -> ViewId {
        let (id, timeline, typing) = {
            let mut state = self.state();
            let id = state.next;
            state.next += 1;
            state.views.push(View { id, platform: platform.clone(), shown, focused: shown, has_text: false });
            (id, state.timeline.clone(), state.typing.clone())
        };
        if let Some(timeline) = timeline {
            platform.event(ConversationEvent::Timeline(timeline));
        }
        if !typing.is_empty() {
            platform.event(ConversationEvent::Typing(typing));
        }
        id
    }

    /// The view closed: it hears nothing more. True when it was the last.
    pub(crate) fn remove(&self, id: ViewId) -> bool {
        let mut state = self.state();
        state.views.retain(|view| view.id != id);
        state.views.is_empty()
    }

    pub(crate) fn contains(&self, id: ViewId) -> bool {
        self.state().views.iter().any(|view| view.id == id)
    }

    /// A view shows or not: whether the conversation shows now (any view does).
    pub(crate) fn set_shown(&self, id: ViewId, shown: bool) -> bool {
        let mut state = self.state();
        if let Some(view) = state.views.iter_mut().find(|view| view.id == id) {
            view.shown = shown;
        }
        state.views.iter().any(|view| view.shown)
    }

    /// A view's window has the focus or not.
    pub(crate) fn set_focused(&self, id: ViewId, focused: bool) {
        if let Some(view) = self.state().views.iter_mut().find(|view| view.id == id) {
            view.focused = focused;
        }
    }

    /// Whether the conversation shows (any view does), and whether a view that shows has its window's focus.
    pub(crate) fn looking(&self) -> (bool, bool) {
        let state = self.state();
        (state.views.iter().any(|view| view.shown), state.views.iter().any(|view| view.shown && view.focused))
    }

    /// A view's composer has text or not: whether any composer has.
    pub(crate) fn typed(&self, id: ViewId, has_text: bool) -> bool {
        let mut state = self.state();
        if let Some(view) = state.views.iter_mut().find(|view| view.id == id) {
            view.has_text = has_text;
        }
        state.views.iter().any(|view| view.has_text)
    }

    /// A view's draft changed (its text, the reply being written): kept, and told to the other views.
    pub(crate) fn set_draft(&self, id: ViewId, draft: Draft) {
        let others = {
            let mut state = self.state();
            if state.draft.as_ref() == Some(&draft) {
                return;
            }
            state.draft = Some(draft.clone());
            others(&state, id)
        };
        for platform in others {
            platform.event(ConversationEvent::Draft(draft.clone()));
        }
    }

    /// The draft as a view last wrote it, for a view that joins; `None` before any did (the platform's kept draft
    /// stands then).
    pub(crate) fn draft(&self) -> Option<Draft> {
        self.state().draft.clone()
    }

    /// The "New Messages" line: the conversation's, or `proposed` (where the view opening would put it) when no view
    /// placed it yet.
    pub(crate) fn line(&self, proposed: i64) -> i64 {
        *self.state().line.get_or_insert(proposed)
    }

    /// A view moved the "New Messages" line (Mark Unread from Here, its Undo): kept, and told to the other views.
    pub(crate) fn move_line(&self, id: ViewId, after: i64) {
        let others = {
            let mut state = self.state();
            if state.line == Some(after) {
                return;
            }
            state.line = Some(after);
            others(&state, id)
        };
        for platform in others {
            platform.event(ConversationEvent::Line(after));
        }
    }

    /// Tells `event` to those who hear it, `asker` being the view whose command it answers, if any. Never under the
    /// lock, so a view may call back in.
    pub(crate) fn tell(&self, event: ConversationEvent, asker: Option<ViewId>) {
        // The store takes the timeline first, so a view laying it out draws the read state and the row from it.
        if let (ConversationEvent::Timeline(snapshot), Some(store)) = (&event, &self.store) {
            store.held(&self.token, snapshot);
        }
        let told: Vec<(Arc<dyn ConversationPlatform>, ConversationEvent)> = {
            let mut state = self.state();
            match &event {
                ConversationEvent::Timeline(snapshot) => {
                    let mut kept = snapshot.clone();
                    kept.filled_gap = false;
                    state.timeline = Some(kept);
                }
                ConversationEvent::Typing(line) => state.typing = line.clone(),
                _ => {}
            }
            let first = || state.views.first().map(|view| view.platform.clone());
            match audience(&event) {
                Audience::All => match (&event, asker) {
                    // The page into a gap keeps the place of the view that scrolled to it; the others take it as any
                    // change.
                    (ConversationEvent::Timeline(snapshot), Some(asker)) if snapshot.filled_gap => state
                        .views
                        .iter()
                        .map(|view| {
                            let mut snapshot = snapshot.clone();
                            snapshot.filled_gap = view.id == asker;
                            (view.platform.clone(), ConversationEvent::Timeline(snapshot))
                        })
                        .collect(),
                    _ => state.views.iter().map(|view| (view.platform.clone(), event.clone())).collect(),
                },
                Audience::Asker => {
                    let asked = asker.and_then(|asker| state.views.iter().find(|view| view.id == asker)).map(|view| view.platform.clone());
                    asked.or_else(first).map(|platform| (platform, event)).into_iter().collect()
                }
                Audience::First => first().map(|platform| (platform, event)).into_iter().collect(),
            }
        };
        for (platform, event) in told {
            platform.event(event);
        }
    }

    fn first(&self) -> Option<Arc<dyn ConversationPlatform>> {
        self.state().views.first().map(|view| view.platform.clone())
    }
}

fn others(state: &State, id: ViewId) -> Vec<Arc<dyn ConversationPlatform>> {
    state.views.iter().filter(|view| view.id != id).map(|view| view.platform.clone()).collect()
}

/// What only the platform knows is asked of the first view: every view of a conversation is the same app's.
impl ConversationPlatform for Views {
    fn event(&self, event: ConversationEvent) {
        self.tell(event, None);
    }

    fn sends_typing(&self) -> bool {
        self.first().is_none_or(|platform| platform.sends_typing())
    }

    fn prepare_file(&self, source: &str, name: &str, files: &dyn FileReferences) -> PreparedFile {
        match self.first() {
            Some(platform) => platform.prepare_file(source, name, files),
            None => PreparedFile { source: source.to_string(), name: name.to_string(), size: None },
        }
    }

    fn file_sent(&self, source: &str) {
        if let Some(platform) = self.first() {
            platform.file_sent(source);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A view that keeps what it hears, by name.
    #[derive(Default)]
    struct Heard(Mutex<Vec<String>>);

    impl Heard {
        fn take(&self) -> Vec<String> {
            std::mem::take(&mut self.0.lock().unwrap())
        }
    }

    impl ConversationPlatform for Heard {
        fn event(&self, event: ConversationEvent) {
            let name = match event {
                ConversationEvent::Timeline(snapshot) => format!("timeline{}{}", if snapshot.filled_gap { " filled" } else { "" }, if snapshot.cached { " cached" } else { "" }),
                ConversationEvent::Typing(line) => format!("typing {line}"),
                ConversationEvent::Problem(text) => format!("problem {text}"),
                ConversationEvent::TakenBack { text, .. } => format!("taken back {text}"),
                ConversationEvent::ReadChanged => "read changed".into(),
                ConversationEvent::Changed => "changed".into(),
                ConversationEvent::SignedOut => "signed out".into(),
                ConversationEvent::Draft(draft) => format!("draft {}", draft.text),
                ConversationEvent::Line(after) => format!("line {after}"),
                other => format!("{other:?}"),
            };
            self.0.lock().unwrap().push(name);
        }
    }

    fn snapshot(cached: bool, filled_gap: bool) -> Snapshot {
        Snapshot { items: Vec::new(), has_older: false, last_common_read: None, read_to: None, filled_gap, cached }
    }

    /// The account's store as the views tell it, keeping what it hears.
    #[derive(Default)]
    struct Store(Mutex<Vec<String>>);

    impl ConversationStore for Store {
        fn held(&self, token: &str, snapshot: &Snapshot) {
            self.0.lock().unwrap().push(format!("held {token}{}", if snapshot.cached { " cached" } else { "" }));
        }
        fn read_by_writing(&self, token: &str, marker: i64) {
            self.0.lock().unwrap().push(format!("read {token} {marker}"));
        }
        fn stale(&self, token: &str) {
            self.0.lock().unwrap().push(format!("stale {token}"));
        }
    }

    fn two() -> (Views, Arc<Heard>, Arc<Heard>, ViewId) {
        let (main, panel) = (Arc::new(Heard::default()), Arc::new(Heard::default()));
        let views = Views::new(main.clone(), true, "t", None);
        let id = views.add(panel.clone(), false);
        (views, main, panel, id)
    }

    #[test]
    fn a_view_joining_hears_the_timeline_and_typing_as_they_are() {
        let main = Arc::new(Heard::default());
        let views = Views::new(main.clone(), true, "t", None);
        views.tell(ConversationEvent::Timeline(snapshot(true, false)), None);
        views.tell(ConversationEvent::Typing("Bob is typing…".into()), None);
        let panel = Arc::new(Heard::default());
        views.add(panel.clone(), true);
        assert_eq!(panel.take(), ["timeline cached", "typing Bob is typing…"], "the cache as shown, then who types");
        assert_eq!(main.take().len(), 2);
    }

    #[test]
    fn the_timeline_goes_to_every_view_and_a_filled_gap_to_its_asker_alone() {
        let (views, main, panel, panel_id) = two();
        views.tell(ConversationEvent::Timeline(snapshot(false, false)), None);
        assert_eq!((main.take(), panel.take()), (vec!["timeline".to_string()], vec!["timeline".to_string()]));
        views.tell(ConversationEvent::Timeline(snapshot(false, true)), Some(panel_id));
        assert_eq!(main.take(), ["timeline"], "the main window keeps its own place");
        assert_eq!(panel.take(), ["timeline filled"]);
        // A page into a gap held for the connection, nobody asking now: every view keeps its place.
        views.tell(ConversationEvent::Timeline(snapshot(false, true)), None);
        assert_eq!((main.take(), panel.take()), (vec!["timeline filled".to_string()], vec!["timeline filled".to_string()]));
    }

    #[test]
    fn an_answer_goes_to_the_view_that_asked_or_the_first_once_it_closed() {
        let (views, main, panel, panel_id) = two();
        views.tell(ConversationEvent::TakenBack { text: "hi".into(), reply_to: None, reply_from: None }, Some(panel_id));
        assert!(main.take().is_empty());
        assert_eq!(panel.take(), ["taken back hi"]);
        views.tell(ConversationEvent::Problem("Not marked unread".into()), Some(0));
        assert_eq!(main.take(), ["problem Not marked unread"]);
        assert!(panel.take().is_empty());
        assert!(!views.remove(panel_id));
        views.tell(ConversationEvent::TakenBack { text: "lost?".into(), reply_to: None, reply_from: None }, Some(panel_id));
        assert_eq!(main.take(), ["taken back lost?"], "never lost with its view");
        assert!(views.remove(0), "the last view");
    }

    #[test]
    fn what_the_app_does_once_goes_to_the_first_view() {
        let (views, main, panel, _) = two();
        views.tell(ConversationEvent::Problem("Not sent".into()), None);
        views.tell(ConversationEvent::SignedOut, None);
        assert_eq!(main.take(), ["problem Not sent", "signed out"]);
        assert!(panel.take().is_empty());
        // The main view closes: the panel is first now.
        views.remove(0);
        views.tell(ConversationEvent::Problem("Not sent".into()), None);
        assert_eq!(panel.take(), ["problem Not sent"]);
    }

    #[test]
    fn the_driver_tells_the_store_and_the_stores_changes_reach_every_view() {
        let store = Arc::new(Store::default());
        let main = Arc::new(Heard::default());
        let views = Views::new(main.clone(), true, "t", Some(store.clone()));
        let panel = Arc::new(Heard::default());
        views.add(panel.clone(), false);
        // The store takes the timeline before any view hears it; the marker writing set and a refusal go to it alone.
        views.tell(ConversationEvent::Timeline(snapshot(true, false)), None);
        views.read_by_writing(12);
        views.stale();
        assert_eq!(*store.0.lock().unwrap(), ["held t cached", "read t 12", "stale t"]);
        assert_eq!(main.take(), ["timeline cached"], "no view passes the marker or the refusal on");
        // What the store says changed reaches both, as the core tells it (`OpenConversations`).
        views.tell(ConversationEvent::ReadChanged, None);
        views.tell(ConversationEvent::Changed, None);
        assert_eq!(main.take(), ["read changed", "changed"]);
        assert_eq!(panel.take(), ["timeline cached", "read changed", "changed"]);
    }

    #[test]
    fn the_conversation_shows_while_any_view_shows_and_types_while_any_composer_has_text() {
        let (views, _, _, panel_id) = two();
        assert!(views.set_shown(panel_id, true));
        assert!(views.set_shown(0, false), "the panel still shows");
        assert!(!views.set_shown(panel_id, false));
        assert!(views.typed(0, true));
        assert!(views.typed(panel_id, false), "the main window's composer still has text");
        assert!(!views.typed(0, false));
        views.remove(panel_id);
        assert!(!views.set_shown(panel_id, true), "a closed view counts for nothing");
    }

    #[test]
    fn the_draft_follows_to_the_other_views_and_waits_for_one_that_joins() {
        let main = Arc::new(Heard::default());
        let views = Views::new(main.clone(), true, "t", None);
        assert_eq!(views.draft(), None, "the platform's kept draft stands");
        let draft = Draft { text: "on my way".into(), reply_to: Some(7), ..Draft::default() };
        views.set_draft(0, draft.clone());
        assert!(main.take().is_empty(), "not back to the view that wrote it");
        let panel = Arc::new(Heard::default());
        let panel_id = views.add(panel.clone(), true);
        assert_eq!(views.draft(), Some(draft.clone()), "with the reply being written");
        views.set_draft(panel_id, Draft { text: "on my way!".into(), ..draft.clone() });
        assert_eq!(main.take(), ["draft on my way!"]);
        views.set_draft(0, Draft { text: "on my way!".into(), ..draft });
        assert!(panel.take().iter().all(|heard| !heard.starts_with("draft")), "the same draft is not told again");
    }

    #[test]
    fn the_new_messages_line_is_the_first_views_and_moves_for_all() {
        let (views, main, panel, panel_id) = two();
        assert_eq!(views.line(40), 40, "the first view to open places it");
        assert_eq!(views.line(55), 40, "a view opened later takes it, though the conversation was read since");
        views.move_line(panel_id, 31);
        assert_eq!(main.take(), ["line 31"]);
        assert!(panel.take().is_empty());
        assert_eq!(views.line(55), 31);
        views.move_line(0, 31);
        assert!(panel.take().is_empty(), "where it is already");
    }
}
