//! More than one account on the Mac (SPEC.md, "More than one account"; docs/store.md, 9): one [`VoxApp`] per run holds
//! the core's `AppStore` and what every account shares (the settings, the files, Go To's learning, the call), and
//! each [`Account`] is made in it (`Account::in_app`), its driver joining the app store (`AccountDriver::in_app`).
//!
//! **How Swift names a conversation.** Swift keeps talking to the first account's `Account` (the app's primary, the
//! first in `accounts.json`), as it did with one account: a conversation of the first account is named by its token,
//! one of another account by its token, a space and its account's key (`ConversationKey::id`). The primary routes a
//! call that names another account's conversation to that account ([`Routed`]), and everything an account hands Swift
//! names its conversations so ([`Account::named`]). The system's own names (Spotlight, Handoff) are Swift's
//! `ConversationRef`, account and token apart.
//!
//! **Labels and each account's settings** are the core's (`vox_core::accounts`), kept in `settings.json` by key.

use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, Weak};

use vox_core::accounts::{self as core_accounts, LabelColour};
use vox_core::files::{AccountFiles, Paths};
use vox_core::store::app::AppStore;
use vox_core::store::{AccountKey, ConversationKey};

use crate::account::{Account, AccountDetails, AccountPaths, Status};

/// Where a call naming a conversation goes: this account, with the conversation's token, or another account.
pub(crate) enum Routed {
    Here(String),
    There(Arc<Account>, String),
}

/// The app: what every account shares, made once per run.
#[derive(uniffi::Object)]
pub struct VoxApp {
    pub(crate) store: Arc<AppStore>,
    pub(crate) files: AccountFiles,
    pub(crate) settings: Arc<crate::settings::SettingsKeeper>,
    pub(crate) palette: Arc<crate::palette::PaletteShared>,
    pub(crate) focused: Arc<AtomicBool>,
    pub(crate) calls: Arc<crate::calls::CallsShared>,
    /// The accounts made in it, to route to.
    accounts: Mutex<Vec<Weak<Account>>>,
    /// What each account just added was given of the app's values of Talk's settings, for its notice's Undo
    /// (`vox_core::unified`).
    given: Mutex<std::collections::HashMap<String, Vec<vox_core::unified::Given>>>,
}

/// An account's label as it shows (`vox_core::accounts::AccountLabel`): empty with one account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountLabel {
    pub key: String,
    pub text: String,
    /// The colour's key (`blue`, `orange`, ...): the label shows as a tinted pill.
    pub colour: Option<String>,
}

/// An account's own settings page (Settings, Accounts): what was chosen, and what shows.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct AccountSettingsView {
    pub key: String,
    /// The label chosen; none: the automatic one.
    pub label: Option<String>,
    /// The label as it would show with more than one account: the chosen one, else the automatic one.
    pub shown: String,
    pub colour: Option<String>,
    /// The lasting status; none: the same as the other accounts.
    pub status: Option<Status>,
}

/// One of the label colours, in the order they are offered.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LabelColourChoice {
    pub key: String,
    /// Its name, in the app's language.
    pub name: String,
}

fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[uniffi::export]
impl VoxApp {
    /// The app, its files under `paths` (the app's container), every account's among them.
    #[uniffi::constructor]
    pub fn new(paths: AccountPaths) -> Arc<Self> {
        let paths = Paths { config: paths.config.into(), data: paths.data.into(), cache: paths.cache.into() };
        // Each account's state in its database, in the app's container (`vox_disk`), the files only where that cannot
        // be used (`vox_core::files`).
        let files = AccountFiles::with_disk(paths.clone(), Arc::new(vox_disk::SqliteDisk::new(paths)));
        let settings = crate::settings::SettingsKeeper::open(&files.paths().config);
        let palette = crate::palette::PaletteShared::open(&files.paths().data);
        let store = AppStore::new();
        store.set_in_call_for_all(settings.get().in_call_for_all);
        store.set_pair_choices(settings.get().pair_choices());
        Arc::new(Self {
            store,
            files,
            settings,
            palette,
            focused: Arc::new(AtomicBool::new(false)),
            calls: Arc::new(crate::calls::CallsShared::default()),
            accounts: Mutex::new(Vec::new()),
            given: Mutex::new(Default::default()),
        })
    }

    /// The accounts kept, in the order they were added: the first is the app's primary (module docs).
    pub fn kept_accounts(&self) -> Vec<AccountDetails> {
        self.files.accounts().iter().map(AccountDetails::from).collect()
    }

    /// Every kept account's label as it shows now: all empty with one account (`vox_core::accounts::labels`).
    pub fn labels(&self) -> Vec<AccountLabel> {
        let accounts = self.files.accounts();
        let labels = core_accounts::labels(&accounts, &self.settings.get().accounts);
        accounts
            .iter()
            .map(|account| {
                let label = labels.of(&AccountKey::of(account));
                AccountLabel { key: account.key(), text: label.text, colour: label.colour.map(|colour| colour.key().to_string()) }
            })
            .collect()
    }

    /// An account's settings page.
    pub fn account_settings(&self, key: String) -> AccountSettingsView {
        let chosen = self.settings.get().account(&key);
        let accounts = self.files.accounts();
        // The label as it shows with two or more: the chosen one, else the automatic one.
        let shown = match &chosen.label {
            Some(label) => label.trim().to_string(),
            None => accounts
                .iter()
                .position(|account| account.key() == key)
                .map(|index| core_accounts::default_label(&accounts, index, &self.settings.get().accounts))
                .unwrap_or_default(),
        };
        let status = chosen.status_override().map(Status::from);
        AccountSettingsView { key, label: chosen.label, shown, colour: chosen.colour, status }
    }

    /// Changes an account's label: none goes back to the automatic one, an empty one shows nothing.
    pub fn set_account_label(&self, key: String, label: Option<String>) {
        self.settings.change(|settings| settings.change_account(&key, |account| account.label = label));
        self.store.wake_lists();
    }

    /// Gives an account's label a colour, or none (plain text).
    pub fn set_account_colour(&self, key: String, colour: Option<String>) {
        let colour = colour.and_then(|colour| LabelColour::parse(&colour)).map(|colour| colour.key().to_string());
        self.settings.change(|settings| settings.change_account(&key, |account| account.colour = colour));
        self.store.wake_lists();
    }

    /// The colour offered when an account's colour is turned on: the first no other account has.
    pub fn offered_colour(&self, key: String) -> String {
        let settings = self.settings.get();
        let taken: Vec<LabelColour> = settings.accounts.iter().filter(|(other, _)| **other != key).filter_map(|(_, account)| account.colour()).collect();
        LabelColour::offered(&taken).key().to_string()
    }

    /// An account's lasting status (none: the same as the other accounts): kept, held by the app store's fan-out, and
    /// set on its server at once.
    pub fn set_account_status(&self, key: String, status: Option<Status>) {
        let status: Option<talk_api::user_status::StatusType> = status.map(Into::into);
        self.settings.change(|settings| settings.change_account(&key, |account| account.set_status_override(status)));
        let account = AccountKey::from_kept(key);
        self.store.set_status_override(&account, status);
        if let Some(status) = status {
            let action = vox_core::store::Action::SetStatus { account: account.clone(), status };
            self.store.act(vox_core::store::Origin::Person(vox_core::store::Gesture::Menu), action);
        }
    }

    /// The account the list shows alone (the filter's Accounts section); none: every account.
    pub fn account_filter(&self) -> Option<String> {
        let kept = self.settings.get().account_filter;
        (!kept.is_empty() && self.files.accounts().iter().any(|account| account.key() == kept)).then_some(kept)
    }

    pub fn set_account_filter(&self, key: Option<String>) {
        self.settings.change(|settings| settings.account_filter = key.unwrap_or_default());
        self.store.wake_lists();
    }

    /// The accounts a Focus filter keeps while one is on (`VoxFocusFilter`, an App Intents `SetFocusFilterIntent`; docs/
    /// store.md, D51 and D52), by their keys; none, or none of them signed in, while no Focus filter is on (or the
    /// person chose Show All). Kept in memory: the system tells the filter again at each start.
    pub fn set_focus_accounts(&self, keys: Option<Vec<String>>) {
        let kept: Vec<String> = self.files.accounts().iter().map(|account| account.key()).collect();
        let keys = keys.map(|keys| keys.into_iter().filter(|key| kept.contains(key)).map(AccountKey::from_kept).collect::<Vec<_>>()).filter(|keys| !keys.is_empty());
        log::info!("focus: {}", keys.as_ref().map_or_else(|| "no filter".to_string(), |keys| format!("{} accounts kept", keys.len())));
        self.store.set_focus(keys);
    }

    /// The accounts a Focus filter keeps now, by their keys ([`VoxApp::set_focus_accounts`]).
    pub fn focus_accounts(&self) -> Option<Vec<String>> {
        self.store.focus().map(|keys| keys.iter().map(ToString::to_string).collect())
    }

    /// A federated pair's copies (`vox_core::store::pairs`), for the conversation menu's Read and Write As: each
    /// copy as Swift names it, by its account's name, the one shown chosen. Empty where `named` is in no pair.
    pub fn read_as_choices(&self, named: String) -> Vec<ReadAsChoice> {
        let Some(key) = self.key_of(&named) else { return Vec::new() };
        let pairs = self.store.pairs();
        let Some(pair) = pairs.of_copy(&key) else { return Vec::new() };
        let accounts = self.files.accounts();
        let labels = core_accounts::labels(&accounts, &self.settings.get().accounts);
        let shown = pair.chosen_or_first().clone();
        pair.copies
            .iter()
            .map(|copy| {
                let label = labels.of(&copy.account).text;
                let name = if label.is_empty() { accounts.iter().find(|account| account.key() == copy.account.as_str()).map_or_else(|| copy.account.to_string(), |account| account.display_name.clone()) } else { label };
                ReadAsChoice { named: self.named(copy), name, chosen: *copy == shown }
            })
            .collect()
    }

    /// Read and Write As: the copy `named` shows its pair's conversation from now on, in the list and the window, and
    /// what is written there goes as its account; kept in `settings.json` (`pairs`). Whether it was a pair's copy.
    pub fn read_as(&self, named: String) -> bool {
        let Some(key) = self.key_of(&named) else { return false };
        let Some((origin, account)) = self.store.choose_copy(&key) else { return false };
        self.settings.change(|settings| {
            settings.pairs.insert(origin, account.to_string());
        });
        true
    }

    /// The account New Conversation starts as: the filter's, else the one last started from, else the first
    /// (`vox_core::accounts::starting_account`).
    pub fn starting_account(&self) -> Option<String> {
        let signed_in: Vec<AccountKey> = self.files.accounts().iter().map(AccountKey::of).collect();
        let settings = self.settings.get();
        let filter = self.store.shown_accounts(&settings.accounts_shown(&signed_in));
        let last = Some(settings.last_account.clone()).filter(|last| !last.is_empty()).map(AccountKey::from_kept);
        core_accounts::starting_account(&signed_in, &filter, last.as_ref()).map(|key| key.to_string())
    }

    /// The account `key`, just added and connected, takes the app's values of Talk's settings where its own differ
    /// (`vox_core::unified`): the notice that lists what changed, for the sidebar with Undo; none where nothing did.
    pub async fn give_app_values(&self, key: String) -> Option<String> {
        let account = AccountKey::from_kept(key.clone());
        let (store, kept, asked) = (self.store.clone(), self.settings.get().talk, account.clone());
        let given = crate::cancellable(None, async move { Ok(store.give_app_values(&asked, &kept).await) }).await.unwrap_or_default();
        let accounts = self.files.accounts();
        let label = core_accounts::labels(&accounts, &self.settings.get().accounts).of(&account).text;
        let name = if label.is_empty() { accounts.iter().find(|kept| kept.key() == key).map(|kept| kept.display_name.clone()).unwrap_or_default() } else { label };
        let notice = vox_core::unified::notice(&name, &given)?;
        locked(&self.given).insert(key, given);
        Some(notice)
    }

    /// Undo of [`VoxApp::give_app_values`]: the account gets its own values back. The failure's words, if one failed.
    pub async fn undo_given(&self, key: String) -> Option<String> {
        let given = locked(&self.given).remove(&key)?;
        let (store, account) = (self.store.clone(), AccountKey::from_kept(key));
        let outcome = crate::cancellable(None, async move { Ok(store.undo_given(&account, &given).await.result()) }).await.ok()?;
        outcome.err().map(|error| vox_core::failure::say(vox_core::failure::Action::ChangePreference, &error))
    }

    /// The account a conversation was started from or opened in, for the next New Conversation.
    pub fn remember_account(&self, key: String) {
        if self.settings.get().last_account != key {
            self.settings.change(|settings| settings.last_account = key);
        }
    }
}

impl VoxApp {
    /// The accounts the list and the Dock's count show: the filter chosen by hand, with more than one account, under
    /// a Focus filter's accounts while one is on (`vox_core::list_filter::Accounts::under_focus`).
    pub(crate) fn shown_accounts(&self) -> vox_core::list_filter::Accounts {
        let chosen = match self.account_filter() {
            Some(key) if self.kept_accounts().len() > 1 => vox_core::list_filter::Accounts::One(AccountKey::from_kept(key)),
            _ => vox_core::list_filter::Accounts::All,
        };
        self.store.shown_accounts(&chosen)
    }

    /// An account made in the app, routed to from now on.
    pub(crate) fn join(&self, account: &Arc<Account>) {
        let mut accounts = locked(&self.accounts);
        accounts.retain(|known| known.strong_count() > 0);
        accounts.push(Arc::downgrade(account));
    }

    /// The account made in the app for `key`.
    pub(crate) fn account(&self, key: &AccountKey) -> Option<Arc<Account>> {
        locked(&self.accounts).iter().filter_map(Weak::upgrade).find(|account| account.account_key().as_ref() == Some(key))
    }

    /// The primary account's key: the first kept (module docs).
    pub(crate) fn primary(&self) -> Option<AccountKey> {
        self.files.accounts().first().map(AccountKey::of)
    }

    /// How Swift names `key`'s conversation (module docs).
    pub(crate) fn named(&self, key: &ConversationKey) -> String {
        if self.primary().as_ref() == Some(&key.account) { key.token.clone() } else { key.id() }
    }

    /// The conversation Swift names `named`: another account's by its id, the primary's by its token.
    pub(crate) fn key_of(&self, named: &str) -> Option<ConversationKey> {
        ConversationKey::from_id(named).or_else(|| Some(self.primary()?.conversation(named)))
    }
}

/// One of a federated pair's copies, as the conversation menu's Read and Write As offers it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ReadAsChoice {
    /// The copy, as Swift names a conversation (module docs).
    pub named: String,
    /// Its account's label, or name where it has none.
    pub name: String,
    /// The copy that shows now.
    pub chosen: bool,
}

/// The label colours in the order they are offered, with their names.
#[uniffi::export]
pub fn label_colours() -> Vec<LabelColourChoice> {
    LabelColour::all().map(|colour| LabelColourChoice { key: colour.key().to_string(), name: colour.words().to_string() }).collect()
}

/// A row's time with its account's label before it ("Work · 12:57"), or the label before any line (a header's).
#[uniffi::export]
pub fn account_label_and(label: String, line: String) -> String {
    core_accounts::label_and_time(&label, &line)
}

/// What a screen reader says for a row's time with its label ("Work, 12:57").
#[uniffi::export]
pub fn account_spoken_time(label: String, time: String) -> String {
    core_accounts::spoken_time(&label, &time)
}

/// The composer's placeholder: "Message Design review", "Message Design review as Work".
#[uniffi::export]
pub fn composer_placeholder(name: String, label: String) -> String {
    core_accounts::composer_placeholder(&name, &label)
}

/// Said where a conversation is dragged among another account's in Manual order (`vox_core::accounts`).
#[uniffi::export]
pub fn order_stays_in_account_words() -> String {
    core_accounts::order_stays_in_account().to_string()
}

/// Said where a message or a file is dragged onto another account's conversation (`vox_core::accounts`).
#[uniffi::export]
pub fn forwarding_stays_in_account_words() -> String {
    core_accounts::forwarding_stays_in_account().to_string()
}

/// New Conversation's choice of account: "As: Work".
#[uniffi::export]
pub fn account_as(label: String, name: String) -> String {
    core_accounts::as_account(&label, &name)
}

/// A title with the label after it ("Design review · Work"), for the call window.
#[uniffi::export]
pub fn account_titled(title: String, label: String) -> String {
    core_accounts::titled(&title, &label)
}

/// A conversation's token in its Swift name (module docs): the token alone, whatever account.
#[uniffi::export]
pub fn conversation_token(named: String) -> String {
    ConversationKey::token_of(&named).to_string()
}
