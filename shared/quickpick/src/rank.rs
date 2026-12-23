//! Ranking (docs/palette.md, "Ranking"): one flat list, in an order the hands can learn.
//!
//! 1. An entry learned for this exact text ([`Store::learned`]) goes first, destructive ones too: they confirm.
//! 2. Then by tier ([`Tier::rank`]), an entry's [`Entry::rank_offset`] taking it a coarse tier lower each.
//! 3. Within a tier, by frecency ([`Store::frecency`]), then the entries not taken lower before those that were.
//! 4. Then by the finer match score.
//! 5. Then a stable order: places, commands, settings; the folded title; the id. The same text over the same data
//!    always gives the same list.
//!
//! Late results (the server's) are appended below by [`Results::append`], never between, so nothing above moves.

use crate::entry::{Candidate, Entry, Kind};
use crate::matcher::{Match, Pattern};
use crate::store::Store;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::ops::Range;
use std::sync::Arc;
use std::time::SystemTime;

/// What is typed: the text, and whether a leading `>` narrows it to commands.
#[derive(Clone, Debug, Default)]
pub struct Query {
    pub pattern: Pattern,
    pub commands_only: bool,
}

impl Query {
    pub fn parse(text: &str) -> Self {
        match text.trim_start().strip_prefix('>') {
            Some(rest) => Query { pattern: Pattern::new(rest), commands_only: true },
            None => Query { pattern: Pattern::new(text), commands_only: false },
        }
    }

    /// Nothing typed: what shows is [`Ranker::initial`]'s.
    pub fn is_empty(&self) -> bool {
        self.pattern.is_empty() && !self.commands_only
    }

    /// The key a pick is learned under: the folded text, with `>` kept, so a command picked with it and a place
    /// picked without it are learned apart.
    pub fn key(&self) -> String {
        if self.commands_only {
            format!(">{}", self.pattern.key())
        } else {
            self.pattern.key()
        }
    }
}

/// A row of the result.
#[derive(Clone, Debug)]
pub struct Hit {
    pub entry: Arc<Entry>,
    /// How it matched; `None` in what shows before anything is typed.
    pub matched: Option<Match>,
    /// First because it was learned for the text.
    pub learned: bool,
}

impl Hit {
    pub fn id(&self) -> &str {
        &self.entry.id
    }

    /// The title's letters to mark, as char ranges.
    pub fn highlights(&self) -> &[Range<usize>] {
        self.matched.as_ref().map_or(&[], |matched| matched.highlights.as_slice())
    }
}

/// Ranks entries against what was learned, at one moment, so the order holds still while the palette is open.
pub struct Ranker<'store> {
    store: &'store Store,
    now: SystemTime,
}

struct Ranked {
    hit: Hit,
    rank: u16,
    offset: u8,
    frecency: f64,
    score: u32,
    kind: Kind,
}

impl<'store> Ranker<'store> {
    pub fn new(store: &'store Store, now: SystemTime) -> Self {
        Ranker { store, now }
    }

    /// The entries that match `query`, best first. With `>` and nothing after it, every command: the most used
    /// first, then the rest by title.
    pub fn rank(&self, query: &Query, candidates: &[Candidate]) -> Vec<Hit> {
        let eligible = |candidate: &&Candidate| !query.commands_only || candidate.entry.kind == Kind::Command;
        if query.pattern.is_empty() {
            if !query.commands_only {
                return Vec::new();
            }
            let mut commands: Vec<(&Candidate, f64)> = candidates.iter().filter(eligible).map(|candidate| (candidate, self.store.frecency(candidate.id(), self.now))).collect();
            commands.sort_by(|left, right| {
                right.1.total_cmp(&left.1).then_with(|| left.0.title.chars().cmp(right.0.title.chars())).then_with(|| left.0.id().cmp(right.0.id()))
            });
            return commands.into_iter().map(|(candidate, _)| Hit { entry: candidate.entry.clone(), matched: None, learned: false }).collect();
        }
        let learned = self.store.learned(&query.key());
        let mut ranked: Vec<(Ranked, &Candidate)> = candidates
            .iter()
            .filter(eligible)
            .filter_map(|candidate| {
                let matched = query.pattern.matches(candidate)?;
                let is_learned = learned == Some(candidate.id());
                let rank = u16::from(matched.tier.rank()) + 2 * u16::from(candidate.entry.rank_offset);
                Some((
                    Ranked {
                        rank,
                        offset: candidate.entry.rank_offset,
                        frecency: self.store.frecency(candidate.id(), self.now),
                        score: matched.score,
                        kind: candidate.entry.kind,
                        hit: Hit { entry: candidate.entry.clone(), matched: Some(matched), learned: is_learned },
                    },
                    candidate,
                ))
            })
            .collect();
        ranked.sort_by(|(left, left_candidate), (right, right_candidate)| order(left, left_candidate, right, right_candidate));
        ranked.into_iter().map(|(ranked, _)| ranked.hit).collect()
    }

    /// What shows before anything is typed: up to `limit` of `places`, those used most recently first, then the rest
    /// in the order given (a first run's: the unread, then the latest activity). Destructive entries never show here.
    pub fn initial(&self, places: &[Candidate], limit: usize) -> Vec<Hit> {
        let mut shown: Vec<(&Candidate, Option<SystemTime>, usize)> = places
            .iter()
            .enumerate()
            .filter(|(_, candidate)| !candidate.entry.destructive)
            .map(|(index, candidate)| (candidate, self.store.last_used(candidate.id()), index))
            .collect();
        shown.sort_by(|left, right| match (left.1, right.1) {
            (Some(left_time), Some(right_time)) => right_time.cmp(&left_time).then(left.2.cmp(&right.2)),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => left.2.cmp(&right.2),
        });
        shown.into_iter().take(limit).map(|(candidate, _, _)| Hit { entry: candidate.entry.clone(), matched: None, learned: false }).collect()
    }
}

fn order(left: &Ranked, left_candidate: &Candidate, right: &Ranked, right_candidate: &Candidate) -> Ordering {
    right
        .hit
        .learned
        .cmp(&left.hit.learned)
        .then(left.rank.cmp(&right.rank))
        .then_with(|| right.frecency.total_cmp(&left.frecency))
        .then(left.offset.cmp(&right.offset))
        .then(right.score.cmp(&left.score))
        .then(left.kind.cmp(&right.kind))
        .then_with(|| left_candidate.title.chars().cmp(right_candidate.title.chars()))
        .then_with(|| left_candidate.id().cmp(right_candidate.id()))
}

/// A result list that late hits are appended to, below what shows, each id once. `generation` is the text's number:
/// late hits for an older text are the caller's to drop.
#[derive(Clone, Debug, Default)]
pub struct Results {
    pub hits: Vec<Hit>,
    pub generation: u64,
    ids: HashSet<String>,
}

impl Results {
    pub fn new(hits: Vec<Hit>, generation: u64) -> Self {
        let ids = hits.iter().map(|hit| hit.id().to_string()).collect();
        Results { hits, generation, ids }
    }

    /// Appends the hits not shown yet, below the rest, and gives back those appended, in order.
    pub fn append(&mut self, late: Vec<Hit>) -> Vec<Hit> {
        let mut added = Vec::new();
        for hit in late {
            if self.ids.insert(hit.id().to_string()) {
                self.hits.push(hit.clone());
                added.push(hit);
            }
        }
        added
    }

    pub fn contains(&self, id: &str) -> bool {
        self.ids.contains(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::matcher::Tier;
    use std::time::{Duration, UNIX_EPOCH};

    fn at(days: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_800_000_000 + days * 24 * 60 * 60)
    }

    fn place(id: &str, title: &str) -> Candidate {
        Candidate::new(Entry::new(id, Kind::Place, title))
    }

    fn ids(hits: &[Hit]) -> Vec<&str> {
        hits.iter().map(Hit::id).collect()
    }

    fn rank(store: &Store, text: &str, candidates: &[Candidate]) -> Vec<String> {
        Ranker::new(store, at(30)).rank(&Query::parse(text), candidates).iter().map(|hit| hit.id().to_string()).collect()
    }

    #[test]
    fn tiers_first_then_frecency_then_the_finer_score_then_a_stable_order() {
        let candidates = [
            place("sub", "Kodesign"),
            place("word", "Team Design"),
            place("prefix", "Designers"),
            place("exact", "Design"),
            place("prefix-long", "Design review of the year"),
        ];
        let store = Store::new();
        assert_eq!(rank(&store, "design", &candidates), ["exact", "prefix", "prefix-long", "word", "sub"]);
        let mut used = Store::new();
        used.used("prefix-long", at(29));
        assert_eq!(rank(&used, "design", &candidates), ["exact", "prefix-long", "prefix", "word", "sub"], "frecency orders within a tier");
        used.used("sub", at(29));
        used.used("sub", at(29));
        assert_eq!(rank(&used, "design", &candidates)[4], "sub", "but never across tiers");
        let twins = [place("b", "Lunch"), place("a", "Lunch"), Candidate::new(Entry::new("c", Kind::Command, "Lunch"))];
        assert_eq!(rank(&store, "lunch", &twins), ["a", "b", "c"], "places, then commands; then the id");
    }

    #[test]
    fn a_learned_pick_goes_first_destructive_ones_too() {
        let candidates = [
            Candidate::new(Entry::new("cmd:delete", Kind::Command, "Delete Conversation…").aliases(["trash"]).destructive(true)),
            place("trash", "Trash talk"),
        ];
        let mut store = Store::new();
        assert_eq!(rank(&store, "tras", &candidates), ["trash", "cmd:delete"], "the title's start before the alias's");
        assert_eq!(rank(&store, "trash", &candidates), ["cmd:delete", "trash"], "the whole alias before the title's start");
        let key = Query::parse("tras").key();
        store.picked("cmd:delete", &key, at(29));
        assert_eq!(rank(&store, "tras", &candidates), ["trash", "cmd:delete"], "once is not learned, and frecency does not cross a tier");
        store.picked("cmd:delete", &key, at(29));
        let hits = Ranker::new(&store, at(30)).rank(&Query::parse("tras"), &candidates);
        assert_eq!(ids(&hits), ["cmd:delete", "trash"]);
        assert!(hits[0].learned);
        assert_eq!(rank(&store, "tra", &candidates), ["trash", "cmd:delete"], "learned for that text only");
    }

    #[test]
    fn archived_ranks_a_coarse_tier_lower() {
        let candidates = [Candidate::new(Entry::new("old", Kind::Place, "Design review").rank_offset(1)), place("new", "Designers"), place("word", "Team design")];
        assert_eq!(rank(&Store::new(), "design", &candidates), ["new", "word", "old"], "on the word starts' tier, after them");
    }

    #[test]
    fn commands_alone_with_a_greater_than_sign() {
        let candidates = [
            place("p", "Mute club"),
            Candidate::new(Entry::new("mute", Kind::Command, "Mute")),
            Candidate::new(Entry::new("archive", Kind::Command, "Archive")),
            Candidate::new(Entry::new("call", Kind::Command, "Start Call")),
        ];
        let mut store = Store::new();
        store.used("call", at(29));
        assert_eq!(rank(&store, ">", &candidates), ["call", "archive", "mute"], "used first, then by title");
        assert_eq!(rank(&store, "> mu", &candidates), ["mute"]);
        assert_eq!(rank(&store, "mu", &candidates), ["mute", "p"]);
        assert!(rank(&store, "  ", &candidates).is_empty(), "nothing typed is the initial list's");
    }

    #[test]
    fn the_initial_list_is_the_places_used_last_then_the_given_order() {
        let places = [place("a", "A"), place("b", "B"), place("c", "C"), place("d", "D"), Candidate::new(Entry::new("x", Kind::Place, "X").destructive(true))];
        let mut store = Store::new();
        let ranker = Ranker::new(&store, at(30));
        assert_eq!(ids(&ranker.initial(&places, 3)), ["a", "b", "c"], "a first run: the order given");
        store.used("c", at(1));
        store.used("d", at(2));
        store.used("x", at(3));
        let ranker = Ranker::new(&store, at(30));
        assert_eq!(ids(&ranker.initial(&places, 8)), ["d", "c", "a", "b"]);
    }

    #[test]
    fn late_hits_are_appended_below_each_once() {
        let candidates = [place("anna", "Anna Berg"), place("andreas", "Andreas Holm")];
        let hits = Ranker::new(&Store::new(), at(0)).rank(&Query::parse("an"), &candidates);
        let mut results = Results::new(hits, 7);
        let before: Vec<String> = results.hits.iter().map(|hit| hit.id().to_string()).collect();
        let late = vec![
            Hit { entry: Arc::new(Entry::new("anna", Kind::Place, "Anna Berg")), matched: None, learned: false },
            Hit { entry: Arc::new(Entry::new("server:ane", Kind::Place, "Ane Ågård")), matched: None, learned: false },
        ];
        let added = results.append(late);
        assert_eq!(ids(&added), ["server:ane"]);
        assert_eq!(ids(&results.hits[..2]), before.iter().map(String::as_str).collect::<Vec<_>>(), "nothing above moved");
        assert_eq!(results.hits.len(), 3);
        assert_eq!(results.generation, 7);
        assert!(results.contains("server:ane"));
    }

    #[test]
    fn the_tier_shows_in_the_hit() {
        let hits = Ranker::new(&Store::new(), at(0)).rank(&Query::parse("dr"), &[place("d", "Design review")]);
        assert_eq!(hits[0].matched.as_ref().map(|matched| matched.tier), Some(Tier::Prefix));
        assert_eq!(hits[0].highlights(), [0..1, 7..8]);
    }
}
