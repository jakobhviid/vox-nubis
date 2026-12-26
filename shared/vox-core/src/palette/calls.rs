//! The call rows below the best match (docs/palette.md, the maintainer's decision 10): Enter on a person or a
//! conversation opens it, and the one row that is most likely meant gets its calls as rows of their own, so a call is
//! a typed name and a ↓ away without a key that is not on the screen.
//!
//! - **The best match only:** the first person or conversation in the list, and only where it matches well: the whole
//!   name, the start of the name or the initials (the two best tiers, by its name), or a pick learned for the text.
//!   To call the second Anna, one types more.
//! - **Two rows at most, right below it:** "Call Anna Berg" and "Video Call Anna Berg", or, while a call is on there,
//!   "Join Call in Design review" and "Join with Video" (the conversation's name on its second line).
//! - **Only where a call can start or be joined now** (`allowed::call`), and while the account is in no call (as Start
//!   Call): never for someone with no one-to-one, whose conversation is made with the first message.
//! - **They learn as any row does:** a call row learned for the text goes first, above its conversation, the other
//!   below it; the conversation it is for counts as the best match then.
//! - **They hold still:** they are placed as the text is ranked, and what comes later (the server's people) is
//!   appended below them (`quickpick::Results::append`).

use super::{call_id, Target};
use crate::i18n::{fill, tr};
use quickpick::{Entry, Hit, Kind, Tier, Why};
use std::sync::Arc;
use talk_api::conversations::Conversation;

/// Whether `hit` matches well enough for its calls: learned for the text, or its name whole, its start or its
/// initials.
fn matches_well(hit: &Hit) -> bool {
    hit.learned || hit.matched.as_ref().is_some_and(|matched| matches!(matched.tier, Tier::Exact | Tier::Prefix) && matched.why == Why::Title)
}

/// A call row's entry, for the conversation of entry `id`.
fn row(account: &str, conversation: &Conversation, video: bool) -> Entry {
    let name = conversation.display_name.as_str();
    let id = call_id(account, &conversation.token, video);
    match (conversation.has_call, video) {
        // Translators: a row of Go To below the conversation or person found: calls them. {name} is theirs.
        (false, false) => Entry::new(id, Kind::Command, fill(tr("Call {name}"), &[("name", &name)])),
        // Translators: a row of Go To below the conversation or person found: calls them with video. {name} is theirs.
        (false, true) => Entry::new(id, Kind::Command, fill(tr("Video Call {name}"), &[("name", &name)])),
        // Translators: a row of Go To below a conversation found while a call is on there: joins it. {name} is the
        // conversation's.
        (true, false) => Entry::new(id, Kind::Command, fill(tr("Join Call in {name}"), &[("name", &name)])),
        // Translators: a row of Go To below "Join Call in {name}": joins the same call with the camera on.
        (true, true) => Entry::new(id, Kind::Command, tr("Join with Video")).detail(name),
    }
}

/// `hits` with the best match's call rows put in (module docs). `learned` is what the store learned for the text;
/// `conversation` finds a conversation entry's conversation; `in_call` the account is in a call already.
pub fn with_call_rows<'a>(mut hits: Vec<Hit>, learned: Option<&str>, conversation: impl Fn(&str) -> Option<&'a Conversation>, in_call: bool) -> Vec<Hit> {
    if in_call {
        return hits;
    }
    // A call row learned for the text names its conversation the best match.
    let learned_call = learned.and_then(|id| match Target::parse(id)? {
        Target::Call { account, token, video } => {
            let place = super::conversation_id(&account, &token);
            Some((hits.iter().position(|hit| hit.entry.id == place)?, video))
        }
        _ => None,
    });
    let best = match learned_call {
        Some((index, _)) => index,
        None => match hits.iter().position(|hit| hit.entry.kind == Kind::Place) {
            Some(index) if matches_well(&hits[index]) => index,
            _ => return hits,
        },
    };
    let Some(Target::Conversation { account, .. }) = Target::parse(&hits[best].entry.id) else { return hits };
    let Some(conversation) = conversation(&hits[best].entry.id) else { return hits };
    if !crate::allowed::call(conversation).usable() {
        return hits;
    }
    let hit = |video: bool| {
        let entry = row(&account, conversation, video);
        Hit { learned: learned == Some(entry.id.as_str()), entry: Arc::new(entry), matched: None }
    };
    let (audio, video) = (hit(false), hit(true));
    match learned_call {
        // The one learned goes first, the other right below the conversation.
        Some((_, true)) => {
            hits.insert(best + 1, audio);
            hits.insert(0, video);
        }
        Some((_, false)) => {
            hits.insert(best + 1, video);
            hits.insert(0, audio);
        }
        None => {
            hits.insert(best + 1, video);
            hits.insert(best + 1, audio);
        }
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::palette::{conversation_id, person_id};
    use quickpick::{Candidate, Query, Ranker, Results, Store};
    use std::collections::HashMap;
    use std::time::SystemTime;

    fn conversation(token: &str, kind: u8, display: &str) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": kind, "name": token, "displayName": display, "participantType": 3,
            "lastActivity": 1, "permissions": 502, "canStartCall": true
        }))
        .unwrap()
    }

    struct Fixture {
        conversations: HashMap<String, Conversation>,
        candidates: Vec<Candidate>,
    }

    fn fixture(list: Vec<Conversation>, people: &[(&str, &str)]) -> Fixture {
        let mut candidates: Vec<Candidate> = list.iter().map(|each| Candidate::new(Entry::new(conversation_id("me@cloud", &each.token), Kind::Place, each.display_name.clone()))).collect();
        candidates.extend(people.iter().map(|(user, name)| Candidate::new(Entry::new(person_id("me@cloud", user), Kind::Place, *name))));
        candidates.push(Candidate::new(Entry::new("cmd:start-call", Kind::Command, "Start Call")));
        let conversations = list.into_iter().map(|each| (conversation_id("me@cloud", &each.token), each)).collect();
        Fixture { conversations, candidates }
    }

    impl Fixture {
        fn rows(&self, store: &Store, text: &str, in_call: bool) -> Vec<String> {
            let query = Query::parse(text);
            let hits = Ranker::new(store, SystemTime::UNIX_EPOCH).rank(&query, &self.candidates);
            with_call_rows(hits, store.learned(&query.key()), |id| self.conversations.get(id), in_call).iter().map(|hit| hit.entry.title.clone()).collect()
        }
    }

    fn standard() -> Fixture {
        fixture(vec![conversation("anna", 1, "Anna Berg"), conversation("anna2", 1, "Anna Holm"), conversation("plan", 2, "Design review")], &[("dora", "Dora Lund")])
    }

    #[test]
    fn the_best_match_alone_gets_its_calls_right_below_it() {
        let fixture = standard();
        let store = Store::new();
        assert_eq!(fixture.rows(&store, "anna", false), ["Anna Berg", "Call Anna Berg", "Video Call Anna Berg", "Anna Holm"]);
        assert_eq!(fixture.rows(&store, "anna holm", false), ["Anna Holm", "Call Anna Holm", "Video Call Anna Holm"], "one types more for the second Anna");
        assert_eq!(fixture.rows(&store, "dr", false), ["Design review", "Call Design review", "Video Call Design review"], "the initials");
    }

    #[test]
    fn only_a_good_match_gets_them() {
        let fixture = standard();
        let store = Store::new();
        // "berg" is a word's start, not the name's: no calls.
        assert_eq!(fixture.rows(&store, "berg", false), ["Anna Berg"]);
        assert_eq!(fixture.rows(&store, "nna", false), ["Anna Berg", "Anna Holm"], "inside a word");
        assert!(fixture.rows(&store, "", false).is_empty());
    }

    #[test]
    fn never_for_someone_without_a_one_to_one_nor_where_no_call_can_be() {
        let store = Store::new();
        assert_eq!(standard().rows(&store, "dora", false), ["Dora Lund"]);
        let mut read_only = conversation("news", 2, "News");
        read_only.read_only = 1;
        let mut lobby = conversation("town", 2, "Town hall");
        lobby.lobby_state = 1;
        let note = conversation("note", 6, "Notes");
        let others = fixture(vec![read_only, lobby, note], &[]);
        for text in ["news", "town", "notes"] {
            assert_eq!(others.rows(&store, text, false).len(), 1, "{text}");
        }
        assert_eq!(standard().rows(&store, "anna", true), ["Anna Berg", "Anna Holm"], "in a call already");
    }

    #[test]
    fn a_call_on_there_is_joined() {
        let mut review = conversation("plan", 2, "Design review");
        review.has_call = true;
        let fixture = fixture(vec![review], &[]);
        let store = Store::new();
        let query = Query::parse("design");
        let hits = Ranker::new(&store, SystemTime::UNIX_EPOCH).rank(&query, &fixture.candidates);
        let rows = with_call_rows(hits, None, |id| fixture.conversations.get(id), false);
        let shown: Vec<(&str, Option<&str>)> = rows.iter().map(|hit| (hit.entry.title.as_str(), hit.entry.detail.as_deref())).collect();
        assert_eq!(shown, [("Design review", None), ("Join Call in Design review", None), ("Join with Video", Some("Design review"))]);
        assert_eq!(Target::parse(&rows[2].entry.id), Some(Target::Call { account: "me@cloud".into(), token: "plan".into(), video: true }));
    }

    #[test]
    fn a_call_row_learned_for_the_text_goes_first() {
        let fixture = standard();
        let mut store = Store::new();
        let video = call_id("me@cloud", "anna", true);
        store.learn(&video, "an", SystemTime::UNIX_EPOCH);
        store.learn(&video, "an", SystemTime::UNIX_EPOCH);
        assert_eq!(fixture.rows(&store, "an", false), ["Video Call Anna Berg", "Anna Berg", "Call Anna Berg", "Anna Holm"]);
        // Learned for the second Anna, her rows are the ones.
        let second = call_id("me@cloud", "anna2", false);
        store.learn(&second, "ann", SystemTime::UNIX_EPOCH);
        store.learn(&second, "ann", SystemTime::UNIX_EPOCH);
        assert_eq!(fixture.rows(&store, "ann", false), ["Call Anna Holm", "Anna Berg", "Anna Holm", "Video Call Anna Holm"]);
    }

    #[test]
    fn late_rows_go_below_them() {
        let fixture = standard();
        let store = Store::new();
        let query = Query::parse("anna");
        let hits = Ranker::new(&store, SystemTime::UNIX_EPOCH).rank(&query, &fixture.candidates);
        let mut results = Results::new(with_call_rows(hits, None, |id| fixture.conversations.get(id), false), 1);
        let before: Vec<String> = results.hits.iter().map(|hit| hit.entry.id.clone()).collect();
        let late = Hit { entry: Arc::new(Entry::new(person_id("me@cloud", "anna3"), Kind::Place, "Anna Lind")), matched: None, learned: false };
        results.append(vec![late]);
        let after: Vec<String> = results.hits.iter().map(|hit| hit.entry.id.clone()).collect();
        assert_eq!(after[..before.len()], before[..], "nothing above moves");
        assert_eq!(after.last().map(String::as_str), Some(person_id("me@cloud", "anna3").as_str()));
    }
}
