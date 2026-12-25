//! What the store's entities are known by. Every key carries its account, with one account signed in as with
//! several (docs/store.md, 2.2): a conversation's token is unique on its server, not across servers.

use crate::account::Account;
use std::fmt;

/// An account: its user id at its server, as [`Account::key`] makes it (`ann@cloud.example.com/nextcloud`).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountKey(String);

impl AccountKey {
    pub fn of(account: &Account) -> Self {
        Self(account.key())
    }

    /// A key kept as text ([`AccountKey::as_str`]), read back.
    pub fn from_kept(kept: impl Into<String>) -> Self {
        Self(kept.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// One of this account's conversations.
    pub fn conversation(&self, token: impl Into<String>) -> ConversationKey {
        ConversationKey { account: self.clone(), token: token.into() }
    }
}

impl fmt::Display for AccountKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// A conversation, by its account and its token.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ConversationKey {
    pub account: AccountKey,
    pub token: String,
}

/// A message, by its conversation and the server's id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MessageKey {
    pub conversation: ConversationKey,
    pub id: i64,
}

/// A thread, by its conversation and its first message's id.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ThreadKey {
    pub conversation: ConversationKey,
    pub root: i64,
}

/// A ring: one per call, by its conversation and the call's start (seconds since the epoch), so a new call in the
/// same conversation rings anew.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RingKey {
    pub conversation: ConversationKey,
    pub call_start: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_token_on_two_servers_is_two_conversations() {
        let account = |server: &str| Account {
            server: server.into(),
            login_name: "ann".into(),
            user_id: "ann".into(),
            display_name: "Ann".into(),
            trusted_certificates: Vec::new(),
        };
        let work = AccountKey::of(&account("https://work.example.com/"));
        let home = AccountKey::of(&account("https://home.example.org/nextcloud"));
        assert_eq!(work.as_str(), "ann@work.example.com");
        assert_eq!(home.to_string(), "ann@home.example.org/nextcloud");
        assert_ne!(work.conversation("abc"), home.conversation("abc"));
        assert_eq!(AccountKey::from_kept(work.as_str()), work);
    }
}
