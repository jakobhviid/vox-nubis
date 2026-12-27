//! More than one account, as a person sees it (SPEC.md, "More than one account"; ROADMAP.md's design): each account's
//! label, its optional colour, its lasting status, and the account New Conversation starts as.
//!
//! - **Labels** ([`labels`]): nothing while there is one account. With two or more, each has a short label shown
//!   beside the row's time ("Work · 12:57"), in the conversation's header, the composer's placeholder, notifications,
//!   Go To, search and the call window. Its first text is the server's own name from its theming, shortened, or the
//!   user's name where two accounts are on one server ([`default_label`]); the person may change it, and may leave it
//!   empty, so the account one mostly lives in goes unmarked.
//! - **Colours** ([`LabelColour`]): optional. Given one, the label is a small tinted pill. The colour offered first is
//!   the first of a well-separated set no other account has ([`LabelColour::offered`]).
//! - **Each account's settings** ([`AccountSettings`]) live in the app's `settings.json` by account key
//!   (`Settings::accounts`), beside the app's own: the label, the colour, the lasting status (Always Away, say, which
//!   the status for all skips: `store::app::AppStore::set_status_override`), and the server's name as last read.

use crate::account::Account;
use crate::i18n::{fill, to_translate, tr};
use crate::store::keys::AccountKey;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use talk_api::user_status::StatusType;

/// How long a label made from a name may be, in characters, before it is cut ("Acme Corporation" is "Acme").
pub const LABEL_CHARS: usize = 12;

/// The name every Nextcloud has until its admin names it: no help in telling two servers apart.
const STOCK_NAME: &str = "Nextcloud";

/// One account's own settings, kept in `settings.json` by its key (`Settings::accounts`). Every field may be missing:
/// an account nobody changed has none.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AccountSettings {
    /// The label the person gave, which may be empty; none: the automatic one ([`default_label`]).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// The label's colour ([`LabelColour::key`]); none: plain text in the secondary colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub colour: Option<String>,
    /// The account's lasting status (`StatusType`, as Talk names it: `away`, `dnd`, `busy`, `invisible`), which the
    /// status for all leaves alone; none: it takes the status for all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    /// The server's own name from its theming, as connecting last read it (`AccountDriver::server_name`), for the
    /// label before the next connection.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_name: Option<String>,
}

impl AccountSettings {
    /// The lasting status, read.
    pub fn status_override(&self) -> Option<StatusType> {
        let status = self.status.as_deref()?;
        serde_json::from_value::<StatusType>(serde_json::Value::String(status.to_string())).ok().filter(|status| STATUS_OVERRIDES.contains(status))
    }

    pub fn set_status_override(&mut self, status: Option<StatusType>) {
        self.status = status.filter(|status| STATUS_OVERRIDES.contains(status)).and_then(|status| serde_json::to_value(status).ok()).and_then(|value| value.as_str().map(str::to_string));
    }

    pub fn colour(&self) -> Option<LabelColour> {
        self.colour.as_deref().and_then(LabelColour::parse)
    }

    /// Nothing set: the entry need not be kept.
    pub fn is_empty(&self) -> bool {
        self == &Self::default()
    }
}

/// The lasting statuses an account may keep, in the order the settings page offers them after "Same as Others".
pub const STATUS_OVERRIDES: [StatusType; 4] = [StatusType::Away, StatusType::Busy, StatusType::Dnd, StatusType::Invisible];

/// What the settings page calls an account without a lasting status.
pub fn same_as_others() -> &'static str {
    // Translators: an account's status choice in its settings: it takes the status set for every account.
    tr("Same as Other Accounts")
}

/// A label's colour: GNOME's accent colours, which the Mac's system colours match one for one (systemBlue,
/// systemOrange and so on, Slate its gray), so it looks at home on each and follows light and dark. Listed in the order
/// offered: each next one as far from those before as the set allows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LabelColour {
    Blue,
    Orange,
    Green,
    Purple,
    Red,
    Teal,
    Yellow,
    Pink,
    Slate,
}

const COLOURS: [(LabelColour, &str, &str); 9] = [
    // Translators: the names of the colours an account's label may have.
    (LabelColour::Blue, "blue", to_translate("Blue")),
    (LabelColour::Orange, "orange", to_translate("Orange")),
    (LabelColour::Green, "green", to_translate("Green")),
    (LabelColour::Purple, "purple", to_translate("Purple")),
    (LabelColour::Red, "red", to_translate("Red")),
    (LabelColour::Teal, "teal", to_translate("Teal")),
    (LabelColour::Yellow, "yellow", to_translate("Yellow")),
    (LabelColour::Pink, "pink", to_translate("Pink")),
    (LabelColour::Slate, "slate", to_translate("Slate")),
];

impl LabelColour {
    /// Every colour, in the order offered.
    pub fn all() -> impl Iterator<Item = LabelColour> {
        COLOURS.iter().map(|(colour, _, _)| *colour)
    }

    /// Its key in the settings, and the name the platforms map to their own colour.
    pub fn key(self) -> &'static str {
        COLOURS.iter().find(|(colour, _, _)| *colour == self).map(|(_, key, _)| *key).unwrap_or("blue")
    }

    pub fn parse(key: &str) -> Option<Self> {
        COLOURS.iter().find(|(_, known, _)| *known == key).map(|(colour, _, _)| *colour)
    }

    /// Its name, as the colour choice says it.
    pub fn words(self) -> &'static str {
        COLOURS.iter().find(|(colour, _, _)| *colour == self).map(|(_, _, words)| tr(words)).unwrap_or_default()
    }

    /// The colour offered to an account turning its colour on: the first no other account has, or, with every one
    /// taken, the one fewest have.
    pub fn offered(taken: &[LabelColour]) -> Self {
        Self::all().min_by_key(|colour| taken.iter().filter(|taken| *taken == colour).count()).unwrap_or(LabelColour::Blue)
    }

    /// The pill's text colour on Linux, GNOME's palette in the shade that reads on the light or the dark style; its fill
    /// is the same at a low opacity, as Adwaita tints its own pills.
    pub fn adwaita(self, dark: bool) -> &'static str {
        match (self, dark) {
            (LabelColour::Blue, false) => "#1c71d8",
            (LabelColour::Blue, true) => "#78aeed",
            (LabelColour::Orange, false) => "#c64600",
            (LabelColour::Orange, true) => "#ffa348",
            (LabelColour::Green, false) => "#1b8553",
            (LabelColour::Green, true) => "#8ff0a4",
            (LabelColour::Purple, false) => "#813d9c",
            (LabelColour::Purple, true) => "#dc8add",
            (LabelColour::Red, false) => "#c01c28",
            (LabelColour::Red, true) => "#f66151",
            (LabelColour::Teal, false) => "#0f7584",
            (LabelColour::Teal, true) => "#7bdff4",
            (LabelColour::Yellow, false) => "#8f6400",
            (LabelColour::Yellow, true) => "#f8e45c",
            (LabelColour::Pink, false) => "#b5397a",
            (LabelColour::Pink, true) => "#f4a6c9",
            (LabelColour::Slate, false) => "#56687a",
            (LabelColour::Slate, true) => "#a7b8c8",
        }
    }
}

/// The pills' style on Linux: each colour's text, and its fill at a low opacity, for the light style and under the
/// window's `dark` class, as GTK's CSS takes them (`.account-pill.blue`).
pub fn adwaita_css() -> String {
    let mut css = String::new();
    for colour in LabelColour::all() {
        for (scope, dark) in [("", false), (".dark ", true)] {
            let shade = colour.adwaita(dark);
            css.push_str(&format!("{scope}.account-pill.{key} {{ color: {shade}; background-color: alpha({shade}, 0.16); }}\n", key = colour.key()));
        }
    }
    css
}

/// An account's label as it shows: its text (maybe empty) and its colour.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AccountLabel {
    pub text: String,
    pub colour: Option<LabelColour>,
}

impl AccountLabel {
    /// Nothing shows for it: one account, or a label left empty.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

/// Every account's label, by key: all empty while there is one account.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Labels {
    labels: Vec<(AccountKey, AccountLabel)>,
}

impl Labels {
    /// Account `key`'s label; empty for an account not known.
    pub fn of(&self, key: &AccountKey) -> AccountLabel {
        self.labels.iter().find(|(kept, _)| kept == key).map(|(_, label)| label.clone()).unwrap_or_default()
    }

    /// Account `key`'s label's text; empty for none.
    pub fn text(&self, key: &AccountKey) -> String {
        self.of(key).text
    }

    /// Whether any label shows (two accounts or more, one with text).
    pub fn any(&self) -> bool {
        self.labels.iter().any(|(_, label)| !label.is_empty())
    }

    pub fn iter(&self) -> impl Iterator<Item = &(AccountKey, AccountLabel)> {
        self.labels.iter()
    }
}

/// Every account's label (`accounts` in the order they were added, `settings` by key): nothing with one account;
/// with more, the label the person gave, or [`default_label`].
pub fn labels(accounts: &[Account], settings: &HashMap<String, AccountSettings>) -> Labels {
    let none = AccountSettings::default();
    let shown = accounts.len() > 1;
    let labels = accounts
        .iter()
        .enumerate()
        .map(|(index, account)| {
            let own = settings.get(&account.key()).unwrap_or(&none);
            let text = match &own.label {
                _ if !shown => String::new(),
                Some(chosen) => chosen.trim().to_string(),
                None => default_label(accounts, index, settings),
            };
            let colour = if shown && !text.is_empty() { own.colour() } else { None };
            (AccountKey::of(account), AccountLabel { text, colour })
        })
        .collect();
    Labels { labels }
}

/// Account `index`'s automatic label among `accounts`: the user's first name where another account is on the same
/// server; else the server's own name from its theming, shortened, where it is not Nextcloud's stock name and no other
/// server has it; else the server's host, shortened ("cloud.example.com" is "Example"). Two servers whose labels are
/// the same are told apart by the first of these that differs between them: the name in the host, uncut
/// ("Abcdefghijklmnop"); the host's whole name ("cloud.acme.com" beside "files.acme.org"); the host with its port
/// and path ("127.0.0.1:8280" beside "127.0.0.1:8380").
pub fn default_label(accounts: &[Account], index: usize, settings: &HashMap<String, AccountSettings>) -> String {
    let Some(account) = accounts.get(index) else { return String::new() };
    let mine = candidate(accounts, index, settings);
    let host = host_of(account);
    let clashing: Vec<String> = accounts
        .iter()
        .enumerate()
        .filter(|(other, kept)| *other != index && host_of(kept) != host && candidate(accounts, *other, settings) == mine)
        .map(|(_, kept)| host_of(kept))
        .collect();
    if clashing.is_empty() {
        return mine;
    }
    let ways: [fn(&str) -> String; 3] = [host_label, |host| host_name(host).to_string(), |host| host.to_string()];
    ways.iter()
        .map(|way| (way(&host), clashing.iter().map(|other| way(other)).collect::<Vec<_>>()))
        .find(|(label, others)| !others.contains(label))
        .map_or_else(|| host.clone(), |(label, _)| label)
}

/// The host's name alone, without its port and path ("127.0.0.1:8280/nc" is "127.0.0.1").
fn host_name(host: &str) -> &str {
    let host = host.split('/').next().unwrap_or(host);
    host.rsplit_once(':').filter(|(_, port)| port.chars().all(|digit| digit.is_ascii_digit())).map_or(host, |(host, _)| host)
}

fn candidate(accounts: &[Account], index: usize, settings: &HashMap<String, AccountSettings>) -> String {
    let Some(account) = accounts.get(index) else { return String::new() };
    let host = host_of(account);
    if accounts.iter().enumerate().any(|(other, kept)| other != index && host_of(kept) == host) {
        let name = if account.display_name.trim().is_empty() { &account.user_id } else { &account.display_name };
        return shorten(name.split_whitespace().next().unwrap_or(name));
    }
    let name_of = |kept: &Account| settings.get(&kept.key()).and_then(|own| own.server_name.clone()).filter(|name| !name.trim().is_empty() && name.trim() != STOCK_NAME);
    if let Some(name) = name_of(account) {
        let shared = accounts.iter().enumerate().any(|(other, kept)| other != index && host_of(kept) != host && name_of(kept).as_deref() == Some(name.as_str()));
        if !shared {
            return shorten(&name);
        }
    }
    // A host too long for a label, whose start another account's host shares ("ind-vox-nc-release-1" beside
    // "ind-vox-nc-1"), is cut where they differ: "release-1", not "ind-vox-nc-…".
    let label = host_label(&host);
    if label.chars().count() > LABEL_CHARS {
        let others: Vec<String> = accounts.iter().enumerate().filter(|(other, kept)| *other != index && host_of(kept) != host).map(|(_, kept)| host_label(&host_of(kept))).collect();
        if let Some(rest) = after_common_start(&label, &others) {
            return shorten(rest);
        }
    }
    shorten(&label)
}

/// What follows the start `name` shares with the longest match among `others`, cut at the last separator (`-`, `_`,
/// `.` or a space) within it; none where nothing is shared, or no separator is.
fn after_common_start<'a>(name: &'a str, others: &[String]) -> Option<&'a str> {
    let shared = others.iter().map(|other| name.chars().zip(other.chars()).take_while(|(mine, theirs)| mine == theirs).count()).max()?;
    let cut = name.char_indices().take(shared).filter(|(_, character)| matches!(character, '-' | '_' | '.' | ' ')).last()?.0;
    Some(&name[cut + 1..]).filter(|rest| !rest.is_empty())
}

/// The server's host and path, as the account's key has it, without the user.
fn host_of(account: &Account) -> String {
    account.server.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_lowercase()
}

/// The name in a host: its first part that says something ("cloud.example.com" and "nextcloud.example.com" are
/// "example"), without the port and the top-level domain, capitalised where it is a plain word; an IP address whole.
fn host_label(host: &str) -> String {
    let host = host_name(host);
    // An address's parts are not names: it is its own label.
    if host.parse::<std::net::IpAddr>().is_ok() || host.starts_with('[') {
        return host.to_string();
    }
    let mut parts: Vec<&str> = host.split('.').filter(|part| !part.is_empty()).collect();
    if parts.len() > 1 && !host.chars().all(|character| character.is_ascii_digit() || character == '.') {
        parts.pop();
    }
    const GENERIC: [&str; 7] = ["www", "cloud", "nextcloud", "nc", "talk", "files", "drive"];
    let part = parts.iter().find(|part| !GENERIC.contains(part)).or(parts.first()).copied().unwrap_or(host);
    if part.chars().all(|character| character.is_ascii_lowercase()) {
        let mut characters = part.chars();
        characters.next().map(|first| first.to_ascii_uppercase().to_string() + characters.as_str()).unwrap_or_default()
    } else {
        part.to_string()
    }
}

/// A name cut to [`LABEL_CHARS`]: its first words that fit, or the first word cut with "…".
pub fn shorten(name: &str) -> String {
    let name = name.trim();
    if name.chars().count() <= LABEL_CHARS {
        return name.to_string();
    }
    let mut fitted = String::new();
    for word in name.split_whitespace() {
        let next = if fitted.is_empty() { word.to_string() } else { format!("{fitted} {word}") };
        if next.chars().count() > LABEL_CHARS {
            break;
        }
        fitted = next;
    }
    if fitted.is_empty() {
        fitted = name.chars().take(LABEL_CHARS - 1).collect::<String>() + "…";
    }
    fitted
}

/// The row's time with the account's label before it, as the row shows it in the secondary colour ("Work · 12:57"),
/// and so a conversation's header line ("Work · 3 people"); the time or line alone for an empty label.
pub fn label_and_time(label: &str, time: &str) -> String {
    match (label.is_empty(), time.is_empty()) {
        (true, _) => time.to_string(),
        (false, true) => label.to_string(),
        // Translators: an account's label before a conversation row's time ("Work · 12:57") or its header's line
        // ("Work · 3 people"). {label} is the account's label, {time} the time or the line.
        (false, false) => fill(tr("{label} · {time}"), &[("label", &label), ("time", &time)]),
    }
}

/// The row's time with the account's label before it, as a screen reader says it in the row's label ("Work,
/// 12:57"); the time alone for an empty label.
pub fn spoken_time(label: &str, time: &str) -> String {
    match (label.is_empty(), time.is_empty()) {
        (true, _) => time.to_string(),
        (false, true) => label.to_string(),
        // Translators: what a screen reader says of a conversation row's time with the account's label before it,
        // with more than one account ("Work, 12:57"). {label} is the account's label, {time} the row's time.
        (false, false) => fill(tr("{label}, {time}"), &[("label", &label), ("time", &time)]),
    }
}

/// A notification's title with the account's label after it, where the platform's notifications have no subtitle
/// of their own (GNOME's): "Design review · Work"; the title alone for an empty label.
pub fn titled(title: &str, label: &str) -> String {
    if label.is_empty() {
        title.to_string()
    } else {
        // Translators: a notification's title with the account's label after it, with more than one account.
        // {title} is the title (a person's or a conversation's name), {label} the account's label ("Work").
        fill(tr("{title} · {label}"), &[("title", &title), ("label", &label)])
    }
}

/// The composer's placeholder: "Message Design review", or with a label "Message Design review as Work".
pub fn composer_placeholder(name: &str, label: &str) -> String {
    if label.is_empty() {
        // Translators: the placeholder of the field a message is typed in: {name} is the conversation's name
        fill(tr("Message {name}"), &[("name", &name)])
    } else {
        // Translators: the placeholder of the field a message is typed in, with more than one account: {name} is the
        // conversation's name, {label} the account's label ("Message Design review as Work").
        fill(tr("Message {name} as {label}"), &[("name", &name), ("label", &label)])
    }
}

/// What a screen reader says for a label where it stands alone (a header, the call window): "Work account".
pub fn spoken_label(label: &str) -> String {
    // Translators: what a screen reader says for an account's label shown alone. {label} is the label ("Work").
    fill(tr("{label} account"), &[("label", &label)])
}

/// The account the New Conversation sheet starts as: the filter's account where one is on, else the last one used
/// while it is still signed in (and a Focus filter's several accounts keep it), else the first (the first such).
pub fn starting_account(signed_in: &[AccountKey], filter: &crate::list_filter::Accounts, last_used: Option<&AccountKey>) -> Option<AccountKey> {
    if let crate::list_filter::Accounts::One(one) = filter {
        if signed_in.contains(one) {
            return Some(one.clone());
        }
    }
    let offered: Vec<&AccountKey> = signed_in.iter().filter(|key| filter.keeps(key)).collect();
    let offered = if offered.is_empty() { signed_in.iter().collect() } else { offered };
    last_used.filter(|last| offered.contains(last)).or_else(|| offered.first().copied()).cloned()
}

/// Accounts named together: "Work", "Work and Home", "Work, Home and Lab".
pub fn listed(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [first @ .., last] => {
            // Translators: names listed together ("Ann, Ben and Cat"): {names} is all but the last, set apart by
            // commas, and {last} the last.
            fill(tr("{names} and {last}"), &[("names", &first.join(", ")), ("last", last)])
        }
    }
}

/// A failure of something done on every account, for the accounts it failed on: "On Work: Cannot set your status:
/// the server cannot be reached." `accounts` is [`listed`].
pub fn failed_on(accounts: &str, failure: &str) -> String {
    // Translators: a failure of something done on every account (a status, a setting), for the accounts it failed
    // on: {accounts} is their labels ("Work and Home"), {failure} the failure's sentence.
    fill(tr("On {accounts}: {failure}"), &[("accounts", &accounts), ("failure", &failure)])
}

/// Said where a conversation is dragged, in Manual order, among another account's: each account keeps its own order
/// (docs/store.md, D18), so it stays where it was.
pub fn order_stays_in_account() -> &'static str {
    // Translators: a toast, where a conversation is dragged among another account's in the list's Manual order, which
    // leaves it where it was.
    tr("A conversation moves only among its own account's conversations")
}

/// Said where a message or a file is dragged onto another account's conversation: Talk forwards within one server, so
/// it is not taken.
pub fn forwarding_stays_in_account() -> &'static str {
    // Translators: a toast, where a message or a file is dragged onto a conversation of another of one's accounts,
    // which does not take it.
    tr("Messages are forwarded within one account: drop it on a conversation of the same account")
}

/// The sheet's "As" choice: "As: Work"; the account's name where its label is empty.
pub fn as_account(label: &str, name: &str) -> String {
    let shown = if label.is_empty() { name } else { label };
    // Translators: the choice of account a new conversation is started as. {label} is the account's label ("Work").
    fill(tr("As: {label}"), &[("label", &shown)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accounts_are_listed_together() {
        let names = |list: &[&str]| listed(&list.iter().map(|name| name.to_string()).collect::<Vec<_>>());
        assert_eq!((names(&[]).as_str(), names(&["Work"]).as_str()), ("", "Work"));
        assert_eq!(names(&["Work", "Home"]), "Work and Home");
        assert_eq!(names(&["Work", "Home", "Lab"]), "Work, Home and Lab");
        assert_eq!(failed_on("Work", "Cannot set your status."), "On Work: Cannot set your status.");
    }
    use crate::list_filter::Accounts;

    fn account(server: &str, user: &str, name: &str) -> Account {
        Account { server: server.into(), login_name: user.into(), user_id: user.into(), display_name: name.into(), ..Default::default() }
    }

    #[test]
    fn one_account_shows_no_label_whatever_was_chosen() {
        let work = account("https://cloud.acme.example/", "ann", "Ann Smith");
        let settings = HashMap::from([(work.key(), AccountSettings { label: Some("Work".into()), colour: Some("blue".into()), ..Default::default() })]);
        let labels = labels(std::slice::from_ref(&work), &settings);
        assert_eq!(labels.of(&AccountKey::of(&work)), AccountLabel::default());
        assert!(!labels.any());
    }

    #[test]
    fn two_servers_are_labelled_by_their_names_or_hosts() {
        let work = account("https://cloud.acme.example/", "ann", "Ann Smith");
        let home = account("https://nextcloud.smith-family.example/", "ann", "Ann");
        let accounts = [work.clone(), home.clone()];
        // No names known: the hosts, without what every server is called.
        let labels_now = labels(&accounts, &HashMap::new());
        assert_eq!(labels_now.text(&AccountKey::of(&work)), "Acme");
        assert_eq!(labels_now.text(&AccountKey::of(&home)), "smith-family");
        // The theming's name, shortened; Nextcloud's stock name says nothing.
        let settings = HashMap::from([
            (work.key(), AccountSettings { server_name: Some("Acme Corporation Cloud".into()), ..Default::default() }),
            (home.key(), AccountSettings { server_name: Some("Nextcloud".into()), ..Default::default() }),
        ]);
        let named = labels(&accounts, &settings);
        assert_eq!(named.text(&AccountKey::of(&work)), "Acme");
        assert_eq!(named.text(&AccountKey::of(&home)), "smith-family");
        // Two servers with one name: the hosts tell them apart.
        let same = HashMap::from([
            (work.key(), AccountSettings { server_name: Some("Cloud".into()), ..Default::default() }),
            (home.key(), AccountSettings { server_name: Some("Cloud".into()), ..Default::default() }),
        ]);
        assert_eq!(labels(&accounts, &same).text(&AccountKey::of(&work)), "Acme");
    }

    #[test]
    fn a_long_host_is_cut_where_it_differs_from_another() {
        let first = account("http://ind-vox-nc-1.incus:8280/", "ann", "Ann");
        let release = account("http://ind-vox-nc-release-1.incus:8380/", "ann", "Ann");
        let accounts = [first.clone(), release.clone()];
        let labels_now = labels(&accounts, &HashMap::new());
        assert_eq!(labels_now.text(&AccountKey::of(&first)), "ind-vox-nc-1");
        assert_eq!(labels_now.text(&AccountKey::of(&release)), "release-1");
        // Alone, or beside a host it shares nothing with, a long host is cut at its end.
        let other = account("https://example.org/", "ann", "Ann");
        assert_eq!(labels(&[release.clone(), other], &HashMap::new()).text(&AccountKey::of(&release)), "ind-vox-nc-…");
    }

    #[test]
    fn two_accounts_on_one_server_are_labelled_by_their_users() {
        let ann = account("http://ind-vox-nc-1.incus:8280/", "sb-ann", "Ann Lab");
        let ben = account("http://ind-vox-nc-1.incus:8280/", "sb-ben", "");
        let other = account("http://ind-vox-nc-old-1.incus:8280/", "sb-dan", "Dan");
        let labels = labels(&[ann.clone(), ben.clone(), other.clone()], &HashMap::new());
        assert_eq!(labels.text(&AccountKey::of(&ann)), "Ann");
        assert_eq!(labels.text(&AccountKey::of(&ben)), "sb-ben");
        assert_eq!(labels.text(&AccountKey::of(&other)), "old-1");
        // Two long hosts sharing their start are cut where they differ.
        let release = account("http://ind-vox-nc-release-1.incus:8280/", "sb-eve", "Eve");
        let both = super::labels(&[other.clone(), release.clone()], &HashMap::new());
        assert_eq!(both.text(&AccountKey::of(&other)), "old-1");
        assert_eq!(both.text(&AccountKey::of(&release)), "release-1");
        // Two hosts cut alike, with no separator where they differ, keep their whole names.
        let first = account("https://abcdefghijklmnop.example/", "ann", "Ann");
        let second = account("https://abcdefghijklmnoq.example/", "ann", "Ann");
        let alike = super::labels(&[first.clone(), second.clone()], &HashMap::new());
        assert_eq!(alike.text(&AccountKey::of(&first)), "Abcdefghijklmnop");
        assert_eq!(alike.text(&AccountKey::of(&second)), "Abcdefghijklmnoq");
    }

    #[test]
    fn servers_whose_labels_clash_are_told_apart_by_their_hosts() {
        // One address, two ports: the host with its port.
        let first = account("http://127.0.0.1:8280/", "ann", "Ann");
        let second = account("http://127.0.0.1:8380/", "ann", "Ann");
        let ports = labels(&[first.clone(), second.clone()], &HashMap::new());
        assert_eq!(ports.text(&AccountKey::of(&first)), "127.0.0.1:8280");
        assert_eq!(ports.text(&AccountKey::of(&second)), "127.0.0.1:8380");
        // Two addresses on one network: each address.
        let ten = account("http://192.168.1.10/", "ann", "Ann");
        let eleven = account("http://192.168.1.11/", "ann", "Ann");
        let network = labels(&[ten.clone(), eleven.clone()], &HashMap::new());
        assert_eq!(network.text(&AccountKey::of(&ten)), "192.168.1.10");
        assert_eq!(network.text(&AccountKey::of(&eleven)), "192.168.1.11");
        // One name on two domains: the hosts' whole names.
        let cloud = account("https://cloud.acme.com/", "ann", "Ann");
        let files = account("https://files.acme.org/", "ann", "Ann");
        let domains = labels(&[cloud.clone(), files.clone()], &HashMap::new());
        assert_eq!(domains.text(&AccountKey::of(&cloud)), "cloud.acme.com");
        assert_eq!(domains.text(&AccountKey::of(&files)), "files.acme.org");
        // A third account that clashes with neither keeps its short label.
        let home = account("https://home.example/", "ann", "Ann");
        let three = labels(&[cloud.clone(), files.clone(), home.clone()], &HashMap::new());
        assert_eq!(three.text(&AccountKey::of(&home)), "Home");
        assert_eq!(three.text(&AccountKey::of(&cloud)), "cloud.acme.com");
    }

    #[test]
    fn a_chosen_label_wins_and_may_be_empty_and_a_colour_needs_text() {
        let work = account("https://cloud.acme.example/", "ann", "Ann");
        let home = account("https://home.example/", "ann", "Ann");
        let settings = HashMap::from([
            (work.key(), AccountSettings { label: Some("".into()), colour: Some("red".into()), ..Default::default() }),
            (home.key(), AccountSettings { label: Some(" Private ".into()), colour: Some("green".into()), ..Default::default() }),
        ]);
        let labels = labels(&[work.clone(), home.clone()], &settings);
        assert_eq!(labels.of(&AccountKey::of(&work)), AccountLabel::default());
        assert_eq!(labels.of(&AccountKey::of(&home)), AccountLabel { text: "Private".into(), colour: Some(LabelColour::Green) });
        assert!(labels.any());
    }

    #[test]
    fn names_are_cut_at_words() {
        assert_eq!(shorten("Acme"), "Acme");
        assert_eq!(shorten("Acme Corporation Cloud"), "Acme");
        assert_eq!(shorten("Big Co Cloud Services"), "Big Co Cloud");
        assert_eq!(shorten("Supercalifragilistic"), "Supercalifr…");
        assert_eq!(host_label("cloud.example.com"), "Example");
        assert_eq!(host_label("192.168.1.5:8443"), "192.168.1.5");
        assert_eq!(host_label("[::1]:8443"), "[::1]");
        assert_eq!(host_label("localhost:8080"), "Localhost");
    }

    #[test]
    fn the_colour_offered_is_one_no_other_account_has() {
        assert_eq!(LabelColour::offered(&[]), LabelColour::Blue);
        assert_eq!(LabelColour::offered(&[LabelColour::Blue, LabelColour::Orange]), LabelColour::Green);
        assert_eq!(LabelColour::offered(&[LabelColour::Blue]), LabelColour::Orange);
        let all: Vec<LabelColour> = LabelColour::all().collect();
        assert_eq!(LabelColour::offered(&all), LabelColour::Blue);
        for colour in LabelColour::all() {
            assert_eq!(LabelColour::parse(colour.key()), Some(colour));
            assert_ne!(colour.adwaita(false), colour.adwaita(true));
        }
    }

    #[test]
    fn a_lasting_status_reads_back_and_online_is_not_one() {
        let mut settings = AccountSettings::default();
        settings.set_status_override(Some(StatusType::Away));
        assert_eq!(settings.status.as_deref(), Some("away"));
        assert_eq!(settings.status_override(), Some(StatusType::Away));
        settings.set_status_override(Some(StatusType::Online));
        assert_eq!(settings.status_override(), None);
        assert!(settings.is_empty());
        let kept: AccountSettings = serde_json::from_str(r#"{"status":"dnd","label":"Work"}"#).unwrap();
        assert_eq!(kept.status_override(), Some(StatusType::Dnd));
    }

    #[test]
    fn the_row_and_the_composer_say_the_label() {
        assert_eq!(label_and_time("Work", "12:57"), "Work · 12:57");
        assert_eq!(label_and_time("", "12:57"), "12:57");
        assert_eq!(composer_placeholder("Design review", "Work"), "Message Design review as Work");
        assert_eq!(composer_placeholder("Design review", ""), "Message Design review");
        assert_eq!(as_account("", "Ann"), "As: Ann");
    }

    #[test]
    fn a_new_conversation_starts_as_the_filters_account_else_the_last_used() {
        let work = AccountKey::from_kept("ann@work.example");
        let home = AccountKey::from_kept("ann@home.example");
        let signed_in = [work.clone(), home.clone()];
        assert_eq!(starting_account(&signed_in, &Accounts::One(home.clone()), Some(&work)), Some(home.clone()));
        assert_eq!(starting_account(&signed_in, &Accounts::All, Some(&home)), Some(home.clone()));
        let gone = AccountKey::from_kept("ann@gone.example");
        assert_eq!(starting_account(&signed_in, &Accounts::One(gone.clone()), Some(&gone)), Some(work.clone()));
        assert_eq!(starting_account(&[], &Accounts::All, None), None);
        // A Focus filter's several accounts: the last used among them, else the first of them.
        let school = AccountKey::from_kept("ann@school.example");
        let three = [work.clone(), home.clone(), school.clone()];
        let focus = Accounts::Several(vec![home.clone(), school.clone()]);
        assert_eq!(starting_account(&three, &focus, Some(&school)), Some(school.clone()));
        assert_eq!(starting_account(&three, &focus, Some(&work)), Some(home.clone()));
    }
}
