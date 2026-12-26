//! Go To, Vox's palette (docs/palette.md): Vox's sources and words over the generic engine, `quickpick`, for every
//! platform. The engine folds, matches, ranks and learns; this module says what Vox's entries are, how their ids are
//! made, and what a row shows beside its title.
//!
//! - [`commands`]: the command table both apps read: titles, aliases, keys per platform, when each applies.
//! - [`sources`]: conversations and people, one row per person, with why a row matched.
//! - [`messages`]: message mode's results, the loaded messages first and the server's below.
//! - [`calls`]: the call rows below the best match.
//! - [`system`]: the desktop's search (GNOME Shell's search provider, KRunner) over the same places and ranking.
//!
//! **Ids** carry the account, so a Sign Out can drop the places of the account that left while the rest of what was
//! learned stays (the store is per device: the maintainer's decision): `conv:<account>:<token>` for a conversation,
//! `person:<account>:<user id>` for someone without a one-to-one, `call:<account>:<token>` and
//! `video:<account>:<token>` for the call rows below the best match ([`calls`]). Commands and settings are the same for
//! every account: `cmd:<name>` and `set:<name>`. An account key holds a colon where its server has a port, and a federated
//! user id may too, so the parts are escaped (`%` as `%25`, `:` as `%3A`).

pub mod calls;
pub mod commands;
pub mod messages;
pub mod sources;
pub mod system;

pub use quickpick;

use std::path::{Path, PathBuf};

/// What a screen reader hears after a row that opens a list in place, as the "›" at its end shows it ("Search
/// Messages Here, Command, opens a list").
pub fn opens_a_list() -> &'static str {
    // Translators: what a screen reader hears at the end of a row of Go To that opens another list in its place,
    // shown with "›" at the row's end.
    crate::i18n::tr("opens a list")
}

/// The kind of a call row in a word, shown dim beside it ("Call Anna Berg · Call").
pub fn call_kind() -> &'static str {
    // Translators: the kind of a row in Go To, shown beside it: a row that starts or joins a call.
    crate::i18n::tr_in("kind", "Call")
}

/// Conversations with Anna's note, when it shows none: none seen with her (`typed` false), or none of hers matching
/// what is typed.
pub fn none_with(name: &str, typed: bool) -> String {
    if typed {
        return no_conversations_found().to_string();
    }
    // Translators: Go To's Conversations with Anna when none is found among the conversations whose members the app
    // has seen or asked for. {name} is the person's.
    crate::i18n::fill(crate::i18n::tr("No conversations with {name} seen yet"), &[("name", &name)])
}

/// The note of Go To's list, over "Search messages for", when nothing matches what is typed.
pub fn no_conversations_found() -> &'static str {
    // Translators: Go To's list, over "Search messages for", when nothing matches what is typed.
    crate::i18n::tr("No Conversations Found")
}

/// The store's file, in the app's data folder beside the accounts' files, not in one of them.
pub const STORE_FILE: &str = "quickpick.json";

/// Where the store is kept, under the platform's data folder.
pub fn store_path(data: &Path) -> PathBuf {
    data.join(STORE_FILE)
}

fn escape(part: &str) -> String {
    part.replace('%', "%25").replace(':', "%3A")
}

fn unescape(part: &str) -> String {
    part.replace("%3A", ":").replace("%25", "%")
}

/// A conversation's id.
pub fn conversation_id(account: &str, token: &str) -> String {
    format!("conv:{}:{}", escape(account), escape(token))
}

/// The id of someone with no one-to-one.
pub fn person_id(account: &str, user: &str) -> String {
    format!("person:{}:{}", escape(account), escape(user))
}

/// A call row's id: Call (or Join Call) in a conversation, or the same with video.
pub fn call_id(account: &str, token: &str, video: bool) -> String {
    format!("{}:{}:{}", if video { "video" } else { "call" }, escape(account), escape(token))
}

/// A setting's id: its key in the settings catalog (`settings_rows::SettingId::key`).
pub fn setting_id(key: &str) -> String {
    format!("set:{key}")
}

/// What an id names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Conversation { account: String, token: String },
    Person { account: String, user: String },
    /// A call row: the conversation's call, started or joined, with video or without.
    Call { account: String, token: String, video: bool },
    Command(String),
    Setting(String),
}

impl Target {
    pub fn parse(id: &str) -> Option<Self> {
        let (kind, rest) = id.split_once(':')?;
        let split = |rest: &str| rest.split_once(':').map(|(account, item)| (unescape(account), unescape(item)));
        match kind {
            "conv" => split(rest).map(|(account, token)| Target::Conversation { account, token }),
            "person" => split(rest).map(|(account, user)| Target::Person { account, user }),
            "call" | "video" => split(rest).map(|(account, token)| Target::Call { account, token, video: kind == "video" }),
            "cmd" => Some(Target::Command(rest.to_string())),
            "set" => Some(Target::Setting(rest.to_string())),
            _ => None,
        }
    }
}

/// Whether `id` is one of `account`'s places, which go when it signs out.
pub fn belongs_to(id: &str, account: &str) -> bool {
    matches!(Target::parse(id), Some(Target::Conversation { account: owner, .. } | Target::Person { account: owner, .. } | Target::Call { account: owner, .. }) if owner == account)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_name_what_they_are_and_whose() {
        assert_eq!(Target::parse(&conversation_id("bob@cloud", "abc")), Some(Target::Conversation { account: "bob@cloud".into(), token: "abc".into() }));
        assert_eq!(Target::parse(&person_id("bob@cloud:8443", "anna@other:8080")), Some(Target::Person { account: "bob@cloud:8443".into(), user: "anna@other:8080".into() }));
        assert_eq!(Target::parse(&conversation_id("bob@cloud:8443/nc", "x")), Some(Target::Conversation { account: "bob@cloud:8443/nc".into(), token: "x".into() }));
        assert_eq!(Target::parse(&person_id("a%3Ab", "c")), Some(Target::Person { account: "a%3Ab".into(), user: "c".into() }));
        assert_eq!(Target::parse(&call_id("bob@cloud:8443", "abc", true)), Some(Target::Call { account: "bob@cloud:8443".into(), token: "abc".into(), video: true }));
        assert_eq!(Target::parse(&call_id("bob@cloud", "abc", false)), Some(Target::Call { account: "bob@cloud".into(), token: "abc".into(), video: false }));
        assert!(belongs_to(&call_id("bob@cloud", "abc", false), "bob@cloud"));
        assert_eq!(Target::parse("cmd:delete-conversation"), Some(Target::Command("delete-conversation".into())));
        assert_eq!(Target::parse("set:start-at-login"), Some(Target::Setting("start-at-login".into())));
        assert_eq!(Target::parse("nonsense"), None);
        assert!(belongs_to(&conversation_id("bob@cloud", "abc"), "bob@cloud"));
        assert!(!belongs_to(&conversation_id("bob@cloud", "abc"), "eve@cloud"));
        assert!(!belongs_to("cmd:call", "bob@cloud"));
    }
}
