//! One conversation seen from two of one's accounts (docs/store.md, 9, "Federated pairs"): a federated
//! conversation one's other account takes part in too, from its own server. Talk gives each account a copy of its
//! own, with its own token; the copies are one conversation, and the list shows one row for them.
//!
//! **What pairs the copies** (the federation probe, docs/store.md 9): a federated copy (a proxy's) carries its host's
//! base URL (`remoteServer`, with its scheme) and its token there (`remoteToken`); the host's own copy has neither.
//! So each copy has an origin ([`Origin`]): the host's server, without its scheme, and the conversation's token there.
//! A host's copy's origin is its own account's server and its own token. Copies of one origin on two or more of
//! one's accounts are a pair ([`Pair`]): one conversation, also where none of one's accounts is its host (two
//! accounts invited to a third server's conversation). Message ids are the host's on every copy.
//!
//! **Which copy shows** ([`Pair::shown`]): the one the person chose (kept by the platform in `settings.json`,
//! `pairs`, by the origin's id; D44), else the host's, else the first account's in the order they signed in; and where
//! the accounts kept (the list's filter, a Focus) leave the chosen one out, the first copy they keep. The others are
//! quiet ([`Pairs::quiet`]): no row, no unread count and no ring, and their account keeps them fresh as any other
//! conversation, for sending as that account once chosen. A message alerts once, from whichever copy's server tells
//! it first (`AppStore::first_alert`), and its notification opens the shown copy (`AppStore::opens`).

use super::keys::{AccountKey, ConversationKey};
use crate::conversations::ConversationList;
use std::collections::{HashMap, HashSet};
use talk_api::conversations::Conversation;

/// Where a conversation lives: its host's server (without its scheme or a trailing slash, lower case) and its token
/// there.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Origin {
    pub server: String,
    pub token: String,
}

impl Origin {
    /// The origin of `conversation` as account `account` lists it.
    pub fn of(account: &AccountKey, conversation: &Conversation) -> Self {
        match (conversation.remote_server.as_deref().filter(|server| !server.is_empty()), conversation.remote_token.as_deref().filter(|token| !token.is_empty())) {
            (Some(server), Some(token)) => Self { server: server_part(server), token: token.to_string() },
            _ => Self { server: server_of(account), token: conversation.token.clone() },
        }
    }

    /// The origin as one string, as the platform keeps the person's choice by it: the token, a space, the server.
    pub fn id(&self) -> String {
        format!("{} {}", self.token, self.server)
    }
}

/// A server's URL or an account's server as a comparable text: without its scheme and trailing slash, lower case.
pub fn server_part(url: &str) -> String {
    let url = url.trim().to_ascii_lowercase();
    url.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string()
}

/// The server in an account's key (`user@host/path`): what follows its last `@`, as a user id may hold one.
pub fn server_of(account: &AccountKey) -> String {
    let key = account.as_str();
    server_part(key.rsplit_once('@').map_or(key, |(_, server)| server))
}

/// One conversation on two or more of one's accounts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub origin: Origin,
    /// Its copies: the host's first where one of one's accounts is its host, then in the order the accounts signed in.
    pub copies: Vec<ConversationKey>,
    /// The copy the person chose, where they chose one that is still there.
    pub chosen: Option<ConversationKey>,
}

impl Pair {
    /// The copy that shows, of the accounts `kept` keeps: the chosen one, else the first (the host's where there is
    /// one). None where `kept` keeps none of them.
    pub fn shown(&self, kept: impl Fn(&AccountKey) -> bool) -> Option<&ConversationKey> {
        self.chosen.as_ref().filter(|chosen| kept(&chosen.account)).or_else(|| self.copies.iter().find(|copy| kept(&copy.account)))
    }

    /// The copy that shows with every account kept: the one the person reads and sends as.
    pub fn chosen_or_first(&self) -> &ConversationKey {
        self.chosen.as_ref().unwrap_or(&self.copies[0])
    }
}

/// Every pair among one's accounts' lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pairs {
    pairs: Vec<Pair>,
    /// Each copy's place in `pairs`.
    by_copy: HashMap<ConversationKey, usize>,
}

impl Pairs {
    /// The pairs in `lists` (each account's, in the order they signed in), with the person's choices (`chosen`: by
    /// [`Origin::id`], the account whose copy shows).
    pub fn of(lists: &[(AccountKey, &ConversationList)], chosen: &HashMap<String, AccountKey>) -> Self {
        if lists.len() < 2 {
            return Self::default();
        }
        let mut by_origin: HashMap<Origin, Vec<(bool, usize, ConversationKey)>> = HashMap::new();
        for (place, (account, list)) in lists.iter().enumerate() {
            for conversation in list.all() {
                let origin = Origin::of(account, conversation);
                let host = conversation.remote_server.as_deref().is_none_or(str::is_empty);
                by_origin.entry(origin).or_default().push((host, place, account.conversation(&conversation.token)));
            }
        }
        let mut pairs: Vec<Pair> = by_origin
            .into_iter()
            .filter(|(_, copies)| copies.iter().map(|(_, place, _)| place).collect::<HashSet<_>>().len() > 1)
            .map(|(origin, mut copies)| {
                // The host's first, then the accounts' order.
                copies.sort_by_key(|(host, place, _)| (!host, *place));
                let copies: Vec<ConversationKey> = copies.into_iter().map(|(_, _, key)| key).collect();
                let chosen = chosen.get(&origin.id()).and_then(|account| copies.iter().find(|copy| &copy.account == account).cloned());
                Pair { origin, copies, chosen }
            })
            .collect();
        pairs.sort_by(|left, right| left.origin.cmp(&right.origin));
        let by_copy = pairs.iter().enumerate().flat_map(|(place, pair)| pair.copies.iter().map(move |copy| (copy.clone(), place))).collect();
        Self { pairs, by_copy }
    }

    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &Pair> {
        self.pairs.iter()
    }

    /// The pair conversation `key` is a copy of.
    pub fn of_copy(&self, key: &ConversationKey) -> Option<&Pair> {
        self.by_copy.get(key).map(|place| &self.pairs[*place])
    }

    /// The other copies of conversation `key`'s pair; none where it is in none.
    pub fn others(&self, key: &ConversationKey) -> Vec<ConversationKey> {
        self.of_copy(key).map(|pair| pair.copies.iter().filter(|copy| *copy != key).cloned().collect()).unwrap_or_default()
    }

    /// The copy of conversation `key`'s pair that shows with the accounts `kept` keeps: `key` itself where it is in
    /// no pair.
    pub fn shown(&self, key: &ConversationKey, kept: impl Fn(&AccountKey) -> bool) -> ConversationKey {
        self.of_copy(key).and_then(|pair| pair.shown(kept)).unwrap_or(key).clone()
    }

    /// The copies that do not show with the accounts `kept` keeps: no row, no count, no alert. Copies on accounts it
    /// does not keep are not shown anyway, and are left out.
    pub fn quiet(&self, kept: impl Fn(&AccountKey) -> bool) -> HashSet<ConversationKey> {
        let mut quiet = HashSet::new();
        for pair in &self.pairs {
            let Some(shown) = pair.shown(&kept) else { continue };
            quiet.extend(pair.copies.iter().filter(|copy| *copy != shown && kept(&copy.account)).cloned());
        }
        quiet
    }

    /// The copies that show sensitive because another copy of their pair is sensitive by its own flag (`own`): a
    /// pair is sensitive where any copy is, so a quiet copy never tells an agent, a banner or the search what its
    /// shown copy hides, and choosing the other copy keeps it hidden.
    pub fn sensitive_by_pair(&self, own: impl Fn(&ConversationKey) -> bool) -> HashSet<ConversationKey> {
        let mut marked = HashSet::new();
        for pair in &self.pairs {
            let flags: Vec<bool> = pair.copies.iter().map(&own).collect();
            if flags.iter().any(|sensitive| *sensitive) {
                marked.extend(pair.copies.iter().zip(flags).filter(|(_, sensitive)| !sensitive).map(|(copy, _)| copy.clone()));
            }
        }
        marked
    }

    /// [`Pairs::quiet`] of account `account` alone, by token.
    pub fn quiet_tokens(&self, account: &AccountKey, kept: impl Fn(&AccountKey) -> bool) -> HashSet<String> {
        self.quiet(kept).into_iter().filter(|key| &key.account == account).map(|key| key.token).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::conversations::ConversationList as Fetched;

    fn conversation(token: &str, remote: Option<(&str, &str)>) -> Conversation {
        let mut value = serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3, "lastActivity": 1
        });
        if let Some((server, remote_token)) = remote {
            value["remoteServer"] = server.into();
            value["remoteToken"] = remote_token.into();
        } else {
            value["remoteServer"] = serde_json::Value::Null;
            value["remoteToken"] = serde_json::Value::Null;
        }
        serde_json::from_value(value).unwrap()
    }

    fn list(conversations: Vec<Conversation>) -> ConversationList {
        let mut list = ConversationList::default();
        list.apply(Fetched { conversations, talk_hash: None, modified_before: Some(1) }, None, 0);
        list
    }

    fn work() -> AccountKey {
        AccountKey::from_kept("sb-ann@ind-vox-nc-1.incus:8280")
    }

    fn home() -> AccountKey {
        AccountKey::from_kept("sb-ann@ind-vox-nc-release-1.incus:8380")
    }

    #[test]
    fn a_federated_copy_pairs_with_its_hosts_copy_by_the_remote_server_and_token() {
        // As the lab's two servers list one conversation hosted on the first (the probe's fields).
        let at_work = list(vec![conversation("jougsmda", None), conversation("alone", None)]);
        let at_home = list(vec![conversation("6hmmsh99", Some(("http://ind-vox-nc-1.incus:8280", "jougsmda"))), conversation("other", Some(("https://elsewhere.example.com/", "x1")))]);
        let pairs = Pairs::of(&[(home(), &at_home), (work(), &at_work)], &HashMap::new());
        let host = work().conversation("jougsmda");
        let proxy = home().conversation("6hmmsh99");
        assert_eq!(pairs.iter().count(), 1, "a conversation on one account alone is no pair");
        let pair = pairs.of_copy(&proxy).unwrap();
        assert_eq!(pair.copies, vec![host.clone(), proxy.clone()], "the host's copy first, whatever the accounts' order");
        assert_eq!(pair.origin.id(), "jougsmda ind-vox-nc-1.incus:8280");
        assert_eq!(pairs.others(&host), vec![proxy.clone()]);
        assert!(pairs.of_copy(&work().conversation("alone")).is_none());
        // Every account kept: the host's shows, the proxy's is quiet.
        assert_eq!(pairs.shown(&proxy, |_| true), host);
        assert_eq!(pairs.quiet(|_| true), HashSet::from([proxy.clone()]));
        assert_eq!(pairs.quiet_tokens(&home(), |_| true), HashSet::from(["6hmmsh99".to_string()]));
        // A filter or a Focus keeping one account: its own copy shows, nothing is quiet.
        let only_home = |account: &AccountKey| *account == home();
        assert_eq!(pairs.shown(&host, only_home), proxy);
        assert!(pairs.quiet(only_home).is_empty());
    }

    #[test]
    fn the_persons_choice_shows_while_its_account_is_kept() {
        let at_work = list(vec![conversation("jougsmda", None)]);
        let at_home = list(vec![conversation("6hmmsh99", Some(("http://IND-VOX-NC-1.incus:8280/", "jougsmda")))]);
        let chosen = HashMap::from([("jougsmda ind-vox-nc-1.incus:8280".to_string(), home())]);
        let pairs = Pairs::of(&[(work(), &at_work), (home(), &at_home)], &chosen);
        let host = work().conversation("jougsmda");
        let proxy = home().conversation("6hmmsh99");
        assert_eq!(pairs.of_copy(&host).unwrap().chosen.as_ref(), Some(&proxy), "the scheme, the slash and the case do not matter");
        assert_eq!(pairs.shown(&host, |_| true), proxy);
        assert_eq!(pairs.quiet(|_| true), HashSet::from([host.clone()]));
        // The chosen account filtered out: the copy kept shows.
        assert_eq!(pairs.shown(&proxy, |account| *account == work()), host);
        // A choice of an account with no copy is no choice.
        let stale = HashMap::from([("jougsmda ind-vox-nc-1.incus:8280".to_string(), AccountKey::from_kept("gone@example.com"))]);
        assert_eq!(Pairs::of(&[(work(), &at_work), (home(), &at_home)], &stale).shown(&proxy, |_| true), host);
    }

    #[test]
    fn two_proxies_of_a_third_servers_conversation_are_a_pair_and_one_account_is_none() {
        let third = Some(("https://partner.example.org", "abc"));
        let at_work = list(vec![conversation("w1", third)]);
        let at_home = list(vec![conversation("h1", third)]);
        let pairs = Pairs::of(&[(work(), &at_work), (home(), &at_home)], &HashMap::new());
        assert_eq!(pairs.shown(&home().conversation("h1"), |_| true), work().conversation("w1"), "no host among them: the first account's");
        assert!(Pairs::of(&[(work(), &at_work)], &HashMap::new()).is_empty());
        // One account listing a token twice is not a pair with itself.
        let twice = list(vec![conversation("w1", third), conversation("w2", third)]);
        assert!(Pairs::of(&[(work(), &twice), (home(), &list(Vec::new()))], &HashMap::new()).is_empty());
    }

    #[test]
    fn a_pair_is_sensitive_where_any_copy_is() {
        let at_work = list(vec![conversation("jougsmda", None), conversation("alone", None)]);
        let at_home = list(vec![conversation("6hmmsh99", Some(("http://ind-vox-nc-1.incus:8280", "jougsmda")))]);
        let pairs = Pairs::of(&[(work(), &at_work), (home(), &at_home)], &HashMap::new());
        let (host, proxy) = (work().conversation("jougsmda"), home().conversation("6hmmsh99"));
        assert!(pairs.sensitive_by_pair(|_| false).is_empty());
        // Marked on the quiet copy alone (before the pair was one, or elsewhere): the shown copy shows it too.
        assert_eq!(pairs.sensitive_by_pair(|copy| *copy == proxy), HashSet::from([host.clone()]));
        assert_eq!(pairs.sensitive_by_pair(|copy| *copy == host), HashSet::from([proxy.clone()]));
        // Both marked: nothing more to mark; a conversation in no pair is its own.
        assert!(pairs.sensitive_by_pair(|copy| *copy != work().conversation("alone")).is_empty());
        assert!(!pairs.sensitive_by_pair(|copy| *copy == proxy).contains(&work().conversation("alone")));
    }

    #[test]
    fn an_accounts_server_comes_from_its_key() {
        assert_eq!(server_of(&AccountKey::from_kept("ann@example.com@cloud.example.com/nc")), "cloud.example.com/nc");
        assert_eq!(server_part("HTTPS://Cloud.Example.com/nc/"), "cloud.example.com/nc");
    }
}
