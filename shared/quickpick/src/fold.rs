//! Folding (docs/palette.md, "Matching"): text made comparable whatever its case, accents, width or second spelling,
//! with a map back to the original's characters for the highlight.
//!
//! Each character is decomposed for compatibility (Unicode NFKD, which also folds width: "Ａ" is "A"), its marks are
//! dropped and it is lowercased, so "Café" folds to "cafe" and "Müller" to "muller". A small table takes the letters
//! that do not decompose (`æ`, `ø`, `ß`, `ł`, ...), and the second spellings fold to the same letters: `ae`, `oe`,
//! `ue` and `aa` inside a word fold to their first letter, as `æ`, `ø`/`ö`, `ü` and `å` do. So "Aarhus" and "Århus"
//! both fold to "arhus", "Mueller" and "Müller" to "muller", and "Soeren" and "Søren" to "soren"; the query is folded
//! the same way, so typing the letter itself matches it too. Apostrophes are dropped ("O'Brien" is "obrien", with
//! "brien" a word of its own).

use unicode_normalization::char::{decompose_compatible, is_combining_mark};

/// Text folded for matching.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Folded {
    chars: Vec<char>,
    /// For each folded character, the original characters it stands for, as a range of char indices.
    origin: Vec<(u32, u32)>,
    /// Whether each folded character starts a word: after a space or punctuation, after an apostrophe, or a capital
    /// after a small letter ("MacBook").
    starts: Vec<bool>,
}

/// The letters NFKD leaves whole, by what they fold to (docs/palette.md, "Matching"). Extended per language when a
/// translator asks.
fn table(letter: char, out: &mut dyn FnMut(char)) {
    match letter {
        // æ is "ae", which folds to "a" (below); œ and ø are "oe", folding to "o".
        'æ' => out('a'),
        'œ' | 'ø' => out('o'),
        'ß' => {
            out('s');
            out('s');
        }
        'þ' => {
            out('t');
            out('h');
        }
        'ł' => out('l'),
        'đ' | 'ð' => out('d'),
        'ı' => out('i'),
        other => out(other),
    }
}

fn is_apostrophe(character: char) -> bool {
    matches!(character, '\'' | '\u{2019}' | '\u{02BC}')
}

/// Whether a folded character belongs to a word.
pub(crate) fn is_word(character: char) -> bool {
    character.is_alphanumeric()
}

/// Folds `text` (module docs).
pub fn fold(text: &str) -> Folded {
    let mut chars = Vec::with_capacity(text.len());
    let mut origin = Vec::with_capacity(text.len());
    let mut starts = Vec::with_capacity(text.len());
    let mut previous: Option<char> = None;
    let mut after_apostrophe = false;
    for (index, character) in text.chars().enumerate() {
        let index = index as u32;
        if is_apostrophe(character) {
            after_apostrophe = true;
            previous = Some(character);
            continue;
        }
        let camel = character.is_uppercase() && previous.is_some_and(char::is_lowercase);
        let mut first = true;
        let mut push = |folded: char| {
            let word = is_word(folded);
            let start = first && word && (chars.last().is_none_or(|last: &char| !is_word(*last)) || camel || after_apostrophe);
            chars.push(folded);
            origin.push((index, index + 1));
            starts.push(start);
            first = false;
        };
        decompose_compatible(character, |decomposed| {
            if is_combining_mark(decomposed) {
                return;
            }
            for lower in decomposed.to_lowercase() {
                table(lower, &mut push);
            }
        });
        after_apostrophe = false;
        previous = Some(character);
    }
    collapse(Folded { chars, origin, starts })
}

/// Folds the second spellings inside a word (`ae`, `oe`, `ue`, `aa`) to their first letter.
fn collapse(folded: Folded) -> Folded {
    let Folded { chars, origin, starts } = folded;
    let mut out = Folded { chars: Vec::with_capacity(chars.len()), origin: Vec::with_capacity(chars.len()), starts: Vec::with_capacity(chars.len()) };
    let mut index = 0;
    while index < chars.len() {
        let pair = chars.get(index + 1).filter(|_| !starts[index + 1]).copied();
        let folds = matches!((chars[index], pair), ('a', Some('e')) | ('o', Some('e')) | ('u', Some('e')) | ('a', Some('a')));
        out.chars.push(chars[index]);
        out.starts.push(starts[index]);
        if folds {
            out.origin.push((origin[index].0, origin[index + 1].1));
            index += 2;
        } else {
            out.origin.push(origin[index]);
            index += 1;
        }
    }
    out
}

impl Folded {
    /// The folded characters.
    pub fn chars(&self) -> &[char] {
        &self.chars
    }

    /// The folded text, as a string.
    pub fn as_string(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn len(&self) -> usize {
        self.chars.len()
    }

    pub fn is_empty(&self) -> bool {
        self.chars.is_empty()
    }

    /// Whether the folded character at `index` starts a word.
    pub fn starts_word(&self, index: usize) -> bool {
        self.starts.get(index).copied().unwrap_or(false)
    }

    /// The positions where words start.
    pub fn word_starts(&self) -> impl Iterator<Item = usize> + '_ {
        self.starts.iter().enumerate().filter(|(_, start)| **start).map(|(index, _)| index)
    }

    /// The words, each as its folded characters: runs of word characters, split at each word start too.
    pub fn words(&self) -> Vec<&[char]> {
        let mut words = Vec::new();
        let mut begin: Option<usize> = None;
        for (index, character) in self.chars.iter().enumerate() {
            let word = is_word(*character);
            if let Some(start) = begin {
                if !word || self.starts[index] {
                    words.push(&self.chars[start..index]);
                    begin = None;
                }
            }
            if word && begin.is_none() {
                begin = Some(index);
            }
        }
        if let Some(start) = begin {
            words.push(&self.chars[start..]);
        }
        words
    }

    /// The text with every run of spaces and punctuation as one space, trimmed: what "the whole title" is compared as.
    pub fn normal(&self) -> Vec<char> {
        let mut normal = Vec::with_capacity(self.chars.len());
        for character in &self.chars {
            if is_word(*character) {
                normal.push(*character);
            } else if normal.last().is_some_and(|last: &char| *last != ' ') {
                normal.push(' ');
            }
        }
        if normal.last() == Some(&' ') {
            normal.pop();
        }
        normal
    }

    /// The first letter of each word ("dnd" for "Do Not Disturb").
    pub fn initials(&self) -> Vec<char> {
        self.word_starts().map(|index| self.chars[index]).collect()
    }

    /// The original's char ranges for folded ranges, merged where they touch.
    pub fn original_ranges(&self, folded: &[std::ops::Range<usize>]) -> Vec<std::ops::Range<usize>> {
        let mut ranges: Vec<std::ops::Range<usize>> = folded
            .iter()
            .filter(|range| range.start < range.end && range.end <= self.origin.len())
            .map(|range| self.origin[range.start].0 as usize..self.origin[range.end - 1].1 as usize)
            .collect();
        ranges.sort_by_key(|range| range.start);
        let mut merged: Vec<std::ops::Range<usize>> = Vec::with_capacity(ranges.len());
        for range in ranges {
            match merged.last_mut() {
                Some(last) if range.start <= last.end => last.end = last.end.max(range.end),
                _ => merged.push(range),
            }
        }
        merged
    }
}

/// Char ranges in `text` as byte ranges, for toolkits that mark text by bytes (Pango).
pub fn byte_ranges(text: &str, ranges: &[std::ops::Range<usize>]) -> Vec<std::ops::Range<usize>> {
    let offsets: Vec<usize> = text.char_indices().map(|(offset, _)| offset).chain(std::iter::once(text.len())).collect();
    ranges
        .iter()
        .filter(|range| range.end < offsets.len() && range.start < range.end)
        .map(|range| offsets[range.start]..offsets[range.end])
        .collect()
}

/// Char ranges in `text` as UTF-16 ranges, for toolkits that count in UTF-16 (Swift's `NSString`).
pub fn utf16_ranges(text: &str, ranges: &[std::ops::Range<usize>]) -> Vec<std::ops::Range<usize>> {
    let mut offsets = Vec::with_capacity(text.len() + 1);
    let mut offset = 0;
    for character in text.chars() {
        offsets.push(offset);
        offset += character.len_utf16();
    }
    offsets.push(offset);
    ranges
        .iter()
        .filter(|range| range.end < offsets.len() && range.start < range.end)
        .map(|range| offsets[range.start]..offsets[range.end])
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folded(text: &str) -> String {
        fold(text).as_string()
    }

    #[test]
    fn case_accents_and_width_fold() {
        assert_eq!(folded("Café"), "cafe");
        assert_eq!(folded("ＡＢＣ"), "abc");
        assert_eq!(folded("İstanbul"), "istanbul");
        assert_eq!(folded("Łódź"), "lodz");
    }

    #[test]
    fn danish_and_german_letters_meet_their_second_spellings() {
        for (one, other) in [
            ("Århus", "Aarhus"),
            ("Søren", "Soeren"),
            ("Søren", "Soren"),
            ("Mæhre", "Maehre"),
            ("Müller", "Mueller"),
            ("Müller", "Muller"),
            ("Jürgen Groß", "Juergen Gross"),
            ("Bjørn Ærø", "Bjoern Aeroe"),
            ("Öberg", "Oeberg"),
        ] {
            assert_eq!(folded(one), folded(other), "{one} and {other}");
        }
    }

    #[test]
    fn word_starts_come_from_spaces_punctuation_case_and_apostrophes() {
        let text = fold("Design review, MacBook O'Brien");
        let words: Vec<String> = text.words().iter().map(|word| word.iter().collect()).collect();
        assert_eq!(words, ["design", "review", "mac", "book", "o", "brien"]);
        assert_eq!(text.initials().iter().collect::<String>(), "drmbob");
        assert_eq!(fold("  Do -- Not   Disturb ").normal().iter().collect::<String>(), "do not disturb");
    }

    #[test]
    fn a_second_spelling_does_not_cross_a_word() {
        assert_eq!(folded("Mia Andersen"), "mia andersen");
        assert_eq!(fold("MariaEva").initials(), ['m', 'e']);
    }

    #[test]
    fn ranges_map_back_to_the_original() {
        let text = fold("Århus Müller");
        // "arhus" is folded 0..5; "mul" is folded 6..9.
        assert_eq!(text.original_ranges(&[0..5, 6..9]), [0..5, 6..9]);
        let text = fold("Aarhus");
        assert_eq!(text.as_string(), "arhus");
        assert_eq!(text.original_ranges(&[0..1]), [0..2], "the folded a stands for both");
        let text = fold("Groß");
        assert_eq!(text.original_ranges(&[3..5]), [3..4], "both s stand for ß");
        assert_eq!(byte_ranges("Århus", &[0..2]), [0..3]);
        assert_eq!(utf16_ranges("😀ab", &[1..2]), [2..3]);
    }
}
