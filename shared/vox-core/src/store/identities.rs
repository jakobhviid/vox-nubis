//! Whose message is one's own, across every account signed in (docs/store.md, 9, "Identities across accounts"): the
//! one place that answers it. Each account is one actor on its own server (`users`, its user id) and, where one of
//! one's other accounts is in a federated conversation there, that account appears as a federated actor
//! (`federated_users`, its cloud id: the user id at the server, `ann@cloud.example.com/nextcloud`, which is what
//! [`crate::account::Account::key`] makes).
//!
//! [`Identities`] is the app's set, kept by the app's store as accounts sign in and out. [`Own`] is what an
//! account's views ask: [`Own::is_mine`], a message of one's own on any account (drawn on the trailing side, never
//! counted unread, never an arrival), and [`Own::is_account`], this account's own (what it may edit or delete as
//! itself, its reactions). With one account they agree, but for a federated actor of one's other account.

use super::keys::AccountKey;
use talk_api::chat::{ActorType, Message};

/// One of one's actors: a user on a server.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Actor {
    /// The user id on the account's own server.
    pub user_id: String,
    /// The cloud id under which the account appears on other servers (`user@host/path`).
    pub cloud_id: String,
}

impl Actor {
    /// The account `key` (its cloud id) with its user id.
    pub fn of(key: &AccountKey, user_id: &str) -> Self {
        Self { user_id: user_id.to_string(), cloud_id: key.as_str().to_string() }
    }
}

/// Every account's actor, by its key: the app's set of identities.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identities {
    accounts: Vec<(AccountKey, Actor)>,
}

impl Identities {
    /// An account signed in (or its user id learned): kept, in place of what was kept for its key.
    pub fn signed_in(&mut self, key: &AccountKey, user_id: &str) {
        let actor = Actor::of(key, user_id);
        match self.accounts.iter_mut().find(|(kept, _)| kept == key) {
            Some((_, kept)) => *kept = actor,
            None => self.accounts.push((key.clone(), actor)),
        }
    }

    /// An account signed out: none of its actors are one's own any more.
    pub fn signed_out(&mut self, key: &AccountKey) {
        self.accounts.retain(|(kept, _)| kept != key);
    }

    /// What the views of account `key` ask: its own actor, and the cloud ids of one's other accounts.
    pub fn own(&self, key: &AccountKey) -> Own {
        let account = self.accounts.iter().find(|(kept, _)| kept == key).map(|(_, actor)| actor.user_id.clone()).unwrap_or_default();
        let others = self.accounts.iter().filter(|(kept, _)| kept != key).map(|(_, actor)| actor.cloud_id.clone()).collect();
        Own { user_id: account, cloud_id: key.as_str().to_string(), others }
    }

    /// Whether `actor_id` of `actor_type`, seen on account `key`'s server, is one of one's own actors.
    pub fn is_mine(&self, key: &AccountKey, actor_type: &str, actor_id: &str) -> bool {
        self.own(key).is(actor_type, actor_id)
    }

    pub fn accounts(&self) -> impl Iterator<Item = &AccountKey> {
        self.accounts.iter().map(|(key, _)| key)
    }
}

/// One account's view of whose messages are one's own (a value: cheap to clone, kept by a view).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Own {
    /// This account's user id on its server; empty while not known (signed out), which matches nothing.
    pub user_id: String,
    /// This account's cloud id: how it appears in a federated conversation it takes part in from elsewhere.
    pub cloud_id: String,
    /// The cloud ids of one's other accounts, as federated actors on this account's server.
    pub others: Vec<String>,
}

impl Own {
    /// One account alone, with nothing known of others (tests; a platform with one session).
    pub fn user(user_id: &str) -> Self {
        Self { user_id: user_id.to_string(), cloud_id: String::new(), others: Vec::new() }
    }

    /// Whether `actor_id` of `actor_type` (Talk's names: `users`, `federated_users`, ...) is one's own, on any
    /// account: this account's user, or one's other account as a federated actor.
    pub fn is(&self, actor_type: &str, actor_id: &str) -> bool {
        match actor_type {
            "users" => self.is_user(actor_id),
            "federated_users" => self.is_other(actor_id),
            _ => false,
        }
    }

    /// [`Own::is`] for a message's author.
    pub fn is_mine(&self, message: &Message) -> bool {
        match message.actor_type {
            ActorType::Users => self.is_user(&message.actor_id),
            ActorType::FederatedUsers => self.is_other(&message.actor_id),
            _ => false,
        }
    }

    /// Whether a message is this account's own (what it may edit or delete as itself): its user, not one's other
    /// accounts.
    pub fn is_account(&self, message: &Message) -> bool {
        message.actor_type == ActorType::Users && self.is_user(&message.actor_id)
    }

    /// Whether `actor_id` of `actor_type` is this account's user (a reactor, a poll's author, a call's peer).
    pub fn is_account_actor(&self, actor_type: &str, actor_id: &str) -> bool {
        actor_type == "users" && self.is_user(actor_id)
    }

    /// Whether `actor_id` is this account's user id, whatever its type says: for what Talk names only by id (the
    /// timeline's authors as rows group them, a typing user).
    pub fn is_user(&self, actor_id: &str) -> bool {
        !self.user_id.is_empty() && self.user_id == actor_id
    }

    fn is_other(&self, actor_id: &str) -> bool {
        self.other_of(actor_id).is_some()
    }

    /// Which of one's other accounts a message is from, where it is one of them as a federated actor: the account
    /// whose label it is drawn with on the trailing side.
    pub fn other_account(&self, message: &Message) -> Option<AccountKey> {
        (message.actor_type == ActorType::FederatedUsers).then(|| self.other_of(&message.actor_id)).flatten().map(AccountKey::from_kept)
    }

    /// [`Own::other_account`] by Talk's names alone.
    pub fn other_account_of(&self, actor_type: &str, actor_id: &str) -> Option<AccountKey> {
        (actor_type == "federated_users").then(|| self.other_of(actor_id)).flatten().map(AccountKey::from_kept)
    }

    /// The other account's cloud id `actor_id` is. A server names a federated actor by the cloud id the invitation
    /// gave, which has a scheme where the invitation named one (`ann@http://cloud.example.com`, as Talk wants over plain
    /// HTTP), and an account's key never has one: they are compared without it.
    fn other_of(&self, actor_id: &str) -> Option<&str> {
        let wanted = comparable_cloud_id(actor_id);
        self.others.iter().find(|other| comparable_cloud_id(other) == wanted).map(String::as_str)
    }
}

/// Whether two cloud ids name one federated actor: compared as [`Own`] compares them, without the server's scheme or
/// a trailing slash, and without case (the autocomplete answers what was typed, a participant has what the invitation
/// named).
pub fn same_cloud_id(one: &str, other: &str) -> bool {
    comparable_cloud_id(one) == comparable_cloud_id(other)
}

/// A cloud id as compared: the user as it is but for case, the server without its scheme or a trailing slash.
fn comparable_cloud_id(cloud_id: &str) -> (String, String) {
    match cloud_id.rsplit_once('@') {
        Some((user, server)) => (user.to_lowercase(), super::pairs::server_part(server)),
        None => (cloud_id.to_lowercase(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(actor_type: &str, actor_id: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": "t", "actorType": actor_type, "actorId": actor_id, "actorDisplayName": "Ann", "timestamp": 1,
            "message": "Hello", "messageParameters": [], "systemMessage": "", "messageType": "comment"
        }))
        .unwrap()
    }

    #[test]
    fn mine_holds_across_both_identities() {
        let work = AccountKey::from_kept("ann@work.example.com");
        let home = AccountKey::from_kept("annie@home.example.org/nextcloud");
        let mut identities = Identities::default();
        identities.signed_in(&work, "ann");
        identities.signed_in(&home, "annie");
        let at_work = identities.own(&work);
        let at_home = identities.own(&home);
        // Each account's own user.
        assert!(at_work.is_mine(&message("users", "ann")) && at_home.is_mine(&message("users", "annie")));
        // One's other account, federated into a conversation on this one's server: one's own too.
        assert!(at_work.is_mine(&message("federated_users", "annie@home.example.org/nextcloud")));
        assert!(at_home.is_mine(&message("federated_users", "ann@work.example.com")));
        // But not this account's to edit as itself.
        assert!(!at_work.is_account(&message("federated_users", "annie@home.example.org/nextcloud")));
        assert!(at_work.is_account(&message("users", "ann")));
        // A user of the same name on the other server, or someone else, is not.
        assert!(!at_home.is_mine(&message("users", "ann")));
        assert!(!at_work.is_mine(&message("federated_users", "bob@home.example.org/nextcloud")));
        assert!(!at_work.is_mine(&message("guests", "ann")));
        assert!(identities.is_mine(&work, "federated_users", "annie@home.example.org/nextcloud"));
        // The cloud id as an invitation over plain HTTP gives it, with its scheme: the same account.
        assert!(at_work.is_mine(&message("federated_users", "annie@http://HOME.example.org/nextcloud/")));
        assert_eq!(at_work.other_account(&message("federated_users", "annie@https://home.example.org/nextcloud")), Some(home.clone()));
        assert_eq!(at_work.other_account(&message("users", "annie")), None);
        assert_eq!(at_work.other_account_of("federated_users", "bob@home.example.org/nextcloud"), None);
        // Signed out: no longer one's own.
        identities.signed_out(&home);
        assert!(!identities.own(&work).is_mine(&message("federated_users", "annie@home.example.org/nextcloud")));
        assert_eq!(identities.own(&home), Own { user_id: String::new(), cloud_id: home.as_str().into(), others: vec![work.as_str().into()] });
        assert!(!identities.own(&home).is_mine(&message("users", "")), "nothing is one's own while not known");
    }
}
