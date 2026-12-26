//! Each conversation's threads in the store (docs/store.md, 2.3 and the threads stage): the Threads list, a thread's
//! messages for the thread pane, and the person's renames and notification levels over them as intents, one state
//! whatever the number of views, so both apps, the main window and a call's chat show one list.
//!
//! **The list** is fetched as a view wants it (`Client::recent_threads`, the 50 with the newest activity), one fetch
//! at a time per conversation, and followed between fetches by the open timeline's messages
//! ([`Threads::timeline`], `threads::ThreadList::apply_message` and `apply_title`): a reply moves its thread up and
//! counts, a thread started shows, a rename retitles it. It is kept on disk (the `threads` table, [`Threads::keep`]),
//! so a view that wants it before the server answers, or without the server, shows the list as last fetched
//! ([`Threads::cached`]).
//!
//! **A thread's page** (the pane's messages) is held while a view wants it ([`Threads::want_page`]): the newest page
//! fetched as it opens, older pages as the person asks ([`Threads::older`]), and the thread itself
//! (`Client::thread`) for its title, its count and its level. Until the server answers, and without the server, it
//! shows what the conversation's timeline holds of the thread (its cached runs too), and each timeline change gives it
//! the messages as the timeline holds them now (a reaction, an edit), fetching the newest page again where a message
//! of the thread came or changed (an edit or a reaction a page holds).
//!
//! **Renaming a thread and its level are intents** (`Action::RenameThread`, `Action::SetThreadLevel`): the title or
//! the level shows at once ([`Threads::change`]), each a `pending::Field` over the server's value, and goes once the
//! server's answer (the thread) is in, or a fetch that left after it; a refusal drops it, so the server's value shows
//! again, and the caller says why. A newer one of the same thread replaces one still waiting.

use super::clock::Clock;
use super::intents::{Action, Intent};
#[cfg(test)]
use super::intents::IntentId;
use super::pending::Field;
use crate::threads::{ThreadList, Unread};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use talk_api::chat::Message;
use talk_api::conversations::NotificationLevel;
use talk_api::threads::ThreadInfo;

/// How many threads of a conversation are kept on disk: as many as the list asks for.
pub const KEPT: usize = 50;

/// How a fetch of a conversation's threads came back, worded by the driver (`failure::say`) where it failed.
pub type Answer<T> = Result<T, String>;

/// What a view draws of a conversation's threads ([`Threads::list`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadsView {
    /// The threads, newest activity first, each with what was done here over it; none while nothing is known (no
    /// cache and no answer yet).
    pub threads: Option<Vec<ThreadRow>>,
    /// The list is the one kept on disk, not yet fetched in this run.
    pub cached: bool,
    /// The last fetch failed, in the core's words; none once one is answered.
    pub failed: Option<String>,
}

/// A thread in the list, as it shows: its title and level the person's where a change waits for the server.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadRow {
    pub info: ThreadInfo,
    /// Replies not seen yet (`store::read`), 0 for none.
    pub new_replies: u32,
    /// A rename or a level set here waits for the server.
    pub pending: bool,
}

/// What a view draws of one thread ([`Threads::page`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadPage {
    /// The thread as it shows (title and level with what waits over them), where it is known.
    pub info: Option<ThreadInfo>,
    /// Its messages, oldest first, as the timeline holds them where it does.
    pub messages: Vec<Message>,
    /// Older messages are on the server: [`Threads::older`] asks for them.
    pub has_older: bool,
    /// The newest page is not in from the server yet (what shows is the timeline's).
    pub loading: bool,
    /// The last fetch failed, in the core's words; none once one is answered.
    pub failed: Option<String>,
    /// A rename or a level set here waits for the server.
    pub pending: bool,
}

/// Where a conversation's list came from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Known {
    #[default]
    Nothing,
    /// The disk's, from the last run.
    Cached,
    /// The server's, in this run.
    Fetched,
}

/// One thread's page, while a view wants it.
#[derive(Clone, Debug, Default)]
struct Page {
    messages: BTreeMap<i64, Message>,
    has_older: bool,
    /// The newest page came in once.
    fetched: bool,
    asking: bool,
    again: bool,
    loading_older: bool,
    failed: Option<String>,
    /// What the timeline held of the thread when last looked at: a change fetches the newest page again.
    fingerprint: u64,
}

/// One conversation's threads.
#[derive(Clone, Debug, Default)]
struct Held {
    list: ThreadList,
    known: Known,
    /// The disk was read for it (or is being read).
    cache_read: bool,
    asking: bool,
    again: bool,
    failed: Option<String>,
    /// The clock the list's server values were fetched at.
    fetched: Clock,
    titles: HashMap<i64, Field<String>>,
    levels: HashMap<i64, Field<u8>>,
    /// The newest timeline message followed.
    followed: i64,
    /// The messages in threads the timeline holds now (its cached runs too), by id: a page wanted shows them at once.
    timeline: BTreeMap<i64, Message>,
    pages: HashMap<i64, Page>,
    /// Changed since it was last kept on disk.
    dirty: bool,
}

/// Every conversation's threads for one account ([module docs](self)).
#[derive(Clone, Debug, Default)]
pub struct Threads {
    by_token: HashMap<String, Held>,
}

/// What a view wanting a conversation's threads starts ([`Threads::want_list`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// Read the list kept on disk: nothing is known of it yet in this run.
    pub read_cache: bool,
    /// Fetch it now: none is on its way.
    pub fetch: bool,
}

impl Held {
    fn ask(&mut self) -> bool {
        if self.asking {
            self.again = true;
            return false;
        }
        self.asking = true;
        true
    }

    /// The thread as it shows: the server's, with a title and a level set here over it.
    fn shown(&self, info: &ThreadInfo) -> ThreadInfo {
        let mut shown = info.clone();
        if let Some(title) = self.titles.get(&info.thread.id) {
            shown.thread.title = title.shown().clone();
        }
        if let Some(level) = self.levels.get(&info.thread.id) {
            shown.attendee.notification_level = NotificationLevel::from(*level.shown());
        }
        shown
    }

    fn pending(&self, root: i64) -> bool {
        self.titles.get(&root).is_some_and(|field| field.pending().is_some()) || self.levels.get(&root).is_some_and(|field| field.pending().is_some())
    }

    /// The server's thread, fetched by a request that left at `sent`: it replaces what was known, and the values set
    /// here where it left after their intents finished.
    fn take(&mut self, info: ThreadInfo, sent: Clock) {
        let id = info.thread.id;
        if let Some(title) = self.titles.get_mut(&id) {
            title.fetched(info.thread.title.clone(), sent);
            if title.pending().is_none() {
                self.titles.remove(&id);
            }
        }
        if let Some(level) = self.levels.get_mut(&id) {
            level.fetched(u8::from(info.attendee.notification_level), sent);
            if level.pending().is_none() {
                self.levels.remove(&id);
            }
        }
        self.list.apply_infos(vec![info]);
        self.dirty = true;
    }

    /// A page wanted for the first time shows what the timeline holds of its thread.
    fn seeded(&self, root: i64) -> Page {
        let messages = self.timeline.values().filter(|message| message.thread() == Some(root)).map(|message| (message.id, message.clone())).collect();
        Page { messages, ..Page::default() }
    }
}

/// What the timeline holds of one thread, as its rows would show it: changes with a reply, an edit, a reaction.
fn fingerprint<'a>(messages: impl IntoIterator<Item = &'a Message>, root: i64) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for message in messages.into_iter().filter(|message| message.thread() == Some(root)) {
        crate::rows::fingerprint_message(message, false).hash(&mut hasher);
    }
    hasher.finish()
}

impl Threads {
    // The list.

    /// A view of `token` wants its threads (the Threads list, the popover): read from disk where nothing is known in
    /// this run, and fetched where none is on its way (each time a view wants them, as the list opens).
    pub fn want_list(&mut self, token: &str) -> Wanted {
        let held = self.by_token.entry(token.to_string()).or_default();
        let read_cache = held.known == Known::Nothing && !std::mem::replace(&mut held.cache_read, true);
        Wanted { read_cache, fetch: held.ask() }
    }

    /// The list kept on disk was read: shown where the server has not answered yet. Whether it changed what shows.
    pub fn cached(&mut self, token: &str, infos: Vec<ThreadInfo>) -> bool {
        let Some(held) = self.by_token.get_mut(token) else { return false };
        if held.known != Known::Nothing || infos.is_empty() {
            return false;
        }
        held.list.apply_infos(infos);
        held.known = Known::Cached;
        true
    }

    /// The fetch of `token`'s list, which left at `sent`, came back. Returns whether what shows changed, and whether
    /// to fetch again (another was wanted meanwhile, whose answer is the one shown).
    pub fn list_fetched(&mut self, token: &str, answer: Answer<Vec<ThreadInfo>>, sent: Clock) -> (bool, bool) {
        let Some(held) = self.by_token.get_mut(token) else { return (false, false) };
        held.asking = false;
        if std::mem::take(&mut held.again) {
            held.asking = true;
            return (false, true);
        }
        match answer {
            Ok(infos) => {
                // The server's list replaces what was known; a thread open in a page and older than the list's stays.
                let mut list = ThreadList::default();
                for id in held.pages.keys() {
                    if let Some(info) = held.list.get(*id) {
                        list.apply_infos(vec![info.clone()]);
                    }
                }
                held.list = list;
                for info in infos {
                    held.take(info, sent);
                }
                held.known = Known::Fetched;
                held.fetched = sent;
                held.failed = None;
                held.dirty = true;
            }
            Err(words) => held.failed = Some(words),
        }
        (true, false)
    }

    /// The fetch wanted could not start (signed out, or no session yet): none is on its way.
    pub fn not_asked(&mut self, token: &str) {
        if let Some(held) = self.by_token.get_mut(token) {
            held.asking = false;
            held.again = false;
        }
    }

    /// What failed to come of the threads the open conversations' views want, asked for once more now that the server
    /// answers again (its list came in): each conversation whose list failed, and each page whose newest failed, each
    /// marked as asked.
    pub fn retry_failed(&mut self, open: &HashSet<String>) -> (Vec<String>, Vec<(String, i64)>) {
        let mut lists = Vec::new();
        let mut pages = Vec::new();
        for (token, held) in self.by_token.iter_mut().filter(|(token, _)| open.contains(*token)) {
            if held.failed.is_some() && held.ask() {
                lists.push(token.clone());
            }
            for (root, page) in held.pages.iter_mut().filter(|(_, page)| page.failed.is_some() && !page.asking) {
                page.asking = true;
                pages.push((token.clone(), *root));
            }
        }
        (lists, pages)
    }

    /// What a view draws of `token`'s threads, with each thread's new replies as the read state counts them
    /// (`store::read::Reading::threads`). None where no view wanted them.
    pub fn list(&self, token: &str, unread: &[Unread]) -> Option<ThreadsView> {
        let held = self.by_token.get(token)?;
        let threads = (held.known != Known::Nothing || !held.list.ordered().is_empty()).then(|| {
            let mut rows: Vec<ThreadRow> = held
                .list
                .ordered()
                .into_iter()
                .map(|info| ThreadRow {
                    info: held.shown(info),
                    new_replies: unread.iter().find(|thread| thread.root == info.thread.id).map_or(0, |thread| thread.replies),
                    pending: held.pending(info.thread.id),
                })
                .collect();
            rows.sort_by_key(|row| std::cmp::Reverse((row.info.thread.last_activity, row.info.thread.last_message_id)));
            rows
        });
        Some(ThreadsView { threads, cached: held.known == Known::Cached, failed: held.failed.clone() })
    }

    /// The thread `root` of `token` as it shows, where it is known.
    pub fn thread(&self, token: &str, root: i64) -> Option<ThreadInfo> {
        let held = self.by_token.get(token)?;
        held.list.get(root).map(|info| held.shown(info))
    }

    // A thread's page.

    /// A view wants thread `root` of `token` (the pane opened, or shown again): its page is held, showing what the
    /// timeline holds of it, and the newest page and the thread are fetched where none is on its way. True when
    /// they are to be fetched now.
    pub fn want_page(&mut self, token: &str, root: i64) -> bool {
        let held = self.by_token.entry(token.to_string()).or_default();
        if !held.pages.contains_key(&root) {
            let page = held.seeded(root);
            held.pages.insert(root, page);
        }
        let page = held.pages.get_mut(&root).expect("just held");
        if page.asking {
            page.again = true;
            return false;
        }
        page.asking = true;
        true
    }

    /// No view shows thread `root` of `token` any more: its page goes.
    pub fn unwant_page(&mut self, token: &str, root: i64) {
        if let Some(held) = self.by_token.get_mut(token) {
            held.pages.remove(&root);
        }
    }

    /// The page before the oldest message held, where older ones are on the server and none is on its way: the
    /// message to fetch before.
    pub fn older(&mut self, token: &str, root: i64) -> Option<i64> {
        let page = self.by_token.get_mut(token)?.pages.get_mut(&root)?;
        if !page.has_older || page.loading_older {
            return None;
        }
        let oldest = *page.messages.keys().next()?;
        page.loading_older = true;
        Some(oldest)
    }

    /// A page of thread `root` came back: the newest (`before` none) or the one before a message. Returns whether
    /// what shows changed, and whether to fetch the newest again (wanted again meanwhile).
    pub fn page_fetched(&mut self, token: &str, root: i64, before: Option<i64>, answer: Answer<(Vec<Message>, bool)>) -> (bool, bool) {
        let Some(page) = self.by_token.get_mut(token).and_then(|held| held.pages.get_mut(&root)) else { return (false, false) };
        if before.is_some() {
            page.loading_older = false;
        } else {
            page.asking = false;
            if std::mem::take(&mut page.again) {
                page.asking = true;
                return (false, true);
            }
        }
        match answer {
            Ok((messages, more)) => {
                // The first page says whether there is more before it; an older page says so for itself.
                if !page.fetched || before.is_some() {
                    page.has_older = more;
                }
                if before.is_none() {
                    page.fetched = true;
                }
                for message in messages.into_iter().filter(|message| message.thread() == Some(root)) {
                    page.messages.insert(message.id, message);
                }
                page.failed = None;
            }
            Err(words) => page.failed = Some(words),
        }
        (true, false)
    }

    /// The thread itself (its title, count and level), fetched by a request that left at `sent`, for a page. Whether
    /// what shows changed.
    pub fn thread_fetched(&mut self, token: &str, info: ThreadInfo, sent: Clock) -> bool {
        let Some(held) = self.by_token.get_mut(token) else { return false };
        let before = held.list.get(info.thread.id).cloned();
        held.take(info.clone(), sent);
        before.as_ref() != held.list.get(info.thread.id)
    }

    /// What a view draws of thread `root` of `token`; none where no view wants it.
    pub fn page(&self, token: &str, root: i64) -> Option<ThreadPage> {
        let held = self.by_token.get(token)?;
        let page = held.pages.get(&root)?;
        Some(ThreadPage {
            info: held.list.get(root).map(|info| held.shown(info)),
            messages: page.messages.values().cloned().collect(),
            has_older: page.has_older,
            loading: !page.fetched,
            failed: page.failed.clone(),
            pending: held.pending(root),
        })
    }

    // The timeline.

    /// The open timeline of `token` holds these messages now (`rows::held_messages`; `cached`: the runs as kept on
    /// this device): the list follows those new since the last look, and renames; each page wanted takes the messages
    /// as the timeline holds them. Returns whether what shows changed, and the threads whose newest page is to be
    /// fetched again (a message of theirs came or changed; not for the cache's runs).
    pub fn timeline(&mut self, token: &str, held_messages: &[&Message], cached: bool) -> (bool, Vec<i64>) {
        // Held whether or not a view wants the threads yet: a page or the list wanted after the timeline came (the
        // Mac's Threads popover, opened later) starts from what it holds, as one wanted before it does.
        let held = self.by_token.entry(token.to_string()).or_default();
        let mut sorted: Vec<&Message> = held_messages.to_vec();
        sorted.sort_by_key(|message| message.id);
        let mut changed = false;
        // Oldest first, so the newest message of a thread has the last word on its count; a rename shows as the first
        // message renamed (`ThreadList::apply_title`).
        let from = sorted.partition_point(|message| message.id <= held.followed);
        if !cached {
            for message in &sorted[from..] {
                changed |= held.list.apply_message(message).is_some();
            }
            for message in &sorted {
                changed |= held.list.apply_title(message).is_some();
            }
            if let Some(newest) = sorted.last() {
                held.followed = held.followed.max(newest.id);
            }
        }
        held.timeline = sorted.iter().filter(|message| message.thread().is_some()).map(|message| (message.id, (*message).clone())).collect();
        let mut fetch = Vec::new();
        for (root, page) in held.pages.iter_mut() {
            let now = fingerprint(sorted.iter().copied(), *root);
            let came = sorted[from..].iter().any(|message| message.thread() == Some(*root));
            for message in sorted.iter().filter(|message| message.thread() == Some(*root)) {
                if page.messages.get(&message.id) != Some(*message) {
                    page.messages.insert(message.id, (*message).clone());
                    changed = true;
                }
            }
            if !cached && (std::mem::replace(&mut page.fingerprint, now) != now || came) && page.fetched {
                if page.asking {
                    page.again = true;
                } else {
                    page.asking = true;
                    fetch.push(*root);
                }
            }
        }
        if changed {
            held.dirty = true;
        }
        (changed, fetch)
    }

    // The intents.

    /// An intent is queued: a rename's title or a level shows at once over the server's value (fetched at the
    /// list's clock). Whether what shows changed.
    pub fn change(&mut self, intent: &Intent) -> bool {
        let (token, root, value) = match &intent.action {
            Action::RenameThread { conversation, thread, title } => (&conversation.token, *thread, Value::Title(title.clone())),
            Action::SetThreadLevel { conversation, thread, level } => (&conversation.token, *thread, Value::Level(u8::from(*level))),
            _ => return false,
        };
        let held = self.by_token.entry(token.clone()).or_default();
        let known = held.list.get(root).cloned();
        let fetched = held.fetched;
        match value {
            Value::Title(title) => {
                let server = known.as_ref().map_or_else(|| title.clone(), |info| info.thread.title.clone());
                held.titles.entry(root).or_insert_with(|| Field::new(server, fetched)).change(title, intent.id);
            }
            Value::Level(level) => {
                let server = known.as_ref().map_or(level, |info| u8::from(info.attendee.notification_level));
                held.levels.entry(root).or_insert_with(|| Field::new(server, fetched)).change(level, intent.id);
            }
        }
        true
    }

    /// The intent's request left at `sent`.
    pub fn sent(&mut self, intent: &Intent, sent: Clock) {
        if let Some((held, root)) = self.of(intent) {
            if let Some(field) = held.titles.get_mut(&root) {
                field.sent(intent.id, sent);
            }
            if let Some(field) = held.levels.get_mut(&root) {
                field.sent(intent.id, sent);
            }
        }
    }

    /// The intent was answered at `finished` with the thread as the server has it then: its values are the server's,
    /// and what it set here goes.
    pub fn answered(&mut self, intent: &Intent, finished: Clock, answer: Option<ThreadInfo>) {
        let Some((held, root)) = self.of(intent) else { return };
        let id = intent.id;
        match answer {
            Some(info) => {
                if let Some(field) = held.titles.get_mut(&root) {
                    field.answered(id, finished, Some(info.thread.title.clone()));
                }
                if let Some(field) = held.levels.get_mut(&root) {
                    field.answered(id, finished, Some(u8::from(info.attendee.notification_level)));
                }
                held.take(info, finished);
            }
            None => {
                if let Some(field) = held.titles.get_mut(&root) {
                    field.answered(id, finished, None);
                }
                if let Some(field) = held.levels.get_mut(&root) {
                    field.answered(id, finished, None);
                }
            }
        }
        Self::settle(held, root);
    }

    /// The intent was refused or failed: what it set goes, and the server's value shows again.
    pub fn failed(&mut self, intent: &Intent) {
        let Some((held, root)) = self.of(intent) else { return };
        if let Some(field) = held.titles.get_mut(&root) {
            field.failed(intent.id);
        }
        if let Some(field) = held.levels.get_mut(&root) {
            field.failed(intent.id);
        }
        Self::settle(held, root);
    }

    /// Fields with nothing pending are forgotten: the list has the server's value.
    fn settle(held: &mut Held, root: i64) {
        if held.titles.get(&root).is_some_and(|field| field.pending().is_none()) {
            held.titles.remove(&root);
        }
        if held.levels.get(&root).is_some_and(|field| field.pending().is_none()) {
            held.levels.remove(&root);
        }
    }

    fn of(&mut self, intent: &Intent) -> Option<(&mut Held, i64)> {
        let (token, root) = match &intent.action {
            Action::RenameThread { conversation, thread, .. } | Action::SetThreadLevel { conversation, thread, .. } => (&conversation.token, *thread),
            _ => return None,
        };
        self.by_token.get_mut(token).map(|held| (held, root))
    }

    // Keeping.

    /// The conversations whose list changed since last kept, each with its threads as the server last gave them,
    /// newest first, at most [`KEPT`]; marked kept.
    pub fn keep(&mut self) -> Vec<(String, Vec<ThreadInfo>)> {
        self.by_token
            .iter_mut()
            .filter_map(|(token, held)| (std::mem::take(&mut held.dirty) && held.known != Known::Nothing).then_some((token, held)))
            .map(|(token, held)| (token.clone(), held.list.ordered().into_iter().take(KEPT).cloned().collect()))
            .collect()
    }

    /// The pages wanted of conversations no view shows go; the lists stay, kept small.
    pub fn retain_pages(&mut self, open: &HashSet<String>) {
        for (token, held) in self.by_token.iter_mut() {
            if !open.contains(token) {
                held.pages.clear();
            }
        }
    }

    /// A conversation gone from the list: its threads go.
    pub fn forget(&mut self, token: &str) {
        self.by_token.remove(token);
    }

    /// Whether intent `id` set something here: for the tests.
    #[cfg(test)]
    fn sets(&self, token: &str, root: i64, id: IntentId) -> bool {
        self.by_token.get(token).is_some_and(|held| {
            held.titles.get(&root).and_then(Field::pending).is_some_and(|pending| pending.intent == id) || held.levels.get(&root).and_then(Field::pending).is_some_and(|pending| pending.intent == id)
        })
    }
}

enum Value {
    Title(String),
    Level(u8),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::intents::{Gesture, Origin};
    use crate::store::keys::AccountKey;

    fn info(id: i64, title: &str, last_activity: i64, level: u8) -> ThreadInfo {
        serde_json::from_value(serde_json::json!({
            "thread": { "id": id, "roomToken": "t", "title": title, "lastMessageId": id, "lastActivity": last_activity, "numReplies": 0 },
            "attendee": { "notificationLevel": level }
        }))
        .unwrap()
    }

    fn reply(id: i64, thread: i64, replies: u32) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": "bob", "timestamp": 1000 + id, "messageType": "comment",
            "message": format!("reply {id}"), "threadId": thread, "isThread": true, "threadReplies": replies
        }))
        .unwrap()
    }

    fn key() -> crate::store::keys::ConversationKey {
        AccountKey::from_kept("ann@lab/").conversation("t")
    }

    fn intent(id: u64, action: Action) -> Intent {
        Intent { id: IntentId(id), origin: Origin::Person(Gesture::Menu), action }
    }

    fn titles(threads: &Threads) -> Vec<String> {
        threads.list("t", &[]).unwrap().threads.unwrap().into_iter().map(|row| row.info.thread.title).collect()
    }

    #[test]
    fn the_list_shows_from_the_cache_until_the_server_answers() {
        let mut threads = Threads::default();
        assert_eq!(threads.list("t", &[]), None, "no view wanted it");
        assert_eq!(threads.want_list("t"), Wanted { read_cache: true, fetch: true });
        assert_eq!(threads.list("t", &[]).unwrap().threads, None, "nothing known yet");
        assert!(threads.cached("t", vec![info(10, "Kept", 5, 0)]));
        let view = threads.list("t", &[]).unwrap();
        assert!(view.cached);
        assert_eq!(titles(&threads), ["Kept"]);
        // Wanted again while that fetch is on its way: the disk is not read again, and one more fetch follows.
        assert_eq!(threads.want_list("t"), Wanted { read_cache: false, fetch: false });
        assert_eq!(threads.list_fetched("t", Ok(vec![info(10, "Old", 5, 0)]), Clock::from_ticks(1)), (false, true));
        assert_eq!(threads.list_fetched("t", Ok(vec![info(20, "New", 9, 0), info(10, "Kept", 5, 0)]), Clock::from_ticks(2)), (true, false));
        assert!(!threads.list("t", &[]).unwrap().cached);
        assert_eq!(titles(&threads), ["New", "Kept"]);
        // The disk's answer, late, changes nothing once the server's is in.
        assert!(!threads.cached("t", vec![info(30, "Stale", 99, 0)]));
        let kept = threads.keep();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].1.iter().map(|info| info.thread.id).collect::<Vec<_>>(), [20, 10]);
        assert!(threads.keep().is_empty(), "kept once");
    }

    #[test]
    fn a_failed_fetch_is_said_and_what_was_known_stays() {
        let mut threads = Threads::default();
        threads.want_list("t");
        threads.cached("t", vec![info(10, "Kept", 5, 0)]);
        threads.list_fetched("t", Err("Cannot show the thread: the server cannot be reached".into()), Clock::from_ticks(1));
        let view = threads.list("t", &[]).unwrap();
        assert_eq!(view.failed.as_deref(), Some("Cannot show the thread: the server cannot be reached"));
        assert_eq!(titles(&threads), ["Kept"]);
    }

    #[test]
    fn a_rename_shows_at_once_and_the_answer_is_the_servers_word() {
        let mut threads = Threads::default();
        threads.want_list("t");
        threads.list_fetched("t", Ok(vec![info(10, "Budget", 5, 0)]), Clock::from_ticks(1));
        let rename = intent(1, Action::RenameThread { conversation: key(), thread: 10, title: "Budget 2027".into() });
        assert!(threads.change(&rename));
        assert_eq!(titles(&threads), ["Budget 2027"]);
        assert!(threads.list("t", &[]).unwrap().threads.unwrap()[0].pending);
        threads.sent(&rename, Clock::from_ticks(2));
        // A list that left before the answer does not undo it.
        threads.want_list("t");
        threads.list_fetched("t", Ok(vec![info(10, "Budget", 5, 0)]), Clock::from_ticks(2));
        assert_eq!(titles(&threads), ["Budget 2027"]);
        // The server cut it as it cuts long titles: its answer shows, and nothing waits.
        threads.answered(&rename, Clock::from_ticks(3), Some(info(10, "Budget 2027", 6, 0)));
        assert_eq!(titles(&threads), ["Budget 2027"]);
        assert!(!threads.list("t", &[]).unwrap().threads.unwrap()[0].pending);
        assert!(!threads.sets("t", 10, IntentId(1)));
    }

    #[test]
    fn a_refused_rename_shows_the_servers_title_again() {
        let mut threads = Threads::default();
        threads.want_list("t");
        threads.list_fetched("t", Ok(vec![info(10, "Budget", 5, 0)]), Clock::from_ticks(1));
        let rename = intent(1, Action::RenameThread { conversation: key(), thread: 10, title: "Mine".into() });
        threads.change(&rename);
        threads.sent(&rename, Clock::from_ticks(2));
        threads.failed(&rename);
        assert_eq!(titles(&threads), ["Budget"]);
        assert!(!threads.list("t", &[]).unwrap().threads.unwrap()[0].pending);
    }

    #[test]
    fn a_level_shows_at_once_and_a_newer_one_wins() {
        let mut threads = Threads::default();
        threads.want_list("t");
        threads.list_fetched("t", Ok(vec![info(10, "Budget", 5, 0)]), Clock::from_ticks(1));
        let off = intent(1, Action::SetThreadLevel { conversation: key(), thread: 10, level: NotificationLevel::Never });
        let all = intent(2, Action::SetThreadLevel { conversation: key(), thread: 10, level: NotificationLevel::Always });
        threads.change(&off);
        assert_eq!(threads.thread("t", 10).unwrap().attendee.notification_level, NotificationLevel::Never);
        threads.change(&all);
        threads.sent(&all, Clock::from_ticks(2));
        // The older one's answer gives the server's value underneath; the newer still shows.
        threads.answered(&off, Clock::from_ticks(3), Some(info(10, "Budget", 5, 3)));
        assert_eq!(threads.thread("t", 10).unwrap().attendee.notification_level, NotificationLevel::Always);
        threads.answered(&all, Clock::from_ticks(4), Some(info(10, "Budget", 5, 1)));
        assert_eq!(threads.thread("t", 10).unwrap().attendee.notification_level, NotificationLevel::Always);
        assert!(!threads.page("t", 10).is_some_and(|page| page.pending));
    }

    #[test]
    fn the_timeline_moves_a_thread_up_and_a_page_takes_its_messages() {
        let mut threads = Threads::default();
        threads.want_list("t");
        threads.list_fetched("t", Ok(vec![info(10, "Old", 5, 0), info(20, "New", 9, 0)]), Clock::from_ticks(1));
        let first = reply(30, 10, 1);
        let (changed, fetch) = threads.timeline("t", &[&first], false);
        assert!(changed && fetch.is_empty(), "no page wanted");
        assert_eq!(titles(&threads), ["Old", "New"]);
        // A page wanted shows what the timeline holds at once, then the server's.
        assert!(threads.want_page("t", 10));
        let page = threads.page("t", 10).unwrap();
        assert!(page.loading);
        assert_eq!(page.messages.iter().map(|message| message.id).collect::<Vec<_>>(), [30]);
        let (changed, again) = threads.page_fetched("t", 10, None, Ok((vec![reply(25, 10, 1), reply(30, 10, 1)], true)));
        assert!(changed && !again);
        let page = threads.page("t", 10).unwrap();
        assert!(!page.loading && page.has_older);
        assert_eq!(page.messages.iter().map(|message| message.id).collect::<Vec<_>>(), [25, 30]);
        assert_eq!(threads.older("t", 10), Some(25));
        assert_eq!(threads.older("t", 10), None, "one on its way");
        threads.page_fetched("t", 10, Some(25), Ok((vec![reply(21, 10, 1)], false)));
        assert!(!threads.page("t", 10).unwrap().has_older);
        // Another reply comes: the page takes it and fetches the newest again; a reaction on a held one too.
        let second = reply(31, 10, 2);
        let (_, fetch) = threads.timeline("t", &[&first, &second], false);
        assert_eq!(fetch, [10]);
        assert!(threads.page("t", 10).unwrap().messages.iter().any(|message| message.id == 31));
        threads.page_fetched("t", 10, None, Ok((vec![second.clone()], false)));
        let mut reacted = second.clone();
        reacted.reactions.insert("👍".into(), 1);
        let (_, fetch) = threads.timeline("t", &[&first, &reacted], false);
        assert_eq!(fetch, [10]);
        assert_eq!(threads.page("t", 10).unwrap().messages.last().unwrap().reactions.get("👍"), Some(&1));
        threads.unwant_page("t", 10);
        assert_eq!(threads.page("t", 10), None);
    }

    #[test]
    fn the_caches_runs_seed_a_page_and_fetch_nothing() {
        let mut threads = Threads::default();
        threads.want_list("t");
        let (_, fetch) = threads.timeline("t", &[&reply(30, 10, 1)], true);
        assert!(fetch.is_empty());
        threads.want_page("t", 10);
        assert_eq!(threads.page("t", 10).unwrap().messages.len(), 1);
    }

    #[test]
    fn what_failed_is_asked_again_once_where_a_view_still_wants_it() {
        let mut threads = Threads::default();
        threads.want_list("t");
        threads.list_fetched("t", Err("Cannot show the threads: no server.".into()), Clock::default());
        threads.want_page("t", 10);
        threads.page_fetched("t", 10, None, Err("Cannot show the thread: no server.".into()));
        let open: HashSet<String> = ["t".to_string()].into();
        assert_eq!(threads.retry_failed(&open), (vec!["t".to_string()], vec![("t".to_string(), 10)]));
        assert_eq!(threads.retry_failed(&open), (Vec::new(), Vec::new()), "asked once while on its way");
        assert_eq!(threads.retry_failed(&HashSet::new()), (Vec::new(), Vec::new()), "no view shows the conversation");
    }

    #[test]
    fn a_page_wanted_after_the_timeline_came_shows_what_it_held() {
        let mut threads = Threads::default();
        threads.timeline("t", &[&reply(30, 10, 1)], false);
        threads.want_page("t", 10);
        assert_eq!(threads.page("t", 10).unwrap().messages.len(), 1, "the server cannot be reached: the timeline's messages show");
    }
}
