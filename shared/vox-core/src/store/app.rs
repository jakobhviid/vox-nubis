//! The app's store above the accounts (docs/store.md, 2.1 and 9): one per app run, whatever the number of accounts.
//! One account is the case N = 1, not a special case.
//!
//! - **The accounts:** a map from each signed-in account's key to its store, which is its driver
//!   ([`AccountDriver`]: its list, read state, threads, notifications, rings, intents' queue, request clock and
//!   refresh, its database pair through its files). The platform makes each driver in this app store
//!   ([`AccountDriver::in_app`]) and owns it; the driver joins the map once its account is known (read back at a
//!   start, or connected) and leaves it as it signs out. The map holds them weakly, so a driver ends with its
//!   platform's handle.
//! - **The call manager** ([`CallManager`], section 8.4), keyed by [`ConversationKey`]: one call at a time across
//!   accounts.
//! - **Identities** ([`Identities`]): whose message is one's own, from the set of one's actors on every account.
//! - **The merged list** ([`AppStore::rows`]) and **the summary** ([`AppStore::summary`]) over the accounts the
//!   filter keeps ([`Accounts`]).
//! - **Federated pairs** ([`AppStore::pairs`], `store::pairs`): one conversation on two of one's accounts is one row,
//!   the copy the person chose ([`AppStore::choose_copy`]); the others are quiet: no row, no count, no ring, and a
//!   message alerts once whichever copy tells it ([`AppStore::first_alert`]).
//! - **Intents by key** ([`AppStore::act`], [`AppStore::act_and_wait`]): an intent reaches its own account's lane,
//!   never another's.
//! - **App-wide intents** ([`AppStore::set_status`], [`AppStore::set_talk_setting`]): fanned out to each account's
//!   lane, with one outcome naming the accounts it failed for ([`FanOut`]). An account's lasting status override is a
//!   local fact the fan-out skips; a status set elsewhere is not fought, as nothing here writes on observing.
//!
//! **Lock order:** an account's driver state first, then the app store's locks; never a driver's state while holding
//! one of the app store's. Neither is held across a request or while an event is told, and the app store calls into
//! its drivers only with its own locks let go.

use super::calls::CallManager;
use super::identities::{Identities, Own};
use super::intents::{Action, IntentId, Origin};
use super::keys::{AccountKey, ConversationKey};
use super::pairs::Pairs;
use super::summary::{AppSummary, Part};
use super::views::{ListRows, ListView, Row};
use crate::driver::{AccountDriver, Acted, WeakDriver};
use crate::list_filter::Accounts;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use talk_api::settings::TalkSetting;
use talk_api::user_status::StatusType;

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Watcher = Weak<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub struct AppStore {
    calls: Mutex<CallManager>,
    /// The accounts signed in, in the order they joined.
    accounts: Mutex<Vec<(AccountKey, WeakDriver)>>,
    identities: Mutex<Identities>,
    /// Each account's lasting status (Always Away, say), which the status for all skips.
    status_overrides: Mutex<HashMap<AccountKey, StatusType>>,
    /// The merged list's feeds, woken as any account's list changes.
    watchers: Mutex<Vec<Watcher>>,
    /// This client's call, and the other accounts it shows in a call (`store::in_call`).
    in_call: Mutex<super::in_call::InCall>,
    /// The setting In a Call on Every Account turned off (it is on by default).
    in_call_off: std::sync::atomic::AtomicBool,
    /// The copy of each federated pair the person chose, by its origin's id (`pairs::Origin::id`): the platform keeps
    /// them in `settings.json` and gives them at each start.
    pair_choices: Mutex<HashMap<String, AccountKey>>,
    /// The accounts a Focus keeps, while one is on ([`AppStore::set_focus`]).
    focus: Mutex<Option<Vec<AccountKey>>>,
    /// The federated pairs' messages alerted, by the pair's origin and the message's id ([`AppStore::first_alert`]).
    told: Mutex<std::collections::HashSet<(String, i64)>>,
    /// In a Call on Every Account's status writes still going, which a quit waits for ([`AppStore::statuses_settled`]).
    in_call_writes: Arc<Writes>,
}

/// Writes still going, counted from the moment they are asked for, not from their first turn: a quit right after a
/// call's leave has asked for its put-back finds it counted ([`AppStore::statuses_settled`]).
#[derive(Default)]
struct Writes {
    going: Mutex<usize>,
    settled: tokio::sync::Notify,
}

/// One write of [`Writes`], counted while it lives.
struct Writing(Arc<Writes>);

impl Writes {
    fn start(self: &Arc<Self>) -> Writing {
        *locked(&self.going) += 1;
        Writing(self.clone())
    }
}

impl Drop for Writing {
    fn drop(&mut self) {
        let mut going = locked(&self.0.going);
        *going -= 1;
        if *going == 0 {
            self.0.settled.notify_waiters();
        }
    }
}

/// How many pairs' messages [`AppStore::first_alert`] keeps before it starts again.
const TOLD_KEPT: usize = 512;

impl std::fmt::Debug for AppStore {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("AppStore").field("accounts", &self.accounts()).finish_non_exhaustive()
    }
}

/// An app-wide intent's outcome: the accounts it was sent for, and those it failed for, with why. Accounts left out
/// (an override, a server without the feature) are in neither.
#[derive(Debug, Default)]
pub struct FanOut {
    pub sent: Vec<AccountKey>,
    pub failed: Vec<(AccountKey, talk_api::Error)>,
}

impl FanOut {
    /// It went everywhere it was sent.
    pub fn succeeded(&self) -> bool {
        self.failed.is_empty()
    }

    /// As one result: the first failure, for an app with one account to word as before.
    pub fn result(self) -> talk_api::Result<()> {
        match self.failed.into_iter().next() {
            Some((_, error)) => Err(error),
            None => Ok(()),
        }
    }

    /// What the person is told of it: nothing where it went everywhere; the first failure's sentence alone where it
    /// was sent for one account or failed for every one, as it is true of all; else that sentence with the accounts it
    /// failed for before it, by their labels (else their keys): "On Work: Cannot set your status: the server cannot
    /// be reached."
    pub fn say(&self, action: crate::failure::Action, labels: &crate::accounts::Labels) -> Option<String> {
        let (_, error) = self.failed.first()?;
        let sentence = crate::failure::say(action, error);
        if self.sent.len() < 2 || self.failed.len() == self.sent.len() {
            return Some(sentence);
        }
        let names: Vec<String> = self
            .failed
            .iter()
            .map(|(key, _)| {
                let label = labels.text(key);
                if label.is_empty() { key.to_string() } else { label }
            })
            .collect();
        Some(crate::accounts::failed_on(&crate::accounts::listed(&names), &sentence))
    }
}

impl AppStore {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// This client's calls: the current one, the one on hold, the leaves.
    pub fn calls(&self) -> MutexGuard<'_, CallManager> {
        locked(&self.calls)
    }

    // The accounts.

    /// Account `key` signed in, or was read back at a start (`user_id`: its user on its server): its driver joins the
    /// map, in place of any kept for the key, and its actors are one's own.
    pub(crate) fn join(&self, key: &AccountKey, user_id: &str, driver: WeakDriver) {
        {
            let mut accounts = locked(&self.accounts);
            accounts.retain(|(kept, kept_driver)| kept != key && kept_driver.is_alive());
            accounts.push((key.clone(), driver));
        }
        locked(&self.identities).signed_in(key, user_id);
        self.sync_paired_sensitive();
        self.wake_watchers();
    }

    /// Account `key` signed out: it leaves the map, and its actors are no longer one's own. Its driver's state may
    /// be held: it is out of the map before the others' pairs are worked out again.
    pub(crate) fn leave(&self, key: &AccountKey) {
        locked(&self.accounts).retain(|(kept, _)| kept != key);
        locked(&self.identities).signed_out(key);
        locked(&self.status_overrides).remove(key);
        self.sync_paired_sensitive();
        self.wake_watchers();
    }

    /// The accounts signed in, in the order they joined.
    pub fn accounts(&self) -> Vec<AccountKey> {
        self.drivers().into_iter().map(|(key, _)| key).collect()
    }

    /// Account `key`'s driver, while it is signed in.
    pub fn account(&self, key: &AccountKey) -> Option<AccountDriver> {
        locked(&self.accounts).iter().find(|(kept, _)| kept == key).and_then(|(_, driver)| driver.upgrade())
    }

    /// Every account's driver, in the order they joined.
    pub fn drivers(&self) -> Vec<(AccountKey, AccountDriver)> {
        locked(&self.accounts).iter().filter_map(|(key, driver)| Some((key.clone(), driver.upgrade()?))).collect()
    }

    // Identities.

    /// What account `key`'s views ask of whose messages are one's own.
    pub fn own(&self, key: &AccountKey) -> Own {
        locked(&self.identities).own(key)
    }

    pub fn identities(&self) -> Identities {
        locked(&self.identities).clone()
    }

    // Intents.

    /// Queues an intent on its own account's driver (`Action::account`): what it changes shows at once, and it goes
    /// in that account's lane. None where that account is not signed in: nothing is queued anywhere.
    pub fn act(&self, origin: Origin, action: Action) -> Option<IntentId> {
        let driver = self.account(action.account())?;
        Some(driver.act(origin, action))
    }

    /// [`AppStore::act`], waiting for its outcome; signed out where its account is not signed in.
    pub async fn act_and_wait(&self, origin: Origin, action: Action) -> talk_api::Result<Acted> {
        match self.account(action.account()) {
            Some(driver) => driver.act_and_wait(origin, action).await,
            None => Err(talk_api::Error::SignedOut { what: action.what() }),
        }
    }

    /// What the person may do in conversation `key`, from that conversation's own capabilities on its account
    /// (docs/store.md, 9): the only way `Here` is worked out.
    pub fn here(&self, key: &ConversationKey) -> Option<crate::allowed::Here> {
        self.account(&key.account)?.here(key)
    }

    /// Conversation `key` as its account's list shows it.
    pub fn conversation(&self, key: &ConversationKey) -> Option<talk_api::conversations::Conversation> {
        self.account(&key.account)?.conversation(&key.token)
    }

    // App-wide intents.

    /// The status for all (ROADMAP.md, "One status for all"): `SetStatus` in each account's lane, but those with a
    /// lasting override and those whose server has no statuses. One outcome, naming the accounts it failed for.
    pub async fn set_status(&self, origin: Origin, status: StatusType) -> FanOut {
        fan_out(self.status_targets().into_iter().map(|(key, driver)| (driver, Action::SetStatus { account: key, status })).collect(), origin).await
    }

    /// The accounts the status for all goes to ([`AppStore::set_status`]), with their drivers: connected, with
    /// statuses, and no lasting override. An agent's Do Not Disturb is held in each of their lanes for the person's
    /// confirmation (`mcp::act`).
    pub fn status_targets(&self) -> Vec<(AccountKey, AccountDriver)> {
        let overrides = locked(&self.status_overrides).clone();
        self.drivers().into_iter().filter(|(key, driver)| !overrides.contains_key(key) && driver.session().is_some() && driver.statuses_offered()).collect()
    }

    /// One of Talk's settings for all accounts (ROADMAP.md, "Settings unified as far as they can be"), in each
    /// account's lane, but those whose server lacks it. `only` gives it to one account: a path on one server (the
    /// attachments folder) is never for all, and goes to the first account where `only` names none.
    pub async fn set_talk_setting(&self, origin: Origin, setting: TalkSetting, only: Option<&AccountKey>) -> FanOut {
        let only = only.cloned().or_else(|| match setting {
            TalkSetting::AttachmentFolder(_) => self.accounts().into_iter().next(),
            _ => None,
        });
        let targets = self.drivers().into_iter().filter(|(key, driver)| only.as_ref().is_none_or(|only| only == key) && driver.has_talk_setting(&setting));
        fan_out(targets.map(|(key, driver)| (driver, Action::SetTalkSetting { account: key, setting: setting.clone() })).collect(), origin).await
    }

    /// The setting In a Call on Every Account (`Settings::in_call_for_all`), as the app keeps it.
    pub fn set_in_call_for_all(&self, on: bool) {
        self.in_call_off.store(!on, std::sync::atomic::Ordering::Relaxed);
    }

    /// This client's call in `key` is up: with the setting on, the other accounts show "In a call" (`store::in_call`).
    /// Counted for [`AppStore::statuses_settled`] from this call on.
    pub fn call_began(self: Arc<Self>, key: ConversationKey) -> impl std::future::Future<Output = ()> + Send + 'static {
        let writing = (!self.in_call_off.load(std::sync::atomic::Ordering::Relaxed)).then(|| self.in_call_writes.start());
        async move {
            let Some(_writing) = writing else { return };
            let app = self.clone();
            super::in_call::began(app, &self.in_call, key).await;
        }
    }

    /// This client left its call in `key`: the accounts it showed in a call get their earlier status back, where
    /// nothing changed it meanwhile. Counted for [`AppStore::statuses_settled`] from this call on.
    pub fn call_ended(self: Arc<Self>, key: ConversationKey) -> impl std::future::Future<Output = ()> + Send + 'static {
        let writing = self.in_call_writes.start();
        async move {
            let _writing = writing;
            let app = self.clone();
            super::in_call::ended(app, &self.in_call, key).await;
        }
    }

    /// Waits until In a Call on Every Account's status writes are done: a quit, or an update's restart, just after the
    /// last call's leave would otherwise cut the put-back short and leave the other accounts "In a call" (SPEC.md,
    /// "More than one account"). At once where none is going; the platform bounds the wait.
    pub async fn statuses_settled(&self) {
        loop {
            let mut settled = std::pin::pin!(self.in_call_writes.settled.notified());
            settled.as_mut().enable();
            if *locked(&self.in_call_writes.going) == 0 {
                return;
            }
            settled.await;
        }
    }

    /// Every signed-in account's values of Talk's settings for all (`unified::TalkValues`), in the order they joined;
    /// none for an account not connected.
    pub fn talk_values(&self) -> Vec<(AccountKey, crate::unified::TalkValues)> {
        self.drivers().into_iter().filter_map(|(key, driver)| Some((key, crate::unified::TalkValues::of(&driver.session()?.talk())))).collect()
    }

    /// Account `key`, just added by the person, given the app's values of Talk's settings for all (`kept`, else the
    /// first other account's), each its server has where its own differs (`unified::to_give`). What it was given,
    /// for the notice and Undo; each refused one is left out.
    pub async fn give_app_values(&self, key: &AccountKey, kept: &crate::unified::TalkPreferences) -> Vec<crate::unified::Given> {
        let Some(driver) = self.account(key) else { return Vec::new() };
        // The account's own values as its server has them now, after anything given at connecting.
        let Some(own) = driver.capabilities_now().await.map(|talk| crate::unified::TalkValues::of(&talk)) else { return Vec::new() };
        let first = self.talk_values().into_iter().find(|(other, _)| other != key).map(|(_, values)| values);
        let app = crate::unified::app_values(kept, first.as_ref());
        let origin = Origin::Consequence { of: None, rule: talk_api::ticket::ConsequenceRule::AppValuesForAddedAccount };
        let mut given = Vec::new();
        for each in crate::unified::to_give(&app, &own) {
            if self.set_talk_setting(origin.clone(), each.setting.clone(), Some(key)).await.succeeded() {
                given.push(each);
            }
        }
        given
    }

    /// Undo of [`AppStore::give_app_values`]: account `key` gets its own values back.
    pub async fn undo_given(&self, key: &AccountKey, given: &[crate::unified::Given]) -> FanOut {
        let mut outcome = FanOut::default();
        for each in given {
            let one = self.set_talk_setting(Origin::Person(super::intents::Gesture::Undo), each.before.clone(), Some(key)).await;
            outcome.sent.extend(one.sent);
            outcome.failed.extend(one.failed);
        }
        outcome
    }

    /// Account `key`'s lasting status (`None`: it takes the status for all again).
    pub fn set_status_override(&self, key: &AccountKey, status: Option<StatusType>) {
        let mut overrides = locked(&self.status_overrides);
        match status {
            Some(status) => overrides.insert(key.clone(), status),
            None => overrides.remove(key),
        };
    }

    pub fn status_override(&self, key: &AccountKey) -> Option<StatusType> {
        locked(&self.status_overrides).get(key).copied()
    }

    // Federated pairs.

    /// Every federated pair among the accounts' lists (`store::pairs`), with the person's choices.
    pub fn pairs(&self) -> Pairs {
        let lists = self.lists();
        self.pairs_of(&lists)
    }

    fn lists(&self) -> Vec<(AccountKey, Arc<crate::conversations::ConversationList>)> {
        self.drivers().into_iter().map(|(key, driver)| (key, driver.list())).collect()
    }

    fn pairs_of(&self, lists: &[(AccountKey, Arc<crate::conversations::ConversationList>)]) -> Pairs {
        let borrowed: Vec<(AccountKey, &crate::conversations::ConversationList)> = lists.iter().map(|(key, list)| (key.clone(), list.as_ref())).collect();
        Pairs::of(&borrowed, &locked(&self.pair_choices))
    }

    /// The person's choices of a pair's copy as the platform kept them (`Settings::pairs`), at a start.
    pub fn set_pair_choices(&self, choices: HashMap<String, AccountKey>) {
        *locked(&self.pair_choices) = choices;
        self.wake_watchers();
    }

    /// The person chose conversation `key` as its pair's copy to read and send as: its row in the pair's place, the
    /// other copies quiet. What the platform keeps (the origin's id and the account), none where `key` is in no pair.
    pub fn choose_copy(&self, key: &ConversationKey) -> Option<(String, AccountKey)> {
        let origin = self.pairs().of_copy(key)?.origin.id();
        locked(&self.pair_choices).insert(origin.clone(), key.account.clone());
        self.wake_watchers();
        Some((origin, key.account.clone()))
    }

    /// The copies quiet for rings, by account and token: no ring and no missed call from them, as their pair's shown
    /// copy rings for it. Every account is kept, but those a Focus hides ([`AppStore::set_focus`]).
    pub fn quiet_copies(&self) -> std::collections::HashSet<ConversationKey> {
        let focus = locked(&self.focus).clone();
        self.pairs().quiet(|account| focus.as_ref().is_none_or(|kept| kept.contains(account)))
    }

    /// [`AppStore::quiet_copies`] of account `key`, by token.
    pub fn quiet_tokens(&self, key: &AccountKey) -> std::collections::HashSet<String> {
        // Every conversation of an account a Focus filter hides (D52).
        if self.hidden_by_focus(key) {
            return self.account(key).map(|driver| driver.list().all().map(|conversation| conversation.token.clone()).collect()).unwrap_or_default();
        }
        self.quiet_copies().into_iter().filter(|copy| &copy.account == key).map(|copy| copy.token).collect()
    }

    /// Works out which copies of federated pairs show sensitive because another copy is (`Pairs::sensitive_by_pair`)
    /// and tells each account's list: one conversation, sensitive once, for its row, an agent, a banner and the
    /// search alike. After any account's list changed, and as an account joins or leaves; never with a driver's
    /// state held, as it reads every account's list.
    pub(crate) fn sync_paired_sensitive(&self) {
        let drivers = self.drivers();
        let lists: Vec<(AccountKey, Arc<crate::conversations::ConversationList>)> = drivers.iter().map(|(key, driver)| (key.clone(), driver.list())).collect();
        let pairs = self.pairs_of(&lists);
        let marked = if pairs.is_empty() {
            std::collections::HashSet::new()
        } else {
            pairs.sensitive_by_pair(|copy| drivers.iter().find(|(key, _)| *key == copy.account).is_some_and(|(_, driver)| driver.own_sensitive(&copy.token)))
        };
        for (key, driver) in &drivers {
            driver.set_paired_sensitive(marked.iter().filter(|copy| &copy.account == key).map(|copy| copy.token.clone()).collect());
        }
    }

    /// Whether conversation `key` is sensitive as its row shows it: by its own flag, or by its pair's
    /// ([`AppStore::sync_paired_sensitive`]). What a picture of the window covers and an agent is never shown.
    pub fn is_sensitive(&self, key: &ConversationKey) -> bool {
        self.conversation(key).is_some_and(|conversation| conversation.is_sensitive)
    }

    /// Account `key`'s list as what lists every account shows it (Go To, the desktop's search, Spotlight, an agent's
    /// list): without its quiet copies, as the merged list shows it with every account.
    pub fn shown_list(&self, key: &AccountKey) -> Option<Arc<crate::conversations::ConversationList>> {
        let lists = self.lists();
        let quiet = self.pairs_of(&lists).quiet(|_| true);
        lists.into_iter().find(|(kept, _)| kept == key).map(|(key, list)| without_quiet(&key, list, &quiet))
    }

    /// Whether message `message` of conversation `key` is to alert: always outside a federated pair; in one, only the
    /// first time any of its copies tells it (message ids are the host's on every copy), so one message alerts once.
    pub fn first_alert(&self, pairs: &Pairs, key: &ConversationKey, message: i64) -> bool {
        let Some(pair) = pairs.of_copy(key) else { return true };
        let mut told = locked(&self.told);
        let first = told.insert((pair.origin.id(), message));
        // Kept small: a message is told within minutes of another copy's telling it.
        if told.len() > TOLD_KEPT {
            told.clear();
            told.insert((pair.origin.id(), message));
        }
        first
    }

    /// The conversation to open for `key`: its pair's shown copy where it is a quiet one (a notification from it),
    /// else itself.
    pub fn opens(&self, key: &ConversationKey) -> ConversationKey {
        let focus = locked(&self.focus).clone();
        self.pairs().shown(key, |account| focus.as_ref().is_none_or(|kept| kept.contains(account)))
    }

    // A Focus (the Mac's Focus filters, D27).

    /// The accounts a Focus keeps, while one is on (`None`: no Focus filter, or one keeping every account): the others'
    /// banners and rings go quiet, and a pair's copy on an account it keeps speaks for it.
    pub fn set_focus(&self, accounts: Option<Vec<AccountKey>>) {
        *locked(&self.focus) = accounts;
        self.wake_watchers();
    }

    pub fn focus(&self) -> Option<Vec<AccountKey>> {
        locked(&self.focus).clone()
    }

    /// Whether a Focus filter hides account `key` (D52): its banners, rings and missed calls go quiet, as its rows and
    /// its part of the Dock's count do (`list_filter::Accounts::under_focus`). None while no Focus filter is on.
    pub fn hidden_by_focus(&self, key: &AccountKey) -> bool {
        locked(&self.focus).as_ref().is_some_and(|kept| !kept.is_empty() && !kept.contains(key))
    }

    /// The accounts the list, the summary and the Dock's count show: `chosen` (the filter chosen by hand) under the
    /// Focus filter's accounts while one is on.
    pub fn shown_accounts(&self, chosen: &Accounts) -> Accounts {
        chosen.under_focus(locked(&self.focus).as_deref())
    }

    // The merged list.

    /// The merged list (`store::views::rows`): the rows of `view` over every account its Accounts keep, each row
    /// carrying its account, a federated pair's quiet copies left out. `shown_before`: the filter's rows the view
    /// delivered last.
    pub fn rows(&self, view: &ListView, shown_before: &[ConversationKey]) -> ListRows<Row> {
        let lists = self.lists();
        let quiet = self.pairs_of(&lists).quiet(|account| view.accounts.keeps(account));
        let lists: Vec<(AccountKey, Arc<crate::conversations::ConversationList>)> = lists.into_iter().map(|(key, list)| (key.clone(), without_quiet(&key, list, &quiet))).collect();
        let borrowed: Vec<(AccountKey, &crate::conversations::ConversationList)> = lists.iter().map(|(key, list)| (key.clone(), list.as_ref())).collect();
        super::views::rows(&borrowed, view, shown_before)
    }

    /// The summary over the accounts `accounts` keeps: the Dock's and the top bar's count, the newest conversation
    /// counted, the menu bar item's badge. A federated pair counts once, as its shown copy.
    pub fn summary(&self, accounts: &Accounts) -> AppSummary {
        let drivers = self.drivers();
        let lists: Vec<(AccountKey, Arc<crate::conversations::ConversationList>)> = drivers.iter().map(|(key, driver)| (key.clone(), driver.list())).collect();
        let quiet = self.pairs_of(&lists).quiet(|account| accounts.keeps(account));
        let in_call = self.calls().current_call().is_some();
        let parts: Vec<Part> = drivers
            .into_iter()
            .zip(lists)
            .filter(|((key, _), _)| accounts.keeps(key))
            .map(|((key, driver), (_, list))| {
                let ringing = !driver.ringing().is_empty();
                let list = without_quiet(&key, list, &quiet);
                let summary = super::summary::summary(&list, ringing, in_call);
                let newest = summary.first_unread.as_deref().and_then(|token| list.get(token)).map(|conversation| conversation.last_activity);
                Part { account: key, summary, newest, ringing }
            })
            .collect();
        super::summary::merged(&parts, in_call)
    }

    /// Wakes `watcher` each time any account's list changes, or an account joins or leaves, while it lives.
    pub fn watch_list(&self, watcher: Watcher) {
        locked(&self.watchers).push(watcher);
    }

    /// Wakes every list's watchers: something the rows show changed outside the store (an account's label).
    pub fn wake_lists(&self) {
        self.wake_watchers();
    }

    pub(crate) fn wake_watchers(&self) {
        let watchers: Vec<Arc<dyn Fn() + Send + Sync>> = {
            let mut watchers = locked(&self.watchers);
            watchers.retain(|watcher| watcher.strong_count() > 0);
            watchers.iter().filter_map(Weak::upgrade).collect()
        };
        for watcher in watchers {
            watcher();
        }
    }
}

/// Account `key`'s list without its copies in `quiet` (the same list where it has none).
fn without_quiet(key: &AccountKey, list: Arc<crate::conversations::ConversationList>, quiet: &std::collections::HashSet<ConversationKey>) -> Arc<crate::conversations::ConversationList> {
    let tokens: std::collections::HashSet<String> = quiet.iter().filter(|copy| &copy.account == key).map(|copy| copy.token.clone()).collect();
    if tokens.is_empty() {
        list
    } else {
        Arc::new(list.without(&tokens))
    }
}

/// Each intent in its own account's lane at once, their answers gathered into one outcome in the accounts' order.
async fn fan_out(targets: Vec<(AccountDriver, Action)>, origin: Origin) -> FanOut {
    let sent: Vec<AccountKey> = targets.iter().map(|(_, action)| action.account().clone()).collect();
    let mut answers = tokio::task::JoinSet::new();
    for (driver, action) in targets {
        let origin = origin.clone();
        answers.spawn(async move { (action.account().clone(), driver.act_and_wait(origin, action).await) });
    }
    let mut failed = Vec::new();
    while let Some(answer) = answers.join_next().await {
        if let Ok((key, Err(error))) = answer {
            failed.push((key, error));
        }
    }
    failed.sort_by_key(|(key, _)| sent.iter().position(|sent| sent == key));
    FanOut { sent, failed }
}
