//! The system's search (docs/palette.md, section 8): GNOME Shell's search provider and KRunner ask the app for its
//! places, and are answered from Go To's own sources and ranking, so the desktop's results and Go To's agree.
//!
//! - **Places only:** conversations and people ([`super::sources::places`]), never commands, settings or messages.
//! - **From what the app holds:** the list and the members it has seen; nothing is asked of the server for a search.
//! - **No letters scattered over a name:** a subsequence match ("dsgn" for "Design review") is left out. Go To ranks it
//!   last; the desktop's search shows every app's results for every word typed, where it would only be noise.
//! - **A few rows:** as many as the desktop shows for one app ([`GNOME_ROWS`]), and the same for KRunner.
//! - **No message text from a sensitive conversation:** a row's second line is the list's preview of the last message,
//!   and none for a conversation marked sensitive, as its notifications show none.

use super::Target;
use crate::conversations::last_message_preview;
use quickpick::{Candidate, Hit, Query, Ranker, Store, Tier};
use std::time::SystemTime;
use talk_api::conversations::Conversation;

/// The rows GNOME Shell shows for one app's search provider (its `MAX_LIST_SEARCH_RESULTS_ROWS`, GNOME 50); more are
/// counted under its "+N" and not shown.
pub const GNOME_ROWS: usize = 5;

/// The places that match `terms`, best first, `limit` at most: Go To's ranking (what was learned for the text, the
/// tier, frecency), the subsequence tier left out. Empty for no terms, or for terms that start with `>` (Go To's
/// commands).
pub fn search(places: &[Candidate], store: &Store, terms: &[String], now: SystemTime, limit: usize) -> Vec<Hit> {
    let query = Query::parse(&terms.join(" "));
    if query.is_empty() || query.commands_only {
        return Vec::new();
    }
    Ranker::new(store, now)
        .rank(&query, places)
        .into_iter()
        .filter(|hit| hit.matched.as_ref().is_some_and(|matched| matched.tier != Tier::Subsequence))
        .take(limit)
        .collect()
}

/// The key a pick from the desktop's search is learned under, as Go To learns its own picks: the same words typed in
/// either then find the same place first.
pub fn key(terms: &[String]) -> String {
    Query::parse(&terms.join(" ")).key()
}

/// A row's second line: the list's preview of the conversation's last message, or none for a sensitive conversation
/// or one with no message yet.
pub fn description(conversation: &Conversation, own: &crate::store::identities::Own) -> Option<String> {
    if conversation.is_sensitive {
        return None;
    }
    Some(last_message_preview(conversation, own)).filter(|text| !text.is_empty())
}

/// What a result's id opens: a conversation by its token, or someone without a one-to-one by their user id; `None`
/// for any other id, or one of another account than `account`.
pub fn target(id: &str, account: &str) -> Option<Target> {
    let target = Target::parse(id)?;
    match &target {
        Target::Conversation { account: owner, .. } | Target::Person { account: owner, .. } if owner == account => Some(target),
        _ => None,
    }
}

/// How sure KRunner should be of a row, from 0 to 1, best first: by its tier, then a little less for each row above it,
/// so Plasma keeps the order given.
pub fn relevance(hit: &Hit, position: usize) -> f64 {
    let tier = hit.matched.as_ref().map_or(Tier::Subsequence, |matched| matched.tier);
    let base = match tier {
        Tier::Exact | Tier::ExactAlias => 1.0,
        Tier::Prefix | Tier::PrefixAlias => 0.9,
        Tier::WordStart | Tier::WordStartAlias => 0.8,
        Tier::Substring | Tier::Subsequence => 0.6,
    };
    base - 0.01 * position as f64
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::sources::{places, Members};
    use crate::palette::{conversation_id, person_id};
    use talk_api::participants::Participant;

    fn conversation(token: &str, kind: u8, name: &str, display: &str, sensitive: bool, last: Option<&str>) -> Conversation {
        let mut value = serde_json::json!({
            "id": 1, "token": token, "type": kind, "name": name, "displayName": display, "participantType": 3,
            "lastActivity": 1, "isSensitive": sensitive, "permissions": 502
        });
        if let Some(text) = last {
            value["lastMessage"] = serde_json::json!({
                "id": 7, "token": token, "actorType": "users", "actorId": "bo", "actorDisplayName": "Bo", "timestamp": 1,
                "message": text, "messageParameters": [], "systemMessage": "", "messageType": "comment"
            });
        }
        serde_json::from_value(value).unwrap()
    }

    fn terms(text: &str) -> Vec<String> {
        text.split_whitespace().map(str::to_string).collect()
    }

    fn sample() -> Vec<Candidate> {
        let list = [
            conversation("dr", 2, "design", "Design review", false, None),
            conversation("bo", 1, "bo", "Bo Jensen", false, None),
            conversation("dn", 2, "dining", "Dinner club", false, None),
            conversation("ops", 2, "ops", "Operations", false, None),
        ];
        let mut members = Members::default();
        let anna: Participant = serde_json::from_value(serde_json::json!({
            "attendeeId": 1, "actorType": "users", "actorId": "anna", "displayName": "Anna Berg", "participantType": 3
        }))
        .unwrap();
        members.remember("me@cloud", "ops", &[anna], "me");
        places("me@cloud", list.iter(), "me", &members).entries.into_iter().map(Candidate::new).collect()
    }

    fn ids(hits: &[Hit]) -> Vec<&str> {
        hits.iter().map(Hit::id).collect()
    }

    #[test]
    fn places_match_as_in_go_to_without_the_subsequence() {
        let places = sample();
        let store = Store::new();
        let now = SystemTime::UNIX_EPOCH;
        assert_eq!(ids(&search(&places, &store, &terms("design"), now, GNOME_ROWS)), [conversation_id("me@cloud", "dr")]);
        assert_eq!(ids(&search(&places, &store, &terms("review design"), now, GNOME_ROWS)), [conversation_id("me@cloud", "dr")]);
        // Someone seen in a group, without a one-to-one: a row of their own.
        assert_eq!(ids(&search(&places, &store, &terms("anna"), now, GNOME_ROWS)), [person_id("me@cloud", "anna")]);
        // "dsgn" finds Design review in Go To, by its letters in order; not here.
        assert!(search(&places, &store, &terms("dsgn"), now, GNOME_ROWS).is_empty());
    }

    #[test]
    fn nothing_for_no_terms_or_for_commands() {
        let places = sample();
        let store = Store::new();
        assert!(search(&places, &store, &[], SystemTime::UNIX_EPOCH, GNOME_ROWS).is_empty());
        assert!(search(&places, &store, &terms(">design"), SystemTime::UNIX_EPOCH, GNOME_ROWS).is_empty());
    }

    #[test]
    fn a_pick_learned_for_the_words_goes_first_and_the_rows_are_limited() {
        let places = sample();
        let mut store = Store::new();
        let now = SystemTime::UNIX_EPOCH;
        let before = search(&places, &store, &terms("d"), now, GNOME_ROWS);
        // Both start with the letter: the shorter title first.
        assert_eq!(ids(&before), [conversation_id("me@cloud", "dn"), conversation_id("me@cloud", "dr")]);
        let design = conversation_id("me@cloud", "dr");
        store.picked(&design, &key(&terms("d")), now);
        store.picked(&design, &key(&terms("d")), now);
        assert_eq!(search(&places, &store, &terms("d"), now, GNOME_ROWS)[0].id(), design);
        assert_eq!(search(&places, &store, &terms("d"), now, 1).len(), 1);
    }

    #[test]
    fn a_sensitive_conversation_shows_no_text() {
        let open = conversation("dr", 2, "design", "Design review", false, Some("The plan is ready"));
        let sensitive = conversation("hr", 2, "hr", "Salaries", true, Some("The numbers"));
        let empty = conversation("new", 2, "new", "New", false, None);
        assert_eq!(description(&open, &crate::store::identities::Own::user("me")).as_deref(), Some("Bo: The plan is ready"));
        assert_eq!(description(&sensitive, &crate::store::identities::Own::user("me")), None);
        assert_eq!(description(&empty, &crate::store::identities::Own::user("me")), None);
    }

    #[test]
    fn ids_of_another_account_or_kind_open_nothing() {
        let account = "me@cloud";
        assert_eq!(target(&conversation_id(account, "dr"), account), Some(Target::Conversation { account: account.into(), token: "dr".into() }));
        assert_eq!(target(&person_id(account, "anna"), account), Some(Target::Person { account: account.into(), user: "anna".into() }));
        assert_eq!(target(&conversation_id("other@cloud", "dr"), account), None);
        assert_eq!(target("cmd:quit", account), None);
        assert_eq!(target("nonsense", account), None);
    }

    #[test]
    fn relevance_follows_the_order() {
        let places = sample();
        let hits = search(&places, &Store::new(), &terms("d"), SystemTime::UNIX_EPOCH, GNOME_ROWS);
        let values: Vec<f64> = hits.iter().enumerate().map(|(position, hit)| relevance(hit, position)).collect();
        assert!(values.windows(2).all(|pair| pair[0] > pair[1]));
        assert!(values.iter().all(|value| (0.0..=1.0).contains(value)));
    }
}
