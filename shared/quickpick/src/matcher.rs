//! Matching (docs/palette.md, "Matching"): what typed text matches in an entry, how well, in coarse tiers, and which
//! letters to mark.
//!
//! - Each word typed must match, in any order: "review design" finds "Design review".
//! - The tiers, best first: the whole title ([`Tier::Exact`]); its start or its initials, "dnd" for "Do Not Disturb"
//!   ([`Tier::Prefix`]); the start of a word, for every word typed ([`Tier::WordStart`]); anywhere in a word
//!   ([`Tier::Substring`]), for words of three letters or more; and last the letters in order, "dsgn" for "Design" ([`Tier::Subsequence`]), from three
//!   letters and from the start of a word, so a short text does not match everything. No typo tolerance.
//! - An alias or a keyword matches only as the start of its words, never as scattered letters, a step below the same
//!   match on the title ([`Tier::ExactAlias`], ...).
//! - Extra terms (a conversation's members) match only for two words or more that do not all fall on one term, so
//!   "anna bo" finds the conversation with Anna and Bo, while "anna" alone does not bring every group Anna is in.

use crate::entry::Candidate;
use crate::fold::{fold, is_word, Folded};
use std::ops::Range;

/// How well an entry matches, best first. An alias's tier sits just below the title's same match.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    Exact,
    ExactAlias,
    Prefix,
    PrefixAlias,
    WordStart,
    WordStartAlias,
    Substring,
    Subsequence,
}

impl Tier {
    /// The tier as a number to sort by, in steps of two per coarse tier, so an entry one tier lower
    /// ([`crate::Entry::rank_offset`]) lands on the next coarse tier's place.
    pub fn rank(self) -> u8 {
        match self {
            Tier::Exact => 0,
            Tier::ExactAlias => 1,
            Tier::Prefix => 2,
            Tier::PrefixAlias => 3,
            Tier::WordStart => 4,
            Tier::WordStartAlias => 5,
            Tier::Substring => 6,
            Tier::Subsequence => 8,
        }
    }

    fn alias(self) -> Tier {
        match self {
            Tier::Exact => Tier::ExactAlias,
            Tier::Prefix => Tier::PrefixAlias,
            Tier::WordStart => Tier::WordStartAlias,
            other => other,
        }
    }
}

/// What made an entry match, for the row's "why" line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    Title,
    /// The other title ([`crate::Entry::other_title`]): the English one in a translated app.
    OtherTitle,
    Alias(usize),
    Keyword(usize),
    /// These extra terms ([`crate::Entry::terms`]), by index: the members the words found.
    Terms(Vec<usize>),
}

/// A match: its tier, a finer score within the tier (higher is better), the title's letters to mark (char ranges in
/// the original title) and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub tier: Tier,
    pub score: u32,
    pub highlights: Vec<Range<usize>>,
    pub why: Why,
}

/// Typed text, folded once and matched against many entries.
#[derive(Clone, Debug, Default)]
pub struct Pattern {
    words: Vec<Vec<char>>,
    /// The words joined by single spaces.
    whole: Vec<char>,
    /// The words run together, for the subsequence.
    compact: Vec<char>,
}

impl Pattern {
    pub fn new(text: &str) -> Self {
        let folded = fold(text);
        let words: Vec<Vec<char>> = folded.normal().split(|character| *character == ' ').filter(|word| !word.is_empty()).map(<[char]>::to_vec).collect();
        let whole = words.join(&' ');
        let compact = words.concat();
        Pattern { words, whole, compact }
    }

    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// The folded text, words joined by single spaces: the key a pick is learned under.
    pub fn key(&self) -> String {
        self.whole.iter().collect()
    }

    /// How `candidate` matches, or `None`.
    pub fn matches(&self, candidate: &Candidate) -> Option<Match> {
        if self.is_empty() {
            return None;
        }
        let mut best = self.text(&candidate.title).map(|(tier, score, ranges)| Match {
            tier,
            score,
            highlights: candidate.title.original_ranges(&ranges),
            why: Why::Title,
        });
        if let Some(other) = &candidate.other_title {
            if let Some((tier, score, _)) = self.text(other) {
                consider(&mut best, Match { tier, score, highlights: Vec::new(), why: Why::OtherTitle });
            }
        }
        if best.as_ref().is_some_and(|best| best.tier == Tier::Exact) {
            return best;
        }
        for (index, alias) in candidate.aliases.iter().enumerate() {
            if let Some((tier, score)) = self.alias(alias) {
                consider(&mut best, Match { tier: tier.alias(), score, highlights: Vec::new(), why: Why::Alias(index) });
            }
        }
        for (index, keyword) in candidate.keywords.iter().enumerate() {
            if let Some((tier, score)) = self.alias(keyword) {
                consider(&mut best, Match { tier: tier.alias(), score, highlights: Vec::new(), why: Why::Keyword(index) });
            }
        }
        if best.as_ref().is_none_or(|best| best.tier > Tier::WordStartAlias) {
            if let Some(found) = self.terms(candidate) {
                consider(&mut best, found);
            }
        }
        best
    }

    /// Where the words typed are in a longer text (a message): every word must be found, at the start of a word of
    /// the text, or anywhere with `anywhere` (the server's excerpts, which it matched anywhere). Each place each word
    /// is found, as the original's char ranges, in order; `None` when a word is missing.
    pub fn find(&self, text: &Folded, anywhere: bool) -> Option<Vec<Range<usize>>> {
        if self.is_empty() {
            return None;
        }
        let chars = text.chars();
        let mut found: Vec<Range<usize>> = Vec::new();
        for word in &self.words {
            let before = found.len();
            let mut start = 0;
            while start + word.len() <= chars.len() {
                if (anywhere || text.starts_word(start)) && chars[start..].starts_with(word) {
                    found.push(start..start + word.len());
                    start += word.len();
                } else {
                    start += 1;
                }
            }
            if found.len() == before {
                return None;
            }
        }
        Some(text.original_ranges(&found))
    }

    /// How the pattern matches a title: its tier, score and folded ranges.
    fn text(&self, title: &Folded) -> Option<(Tier, u32, Vec<Range<usize>>)> {
        let chars = title.chars();
        let normal = title.normal();
        let length_penalty = (chars.len() as u32).min(200);
        if normal == self.whole {
            return Some((Tier::Exact, 10_000 - length_penalty, vec![0..chars.len()]));
        }
        // The start of the title: the whole text typed, with its spaces where the title has them.
        if let Some(end) = prefix_end(chars, &self.whole) {
            return Some((Tier::Prefix, 10_000 - length_penalty, vec![0..end]));
        }
        // The initials, all of them or their start, from two letters.
        let initials = title.initials();
        if self.words.len() == 1 && self.compact.len() >= 2 && initials.starts_with(&self.compact) {
            let ranges: Vec<Range<usize>> = title.word_starts().take(self.compact.len()).map(|start| start..start + 1).collect();
            let full = initials.len() == self.compact.len();
            return Some((Tier::Prefix, 9_000 - length_penalty + if full { 500 } else { 0 }, ranges));
        }
        if let Some(ranges) = self.word_starts(title) {
            let first = ranges.iter().map(|range| range.start).min().unwrap_or(0) as u32;
            let ordered = ranges.windows(2).all(|pair| pair[0].start < pair[1].start);
            let score = 10_000 - length_penalty - (first * 4).min(2_000) + if ordered { 300 } else { 0 };
            return Some((Tier::WordStart, score, ranges));
        }
        if let Some(ranges) = self.substrings(chars) {
            let first = ranges.iter().map(|range| range.start).min().unwrap_or(0) as u32;
            return Some((Tier::Substring, 10_000 - length_penalty - (first * 4).min(2_000), ranges));
        }
        self.subsequence(title).map(|(score, ranges)| (Tier::Subsequence, score.saturating_sub(length_penalty), ranges))
    }

    /// Every word typed at the start of a different word of the title, the longest placed first.
    fn word_starts(&self, title: &Folded) -> Option<Vec<Range<usize>>> {
        let chars = title.chars();
        let starts: Vec<usize> = title.word_starts().collect();
        let mut used = vec![false; starts.len()];
        let mut order: Vec<usize> = (0..self.words.len()).collect();
        order.sort_by_key(|index| std::cmp::Reverse(self.words[*index].len()));
        let mut ranges = vec![0..0; self.words.len()];
        for index in order {
            let word = &self.words[index];
            let slot = starts.iter().enumerate().position(|(slot, start)| !used[slot] && chars[*start..].starts_with(word))?;
            used[slot] = true;
            ranges[index] = starts[slot]..starts[slot] + word.len();
        }
        Some(ranges)
    }

    /// Every word typed somewhere in the title, without overlapping, the longest placed first. Each word needs three
    /// letters, so one or two letters do not match inside every title.
    fn substrings(&self, chars: &[char]) -> Option<Vec<Range<usize>>> {
        if self.words.iter().any(|word| word.len() < 3) {
            return None;
        }
        let mut order: Vec<usize> = (0..self.words.len()).collect();
        order.sort_by_key(|index| std::cmp::Reverse(self.words[*index].len()));
        let mut ranges: Vec<Range<usize>> = vec![0..0; self.words.len()];
        let mut taken: Vec<Range<usize>> = Vec::new();
        for index in order {
            let word = &self.words[index];
            let found = (0..chars.len().saturating_sub(word.len() - 1))
                .find(|start| chars[*start..].starts_with(word) && !taken.iter().any(|range| *start < range.end && range.start < start + word.len()))?;
            taken.push(found..found + word.len());
            ranges[index] = found..found + word.len();
        }
        Some(ranges)
    }

    /// The letters typed, in order, from the start of a word; three letters at least. They may be scattered within
    /// a word, but go on in a later word only at its start: "dsgnrv" finds "Design review", while "jens" does not
    /// find "Jürgen Größe" (j, en in Jürgen, then the s of Größe's middle). The score favours letters that run
    /// together.
    fn subsequence(&self, title: &Folded) -> Option<(u32, Vec<Range<usize>>)> {
        if self.compact.len() < 3 {
            return None;
        }
        let chars = title.chars();
        let starts: Vec<usize> = title.word_starts().collect();
        // Where the word holding `at` ends: the next word's start, or the title's end.
        let word_end = |at: usize| starts.iter().copied().find(|start| *start > at).unwrap_or(chars.len());
        let mut best: Option<(u32, Vec<Range<usize>>)> = None;
        for start in starts.iter().copied().filter(|start| chars[*start] == self.compact[0]) {
            let mut ranges: Vec<Range<usize>> = vec![start..start + 1];
            let mut position = start + 1;
            let mut found = true;
            for wanted in &self.compact[1..] {
                let end = word_end(position - 1);
                let in_word = chars[position..end].iter().position(|character| character == wanted).map(|offset| position + offset);
                let next_word = || starts.iter().copied().find(|start| *start >= end && chars[*start] == *wanted);
                match in_word.or_else(next_word) {
                    Some(at) => {
                        match ranges.last_mut() {
                            Some(last) if last.end == at => last.end = at + 1,
                            _ => ranges.push(at..at + 1),
                        }
                        position = at + 1;
                    }
                    None => {
                        found = false;
                        break;
                    }
                }
            }
            if !found {
                continue;
            }
            let runs = ranges.len() as u32;
            let score = 5_000u32.saturating_sub(runs * 100).saturating_sub(start as u32 * 4);
            if best.as_ref().is_none_or(|(best, _)| score > *best) {
                best = Some((score, ranges));
            }
        }
        best
    }

    /// How the pattern matches an alias or keyword: as the alias, its start, or the starts of its words only.
    fn alias(&self, alias: &Folded) -> Option<(Tier, u32)> {
        let normal = alias.normal();
        let length_penalty = (normal.len() as u32).min(200);
        if normal == self.whole {
            Some((Tier::Exact, 10_000 - length_penalty))
        } else if normal.starts_with(&self.whole) {
            Some((Tier::Prefix, 10_000 - length_penalty))
        } else if self.word_starts(alias).is_some() {
            Some((Tier::WordStart, 10_000 - length_penalty))
        } else {
            None
        }
    }

    /// Two words or more, each at the start of a word of the title or of an extra term, not all on one term: the
    /// word-start tier's alias step, with the terms that matched.
    fn terms(&self, candidate: &Candidate) -> Option<Match> {
        if self.words.len() < 2 || candidate.terms.is_empty() {
            return None;
        }
        let title_starts: Vec<usize> = candidate.title.word_starts().collect();
        let mut title_used = vec![false; title_starts.len()];
        let mut title_ranges = Vec::new();
        let mut used_terms: Vec<usize> = Vec::new();
        let mut words_on_terms = 0;
        for word in &self.words {
            let chars = candidate.title.chars();
            if let Some(slot) = title_starts.iter().enumerate().position(|(slot, start)| !title_used[slot] && chars[*start..].starts_with(word)) {
                title_used[slot] = true;
                title_ranges.push(title_starts[slot]..title_starts[slot] + word.len());
                continue;
            }
            // A term not used yet comes first, so "anna bo" takes two people before both words land on one.
            let fits = |term: &Folded| term.word_starts().any(|start| term.chars()[start..].starts_with(word));
            let term = (0..candidate.terms.len())
                .filter(|index| fits(&candidate.terms[*index]))
                .min_by_key(|index| used_terms.contains(index))?;
            if !used_terms.contains(&term) {
                used_terms.push(term);
            }
            words_on_terms += 1;
        }
        let all_on_one_term = used_terms.len() == 1 && words_on_terms == self.words.len();
        if used_terms.is_empty() || all_on_one_term {
            return None;
        }
        let length_penalty = (candidate.title.len() as u32).min(200);
        Some(Match {
            tier: Tier::WordStartAlias,
            score: 9_000 - length_penalty + title_ranges.len() as u32 * 100,
            highlights: candidate.title.original_ranges(&title_ranges),
            why: Why::Terms(used_terms),
        })
    }
}

/// Where `whole` ends in `chars`, when the title starts with it: the title's spaces and punctuation count as one
/// space, so "do not" is the start of "Do-Not Disturb".
fn prefix_end(chars: &[char], whole: &[char]) -> Option<usize> {
    let mut position = 0;
    // Leading spaces and punctuation in the title are skipped.
    while position < chars.len() && !is_word(chars[position]) {
        position += 1;
    }
    for next in whole {
        if *next == ' ' {
            let gap_start = position;
            while position < chars.len() && !is_word(chars[position]) {
                position += 1;
            }
            if position == gap_start {
                return None;
            }
            continue;
        }
        if chars.get(position) != Some(next) {
            return None;
        }
        position += 1;
    }
    Some(position)
}

fn consider(best: &mut Option<Match>, found: Match) {
    let better = match best {
        None => true,
        Some(current) => (found.tier, std::cmp::Reverse(found.score)) < (current.tier, std::cmp::Reverse(current.score)),
    };
    if better {
        *best = Some(found);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entry::{Entry, Kind};

    fn entry(title: &str) -> Entry {
        Entry::new(format!("id:{title}"), Kind::Place, title)
    }

    fn tier(text: &str, entry: Entry) -> Option<Tier> {
        Pattern::new(text).matches(&Candidate::new(entry)).map(|found| found.tier)
    }

    #[test]
    fn words_are_found_in_a_message_at_word_starts_or_anywhere() {
        let text = fold("The budget for Århus, and the Budgets after");
        // Every occurrence, at the start of a word, folded: "aarhus" finds "Århus".
        assert_eq!(Pattern::new("budget").find(&text, false), Some(vec![4..10, 30..36]));
        assert_eq!(Pattern::new("aarhus budget").find(&text, false), Some(vec![4..10, 15..20, 30..36]));
        // Inside a word only with `anywhere`.
        assert_eq!(Pattern::new("udget").find(&text, false), None);
        assert_eq!(Pattern::new("udget").find(&text, true), Some(vec![5..10, 31..36]));
        // Every word must be there.
        assert_eq!(Pattern::new("budget oslo").find(&text, false), None);
        assert_eq!(Pattern::new("").find(&text, false), None);
    }

    fn marked(text: &str, title: &str) -> Vec<String> {
        let found = Pattern::new(text).matches(&Candidate::new(entry(title))).expect("matches");
        let chars: Vec<char> = title.chars().collect();
        found.highlights.iter().map(|range| chars[range.clone()].iter().collect()).collect()
    }

    #[test]
    fn the_tiers() {
        assert_eq!(tier("design review", entry("Design Review")), Some(Tier::Exact));
        assert_eq!(tier("des", entry("Design review")), Some(Tier::Prefix));
        assert_eq!(tier("design r", entry("Design review")), Some(Tier::Prefix));
        assert_eq!(tier("dr", entry("Design review")), Some(Tier::Prefix), "initials");
        assert_eq!(tier("dnd", entry("Do Not Disturb")), Some(Tier::Prefix));
        assert_eq!(tier("rev", entry("Design review")), Some(Tier::WordStart));
        assert_eq!(tier("review design", entry("Design review")), Some(Tier::WordStart), "any order");
        assert_eq!(tier("sign", entry("Design review")), Some(Tier::Substring));
        assert_eq!(tier("es", entry("Design review")), None, "two letters do not match inside a word");
        assert_eq!(tier("de", entry("Design review")), Some(Tier::Prefix), "two letters still match at the start");
        assert_eq!(tier("dsgn", entry("Design review")), Some(Tier::Subsequence));
        assert_eq!(tier("sgn", entry("Design review")), None, "a subsequence starts a word");
        assert_eq!(tier("dsgnrv", entry("Design review")), Some(Tier::Subsequence), "and goes on at a word's start");
        assert_eq!(tier("jens", entry("Jürgen Größe")), None, "not in a later word's middle");
        assert_eq!(tier("karo", entry("Keyboard Shortcuts")), None);
        assert_eq!(tier("aarhus", entry("Ærø sommerhus")), None);
        assert_eq!(tier("ds", entry("Design review")), None, "and has three letters");
        assert_eq!(tier("desing", entry("Design review")), None, "no typo tolerance");
        assert_eq!(tier("review review", entry("Design review")), None, "each word needs a word of its own");
    }

    #[test]
    fn danish_and_german_names() {
        assert_eq!(tier("soren", entry("Søren Kierkegaard")), Some(Tier::Prefix));
        assert_eq!(tier("soeren", entry("Søren Kierkegaard")), Some(Tier::Prefix));
        assert_eq!(tier("søren", entry("Soeren Kierkegaard")), Some(Tier::Prefix));
        assert_eq!(tier("aarhus", entry("Århus kontoret")), Some(Tier::Prefix));
        assert_eq!(tier("århus", entry("Aarhus kontoret")), Some(Tier::Prefix));
        assert_eq!(tier("aero", entry("Ærø færgen")), Some(Tier::Prefix));
        assert_eq!(tier("faergen", entry("Ærø færgen")), Some(Tier::WordStart));
        assert_eq!(tier("mueller", entry("Jürgen Müller")), Some(Tier::WordStart));
        assert_eq!(tier("muller", entry("Jürgen Müller")), Some(Tier::WordStart));
        assert_eq!(tier("gross", entry("Anke Groß")), Some(Tier::WordStart));
        assert_eq!(tier("jm", entry("Jürgen Müller")), Some(Tier::Prefix));
        assert_eq!(marked("mue", "Jürgen Müller"), ["Mü"]);
        assert_eq!(marked("aar", "Århus"), ["År"]);
        assert_eq!(marked("so", "Søren"), ["Sø"]);
    }

    #[test]
    fn the_marked_letters() {
        assert_eq!(marked("review des", "Design review"), ["Des", "review"]);
        assert_eq!(marked("dr", "Design review"), ["D", "r"]);
        assert_eq!(marked("dsgn", "Design review"), ["D", "s", "gn"]);
    }

    #[test]
    fn aliases_match_at_word_starts_only_a_step_below_the_title() {
        let delete = Entry::new("cmd:delete", Kind::Command, "Delete Conversation…").aliases(["trash", "remove"]);
        assert_eq!(tier("trash", delete.clone()), Some(Tier::ExactAlias));
        assert_eq!(tier("tra", delete.clone()), Some(Tier::PrefixAlias));
        assert_eq!(tier("rash", delete.clone()), None, "never inside an alias");
        assert_eq!(tier("rmv", delete.clone()), None, "never scattered letters");
        assert_eq!(tier("del", delete), Some(Tier::Prefix), "the title first");
        let hang_up = Entry::new("cmd:leave-call", Kind::Command, "Leave Call").aliases(["hang up"]);
        assert_eq!(tier("up", hang_up), Some(Tier::WordStartAlias));
        let found = Pattern::new("trash").matches(&Candidate::new(Entry::new("cmd:delete", Kind::Command, "Delete").aliases(["trash"]))).unwrap();
        assert!(found.highlights.is_empty(), "the title is shown, not the alias");
        assert_eq!(found.why, Why::Alias(0));
    }

    #[test]
    fn the_other_title_matches_as_the_title_does() {
        let translated = Entry::new("cmd:dnd", Kind::Command, "Forstyr ikke").other_title("Do Not Disturb");
        assert_eq!(tier("dnd", translated.clone()), Some(Tier::Prefix));
        assert_eq!(tier("forst", translated.clone()), Some(Tier::Prefix));
        let found = Pattern::new("disturb").matches(&Candidate::new(translated)).unwrap();
        assert_eq!((found.tier, found.why), (Tier::WordStart, Why::OtherTitle));
    }

    #[test]
    fn two_names_find_the_conversation_with_both() {
        let group = Entry::new("conv:x", Kind::Place, "Planning").terms(["Anna Berg", "Bo Jensen", "Carl Holm"]);
        assert_eq!(tier("anna", group.clone()), None, "one name does not bring every group");
        assert_eq!(tier("anna berg", group.clone()), None, "nor does one person's whole name");
        let found = Pattern::new("anna bo").matches(&Candidate::new(group.clone())).unwrap();
        assert_eq!((found.tier, found.why), (Tier::WordStartAlias, Why::Terms(vec![0, 1])));
        assert_eq!(tier("plan carl", group.clone()), Some(Tier::WordStartAlias), "the name and a member");
        assert_eq!(tier("anna dora", group), None, "every word must match");
    }
}
