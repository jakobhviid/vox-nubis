//! A message's text where only plain text fits: a reply's quote, a line in a list. The Markdown Talk's messages use
//! is taken out (headings, list and quote markers, code fences, emphasis, links), leaving what it says.

/// The text without its Markdown, line by line: `## Title` is `Title`, `- item` and `1. item` are `item`, `> quoted`
/// is `quoted`, fences go, `**bold**`, `*italic*`, `_italic_`, `~~struck~~` and `` `code` `` lose their marks, and a
/// link `[text](address)` is its text. Blank lines go too; what is left keeps its line breaks.
pub fn markdown_plain(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.is_empty() || is_rule(trimmed) {
            continue;
        }
        let mut rest = trimmed;
        // Quote markers, possibly nested, then a heading's or a list's marker.
        while let Some(after) = rest.strip_prefix('>') {
            rest = after.trim_start();
        }
        let hashes = rest.chars().take_while(|character| *character == '#').count();
        if (1..=6).contains(&hashes) && rest[hashes..].starts_with(' ') {
            rest = rest[hashes..].trim_start();
        }
        for marker in ["- [ ] ", "- [x] ", "- ", "* ", "+ "] {
            if let Some(after) = rest.strip_prefix(marker) {
                rest = after;
                break;
            }
        }
        let digits = rest.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 && (rest[digits..].starts_with(". ") || rest[digits..].starts_with(") ")) {
            rest = &rest[digits + 2..];
        }
        // A table's row: its cells, apart.
        let cells;
        if rest.starts_with('|') && rest.ends_with('|') && rest.len() > 1 {
            cells = rest.trim_matches('|').split('|').map(str::trim).collect::<Vec<_>>().join("  ");
            rest = &cells;
        }
        let plain = inline_plain(rest);
        if !plain.trim().is_empty() {
            lines.push(plain);
        }
    }
    lines.join("\n")
}

/// How many emoji a text is, when it is nothing else (spaces aside): `Some(2)` for "👍🎉", `None` for "ok 👍" or an
/// empty text. A flag, a family joined by zero-width joiners, a skin tone or a keycap is one emoji, as it is drawn.
/// The app shows a message of one to three of them large, without a bubble (DESIGN.md, "The timeline").
pub fn emoji_count(text: &str) -> Option<usize> {
    let mut count = 0;
    // Whether the last character can take a joiner, a modifier or a selector; after a joiner, the next is joined.
    let (mut open, mut joining, mut lone_indicator) = (false, false, false);
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        let code = character as u32;
        if character.is_whitespace() {
            (open, joining, lone_indicator) = (false, false, false);
            continue;
        }
        match code {
            // Variation selectors, skin tones, the keycap, tags: part of the emoji before.
            0xFE0E | 0xFE0F | 0x1F3FB..=0x1F3FF | 0x20E3 | 0xE0020..=0xE007F if open => continue,
            0x200D if open => {
                joining = true;
                continue;
            }
            _ => {}
        }
        if joining {
            joining = false;
            if is_emoji(code) {
                continue;
            }
            return None;
        }
        // Regional indicators pair into a flag.
        if (0x1F1E6..=0x1F1FF).contains(&code) {
            if lone_indicator {
                lone_indicator = false;
                continue;
            }
            lone_indicator = true;
            open = true;
            count += 1;
            continue;
        }
        lone_indicator = false;
        let presented = matches!(characters.peek(), Some('\u{FE0F}') | Some('\u{20E3}'));
        if is_emoji(code) || (presented && is_text_emoji(code)) {
            open = true;
            count += 1;
        } else {
            return None;
        }
    }
    (count > 0).then_some(count)
}

/// Characters that are emoji by themselves.
fn is_emoji(code: u32) -> bool {
    matches!(code, 0x1F000..=0x1FAFF | 0x2600..=0x27BF | 0x2300..=0x23FF | 0x2B00..=0x2BFF | 0x3030 | 0x303D | 0x3297 | 0x3299)
}

/// Characters that are emoji only when a selector or a keycap follows: digits, `#`, `*`, arrows, `©`, `®`, `™`...
fn is_text_emoji(code: u32) -> bool {
    matches!(code, 0x23 | 0x2A | 0x30..=0x39 | 0xA9 | 0xAE | 0x203C | 0x2049 | 0x2122 | 0x2139 | 0x2194..=0x21AA | 0x24C2 | 0x25AA..=0x25FE | 0x2934 | 0x2935)
}

/// A thematic break (`---`, `***`) or a table's divider (`|---|---|`).
fn is_rule(line: &str) -> bool {
    let marks: String = line.chars().filter(|character| !character.is_whitespace()).collect();
    marks.len() >= 3 && (marks.chars().all(|character| character == '-') || marks.chars().all(|character| character == '*') || (marks.contains('-') && marks.chars().all(|character| matches!(character, '|' | '-' | ':'))))
}

/// One line's emphasis and links taken out. A delimiter without its partner stays, as in `2 * 3`.
fn inline_plain(line: &str) -> String {
    let mut text = links_plain(line);
    for delimiter in ["`", "**", "__", "~~", "*", "_"] {
        let mut out = String::new();
        let mut rest = text.as_str();
        while let Some(start) = rest.find(delimiter) {
            let after = &rest[start + delimiter.len()..];
            // `_` only marks emphasis at a word's edge, so snake_case stays.
            let edge = delimiter != "_" || rest[..start].chars().last().is_none_or(|before| !before.is_alphanumeric());
            match after.find(delimiter) {
                Some(end) if edge && end > 0 && !after[..end].starts_with(' ') && !after[..end].ends_with(' ') => {
                    out.push_str(&rest[..start]);
                    out.push_str(&after[..end]);
                    rest = &after[end + delimiter.len()..];
                }
                _ => {
                    out.push_str(&rest[..start + delimiter.len()]);
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        text = out;
    }
    text
}

/// `[text](address)` as its text; `![alt](address)` as its alt text.
fn links_plain(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find("](").map(|at| open + at) else { break };
        let Some(end) = rest[close + 2..].find(')').map(|at| close + 2 + at) else { break };
        let before = rest[..open].strip_suffix('!').unwrap_or(&rest[..open]);
        out.push_str(before);
        out.push_str(&rest[open + 1..close]);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::{emoji_count, markdown_plain};

    #[test]
    fn emoji_are_counted_as_drawn() {
        assert_eq!(emoji_count("👍"), Some(1));
        assert_eq!(emoji_count(" 👍🎉 ❤️ "), Some(3));
        // A family, a flag, a skin tone and a keycap are one each.
        assert_eq!(emoji_count("👨‍👩‍👧‍👦"), Some(1));
        assert_eq!(emoji_count("🇩🇰🇫🇷"), Some(2));
        assert_eq!(emoji_count("👍🏽"), Some(1));
        assert_eq!(emoji_count("1️⃣"), Some(1));
        assert_eq!(emoji_count("🏳️‍🌈"), Some(1));
        // Text with them, or text alone, is not.
        assert_eq!(emoji_count("ok 👍"), None);
        assert_eq!(emoji_count("1"), None);
        assert_eq!(emoji_count("→"), None);
        assert_eq!(emoji_count(""), None);
        assert_eq!(emoji_count("  "), None);
        assert_eq!(emoji_count("👍👍👍👍"), Some(4));
    }

    #[test]
    fn block_marks_go() {
        assert_eq!(markdown_plain("## 💭 Let the timeline breathe\n\nThe text."), "💭 Let the timeline breathe\nThe text.");
        assert_eq!(markdown_plain("- one\n* two\n+ three\n1. four\n12) five"), "one\ntwo\nthree\nfour\nfive");
        assert_eq!(markdown_plain("> quoted\n>> deeper\n- [x] done"), "quoted\ndeeper\ndone");
        assert_eq!(markdown_plain("```\nlet x = 1;\n```"), "let x = 1;");
        assert_eq!(markdown_plain("| Name | Count |\n|---|---|\n| apples | 3 |"), "Name  Count\napples  3");
        assert_eq!(markdown_plain("above\n---\nbelow"), "above\nbelow");
        assert_eq!(markdown_plain("#hashtag stays"), "#hashtag stays");
    }

    #[test]
    fn inline_marks_go() {
        assert_eq!(markdown_plain("a **b** *c* _d_ ~~e~~ `f`"), "a b c d e f");
        assert_eq!(markdown_plain("see [the docs](https://example.com) and ![a cat](cat.png)"), "see the docs and a cat");
        assert_eq!(markdown_plain("2 * 3 * 4 and snake_case_name"), "2 * 3 * 4 and snake_case_name");
        assert_eq!(markdown_plain("plain"), "plain");
    }
}
