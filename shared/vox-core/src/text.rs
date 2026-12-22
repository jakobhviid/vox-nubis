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
    use super::markdown_plain;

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
