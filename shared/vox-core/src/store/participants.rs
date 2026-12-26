//! The participants of the conversations open in a view (docs/store.md, 2.5, the details' view; stage 4a): fetched
//! while a view wants them, and kept per conversation while one shows it, so the header's count and the details'
//! participants of every view are one list (F6).
//!
//! **When they are fetched:** a view wants them (a group's header, the details' participants) and none are known, the
//! bans are wanted and not known, or what is known is older than [`FRESH`] (each app asks again while its window is
//! in use, for who is online); a change made here to someone ([`OpenParticipants::changed_here`]); and a membership
//! notice newer than those followed ([`MEMBERSHIP_CHANGES`]: someone added, removed, promoted or demoted, from any
//! device), seen in the list's last message or in the open timeline. One fetch at a time per conversation: one wanted
//! while another is on its way is made once that one is answered, and the earlier answer is not shown, so one asked
//! for before a change and answered after it does not undo it.
//!
//! **Kept on disk** (the cache's `participants` table): each answer replaces what was kept, and a view that wants them
//! before any answer this run is drawn from what was kept ([`OpenParticipants::cached`]), so a start without the
//! server shows the header's count and the People page as last fetched; the server's answer replaces it.
//!
//! The store keeps no participants for a conversation no view shows: they are dropped as the last view closes, and
//! fetched again when one wants them (read from the disk first).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use talk_api::chat::Message;
use talk_api::participants::{Ban, Participant};

/// How long what is known of who is online stands before a view that wants the participants has them fetched again.
pub const FRESH: Duration = Duration::from_secs(300);

/// The system messages that change who is in a conversation or what they may do there: the participants are fetched
/// again after one.
pub const MEMBERSHIP_CHANGES: [&str; 12] = [
    "user_added",
    "user_removed",
    "group_added",
    "group_removed",
    "circle_added",
    "circle_removed",
    "federated_user_added",
    "federated_user_removed",
    "moderator_promoted",
    "moderator_demoted",
    "guest_moderator_promoted",
    "guest_moderator_demoted",
];

/// The participants as the server last gave them.
#[derive(Clone, Debug, PartialEq)]
pub struct Participants {
    pub people: Vec<Participant>,
    /// The bans, where a view wanted them and the server gave them; none otherwise.
    pub bans: Option<Vec<Ban>>,
    /// "4 people · 1 online" (`participants::summary`), for a group's header and the details.
    pub summary: String,
}

/// A fetch that failed, in the core's words (`failure`): the sentence for a notice, and the brief reason for a page
/// that says it under its own title.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub said: String,
    pub briefly: String,
}

/// What a view of the open conversation draws of its participants ([`OpenParticipants::view`]).
#[derive(Clone, Debug, PartialEq)]
pub struct OpenPeople {
    /// The participants as last fetched; none before the first answer.
    pub known: Option<Arc<Participants>>,
    /// The last fetch failed; none once one is answered.
    pub failed: Option<Failed>,
}

/// One open conversation's participants.
#[derive(Clone, Debug, Default)]
struct Held {
    known: Option<Arc<Participants>>,
    fetched: Option<Instant>,
    failed: Option<Failed>,
    /// A view wants the bans too.
    bans: bool,
    /// A fetch is on its way.
    asking: bool,
    /// Another was wanted while it was: its answer is not shown, and one more is made.
    again: bool,
    /// What the disk kept was asked for.
    cache_read: bool,
    /// The newest membership notice followed (or the conversation's newest message as a view first wanted them).
    seen: i64,
}

/// The participants of the conversations open in a view ([module docs](self)).
#[derive(Clone, Debug, Default)]
pub struct OpenParticipants {
    by_token: HashMap<String, Held>,
}

impl Held {
    /// A fetch is wanted: true when it is to start now (none on its way).
    fn ask(&mut self) -> bool {
        if self.asking {
            self.again = true;
            return false;
        }
        self.asking = true;
        true
    }
}

impl OpenParticipants {
    /// A view of `token` wants its participants, and the bans where `bans`; `newest` is the conversation's newest
    /// message, after which membership notices are followed. True when they are to be fetched now: none known, the
    /// bans wanted and not known, or older than [`FRESH`] at `now`.
    pub fn want(&mut self, token: &str, bans: bool, newest: i64, now: Instant) -> bool {
        let held = self.by_token.entry(token.to_string()).or_insert_with(|| Held { seen: newest, ..Held::default() });
        let more = bans && !held.bans;
        held.bans |= bans;
        let stale = held.fetched.is_none_or(|fetched| now.saturating_duration_since(fetched) >= FRESH);
        if held.asking {
            // The one on its way may not carry the bans: one more after it.
            held.again |= more;
            return false;
        }
        (stale || more) && held.ask()
    }

    /// The account changed someone here (promoted, removed, banned, added people): true when they are to be fetched
    /// now. Nothing where no view wants them.
    pub fn changed_here(&mut self, token: &str) -> bool {
        self.by_token.get_mut(token).is_some_and(Held::ask)
    }

    /// Messages of `token` the store has seen (the list's last message, the open timeline's): a membership notice
    /// newer than those followed has the participants fetched again. True when they are to be fetched now.
    pub fn messages<'a>(&mut self, token: &str, messages: impl IntoIterator<Item = &'a Message>) -> bool {
        let Some(held) = self.by_token.get_mut(token) else { return false };
        let newest = messages.into_iter().filter(|message| message.id > held.seen && MEMBERSHIP_CHANGES.contains(&message.system_message.as_str())).map(|message| message.id).max();
        match newest {
            Some(id) => {
                held.seen = id;
                held.ask()
            }
            None => false,
        }
    }

    /// Whether what the disk kept of `token` is to be read now: a view wants its participants, and it was not read
    /// yet. Asked once per view's want; true once.
    pub fn read_cache(&mut self, token: &str) -> bool {
        let Some(held) = self.by_token.get_mut(token) else { return false };
        !std::mem::replace(&mut held.cache_read, true)
    }

    /// What the disk kept of `token`'s participants: shown where the server has not answered yet. Returns whether what
    /// views draw changed.
    pub fn cached(&mut self, token: &str, people: Vec<Participant>) -> bool {
        let Some(held) = self.by_token.get_mut(token) else { return false };
        if held.known.is_some() || people.is_empty() {
            return false;
        }
        let summary = crate::participants::summary(&people);
        held.known = Some(Arc::new(Participants { people, bans: None, summary }));
        true
    }

    /// Whether a fetch of `token` asks for the bans too.
    pub fn bans_wanted(&self, token: &str) -> bool {
        self.by_token.get(token).is_some_and(|held| held.bans)
    }

    /// The fetch of `token` was answered at `now`: the participants with the bans asked for, or the failure. Returns
    /// whether what views draw changed, and whether to fetch again (another was wanted meanwhile, whose answer is
    /// the one shown).
    pub fn fetched(&mut self, token: &str, answer: Result<(Vec<Participant>, Option<Vec<Ban>>), Failed>, now: Instant) -> (bool, bool) {
        let Some(held) = self.by_token.get_mut(token) else { return (false, false) };
        held.asking = false;
        if std::mem::take(&mut held.again) {
            held.asking = true;
            return (false, true);
        }
        let before = (held.known.clone(), held.failed.clone());
        match answer {
            Ok((people, bans)) => {
                let summary = crate::participants::summary(&people);
                let now_known = Participants { people, bans, summary };
                if held.known.as_deref() != Some(&now_known) {
                    held.known = Some(Arc::new(now_known));
                }
                held.fetched = Some(now);
                held.failed = None;
            }
            Err(failed) => held.failed = Some(failed),
        }
        (before != (held.known.clone(), held.failed.clone()), false)
    }

    /// The server answers again: each conversation a view wants the participants of whose last fetch failed, to be
    /// fetched once more now, marked as asked.
    pub fn retry_failed(&mut self) -> Vec<String> {
        self.by_token.iter_mut().filter(|(_, held)| held.failed.is_some()).filter_map(|(token, held)| held.ask().then(|| token.clone())).collect()
    }

    /// The fetch wanted could not start (signed out): none is on its way.
    pub fn not_asked(&mut self, token: &str) {
        if let Some(held) = self.by_token.get_mut(token) {
            held.asking = false;
            held.again = false;
        }
    }

    /// What views of `token` draw of its participants; none while no view wants them.
    pub fn view(&self, token: &str) -> Option<OpenPeople> {
        self.by_token.get(token).map(|held| OpenPeople { known: held.known.clone(), failed: held.failed.clone() })
    }

    /// Only the conversations views show keep theirs.
    pub fn retain(&mut self, tokens: &[String]) {
        self.by_token.retain(|token, _| tokens.contains(token));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn participant(attendee_id: i64, name: &str, kind: u8) -> Participant {
        serde_json::from_value(serde_json::json!({
            "attendeeId": attendee_id, "actorType": "users", "actorId": name, "displayName": name, "participantType": kind,
            "status": "online"
        }))
        .unwrap()
    }

    fn system(id: i64, kind: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": id, "token": "t", "actorType": "users", "actorId": "mod", "timestamp": 1, "messageType": "system",
            "systemMessage": kind, "message": "{actor} added {user}"
        }))
        .unwrap()
    }

    #[test]
    fn wanted_once_then_only_when_stale_or_the_bans_are_new() {
        let start = Instant::now();
        let mut open = OpenParticipants::default();
        assert_eq!(open.view("t"), None, "no view wants them");
        assert!(open.want("t", false, 10, start), "none known");
        assert!(!open.want("t", false, 10, start), "one on its way");
        let (changed, again) = open.fetched("t", Ok((vec![participant(1, "ann", 3)], None)), start);
        assert!(changed && !again);
        assert_eq!(open.view("t").unwrap().known.unwrap().people.len(), 1);
        assert!(!open.want("t", false, 10, start + Duration::from_secs(60)), "fresh");
        assert!(open.want("t", true, 10, start + Duration::from_secs(60)), "the bans are new");
        open.fetched("t", Ok((vec![participant(1, "ann", 3)], Some(Vec::new()))), start + Duration::from_secs(61));
        assert!(open.bans_wanted("t"));
        assert!(open.want("t", false, 10, start + Duration::from_secs(61) + FRESH), "stale");
        open.retain(&[]);
        assert_eq!(open.view("t"), None, "no view shows it: forgotten");
    }

    #[test]
    fn what_the_disk_kept_shows_until_the_server_answers() {
        let start = Instant::now();
        let mut open = OpenParticipants::default();
        assert!(!open.read_cache("t"), "no view wants them");
        assert!(open.want("t", false, 10, start));
        assert!(open.read_cache("t"), "read once");
        assert!(!open.read_cache("t"));
        assert!(open.cached("t", vec![participant(1, "ann", 3)]));
        assert_eq!(open.view("t").unwrap().known.unwrap().people.len(), 1);
        open.fetched("t", Ok((vec![participant(1, "ann", 3), participant(2, "ben", 2)], None)), start);
        // A read that comes after the server's answer does not undo it.
        assert!(!open.cached("t", vec![participant(1, "ann", 3)]));
        assert_eq!(open.view("t").unwrap().known.unwrap().people.len(), 2);
    }

    #[test]
    fn a_membership_notice_or_a_change_here_fetches_again_and_an_older_answer_is_not_shown() {
        let start = Instant::now();
        let mut open = OpenParticipants::default();
        assert!(!open.messages("t", [&system(12, "user_added")]), "no view wants them");
        assert!(open.want("t", false, 10, start));
        open.fetched("t", Ok((vec![participant(1, "ann", 3)], None)), start);
        assert!(!open.messages("t", [&system(9, "user_added"), &system(11, "comment_deleted")]), "older, or not about who is in");
        assert!(open.messages("t", [&system(12, "moderator_promoted")]), "promoted on another device");
        assert!(!open.messages("t", [&system(12, "moderator_promoted")]), "followed once");
        // A change here while that fetch is on its way: its answer is not shown, and one more goes.
        assert!(!open.changed_here("t"));
        let (changed, again) = open.fetched("t", Ok((vec![participant(1, "ann", 3)], None)), start);
        assert!(!changed && again, "asked before the change");
        let (changed, again) = open.fetched("t", Ok((vec![participant(1, "ann", 3), participant(2, "ben", 2)], None)), start);
        assert!(changed && !again);
        assert_eq!(open.view("t").unwrap().known.unwrap().summary, crate::participants::summary(&[participant(1, "ann", 3), participant(2, "ben", 2)]));
        // A failure is said, and what was known stays.
        assert!(open.changed_here("t"));
        let failed = Failed { said: "Cannot show the participants: the server cannot be reached".into(), briefly: "The server cannot be reached".into() };
        let (changed, _) = open.fetched("t", Err(failed.clone()), start);
        assert!(changed);
        let view = open.view("t").unwrap();
        assert_eq!(view.failed, Some(failed));
        assert_eq!(view.known.unwrap().people.len(), 2);
        // The server answers again: the failed fetch is asked for once more, and once only while it is on its way.
        assert_eq!(open.retry_failed(), vec!["t".to_string()]);
        assert!(open.retry_failed().is_empty());
    }
}
