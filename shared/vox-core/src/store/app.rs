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
}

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
        self.wake_watchers();
    }

    /// Account `key` signed out: it leaves the map, and its actors are no longer one's own.
    pub(crate) fn leave(&self, key: &AccountKey) {
        locked(&self.accounts).retain(|(kept, _)| kept != key);
        locked(&self.identities).signed_out(key);
        locked(&self.status_overrides).remove(key);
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
    pub async fn call_began(self: Arc<Self>, key: ConversationKey) {
        if self.in_call_off.load(std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        let app = self.clone();
        super::in_call::began(app, &self.in_call, key).await;
    }

    /// This client left its call in `key`: the accounts it showed in a call get their earlier status back, where
    /// nothing changed it meanwhile.
    pub async fn call_ended(self: Arc<Self>, key: ConversationKey) {
        let app = self.clone();
        super::in_call::ended(app, &self.in_call, key).await;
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

    // The merged list.

    /// The merged list (`store::views::rows`): the rows of `view` over every account its Accounts keep, each row
    /// carrying its account. `shown_before`: the filter's rows the view delivered last.
    pub fn rows(&self, view: &ListView, shown_before: &[ConversationKey]) -> ListRows<Row> {
        let lists: Vec<(AccountKey, Arc<crate::conversations::ConversationList>)> = self.drivers().into_iter().map(|(key, driver)| (key, driver.list())).collect();
        let borrowed: Vec<(AccountKey, &crate::conversations::ConversationList)> = lists.iter().map(|(key, list)| (key.clone(), list.as_ref())).collect();
        super::views::rows(&borrowed, view, shown_before)
    }

    /// The summary over the accounts `accounts` keeps: the Dock's and the top bar's count, the newest conversation
    /// counted, the menu bar item's badge.
    pub fn summary(&self, accounts: &Accounts) -> AppSummary {
        let parts: Vec<Part> = self
            .drivers()
            .into_iter()
            .filter(|(key, _)| accounts.keeps(key))
            .map(|(key, driver)| {
                let summary = driver.summary();
                let newest = summary.first_unread.as_deref().and_then(|token| driver.conversation(token)).map(|conversation| conversation.last_activity);
                let ringing = !driver.ringing().is_empty();
                Part { account: key, summary, newest, ringing }
            })
            .collect();
        let in_call = self.calls().current_call().is_some();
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
