//! The log an agent reads (`get_log`): the app's recent lines, the newest last, with what must never reach an agent
//! taken out ([`redact`]). Linux keeps its lines here as it writes them ([`keep`]); the Mac reads its own from the
//! unified log and passes them through [`text`].
//!
//! Vox Nubis logs no message texts, so a sensitive conversation's messages are never in it; its token is replaced,
//! and so is anything shaped like a secret: an app password, a long key, an `Authorization` header's value, a
//! password in a URL or after `password=`.

use std::collections::VecDeque;
use std::sync::Mutex;

/// How many lines are kept.
pub const LINES_KEPT: usize = 2000;
/// The longest line kept, in characters: a longer one is cut.
const LINE_LONGEST: usize = 2000;
/// What stands for a secret taken out.
const SECRET: &str = "[secret]";
/// What stands for a sensitive conversation's token.
const HIDDEN: &str = "[hidden]";

static LINES: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// Keeps a line the app logged, the oldest going past [`LINES_KEPT`].
pub fn keep(line: &str) {
    let line: String = line.trim_end().chars().take(LINE_LONGEST).collect();
    if line.is_empty() {
        return;
    }
    let mut lines = LINES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if lines.len() >= LINES_KEPT {
        lines.pop_front();
    }
    lines.push_back(line);
}

/// The lines kept, the oldest first, as they were logged: [`text`] makes the answer from them.
pub fn kept() -> Vec<String> {
    LINES.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().cloned().collect()
}

/// `get_log`'s answer from `lines`, the newest last: the last `count`, redacted, with a line on what it is.
pub fn text(lines: &[String], count: usize, hidden: &[String]) -> String {
    let skip = lines.len().saturating_sub(count);
    let shown: Vec<String> = lines.iter().skip(skip).map(|line| redact(line, hidden)).collect();
    if shown.is_empty() {
        return "Vox Nubis has logged nothing in this run.".to_owned();
    }
    format!("Vox Nubis's log in this run, the newest last ({} lines; secrets and sensitive conversations' tokens left out):\n{}", shown.len(), shown.join("\n"))
}

/// A line with every secret in it, and every token in `hidden`, replaced.
pub fn redact(line: &str, hidden: &[String]) -> String {
    let mut line = line.to_owned();
    for token in hidden.iter().filter(|token| token.len() >= 4) {
        line = line.replace(token.as_str(), HIDDEN);
    }
    let line = after_markers(&line);
    let line = url_passwords(&line);
    words(&line)
}

/// `Authorization: ...` to the line's end; `password=`, `token=` and `secret=` (and JSON's `"password":"`) to the next
/// space, comma, quote or `&`; `Bearer ` to the next space.
fn after_markers(line: &str) -> String {
    let lower = line.to_ascii_lowercase();
    if let Some(at) = lower.find("authorization:") {
        return format!("{}{SECRET}", &line[..at + "authorization:".len() + usize::from(line[at + "authorization:".len()..].starts_with(' '))]);
    }
    let mut result = String::with_capacity(line.len());
    let mut rest = 0;
    let mut cuts: Vec<(usize, usize)> = Vec::new();
    for marker in ["password=", "password:", "token=", "secret=", "bearer ", "\"password\":\"", "\"token\":\""] {
        let mut from = 0;
        while let Some(found) = lower[from..].find(marker) {
            let start = from + found + marker.len();
            let end = line[start..].find(|letter: char| letter.is_whitespace() || matches!(letter, ',' | '"' | '\'' | '&' | ')' | ';')).map_or(line.len(), |length| start + length);
            if end > start {
                cuts.push((start, end));
            }
            from = end.max(start);
        }
    }
    cuts.sort_unstable();
    for (start, end) in cuts {
        if start < rest {
            continue;
        }
        result.push_str(&line[rest..start]);
        result.push_str(SECRET);
        rest = end;
    }
    result.push_str(&line[rest..]);
    result
}

/// `scheme://user:password@host`: the password.
fn url_passwords(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut rest = 0;
    let mut from = 0;
    while let Some(found) = line[from..].find("://") {
        let start = from + found + 3;
        let authority_end = line[start..].find(|letter: char| letter == '/' || letter.is_whitespace()).map_or(line.len(), |length| start + length);
        let authority = &line[start..authority_end];
        if let (Some(at), Some(colon)) = (authority.rfind('@'), authority.find(':')) {
            if colon < at {
                result.push_str(&line[rest..start + colon + 1]);
                result.push_str(SECRET);
                rest = start + at;
            }
        }
        from = authority_end.max(start);
    }
    result.push_str(&line[rest..]);
    result
}

/// Words shaped like secrets: an app password as Nextcloud makes it (five groups of five letters and digits joined by
/// hyphens), and any run of 32 letters and digits or more (Login Flow's app passwords, keys, hashes).
fn words(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut word = String::new();
    let flush = |word: &mut String, result: &mut String| {
        if looks_secret(word) {
            result.push_str(SECRET);
        } else {
            result.push_str(word);
        }
        word.clear();
    };
    for letter in line.chars() {
        if letter.is_ascii_alphanumeric() || letter == '-' || letter == '_' {
            word.push(letter);
        } else {
            flush(&mut word, &mut result);
            result.push(letter);
        }
    }
    flush(&mut word, &mut result);
    result
}

fn looks_secret(word: &str) -> bool {
    let groups: Vec<&str> = word.split('-').collect();
    let app_password = groups.len() == 5 && groups.iter().all(|group| group.len() == 5 && group.chars().all(|letter| letter.is_ascii_alphanumeric()));
    let long = word.split(['-', '_']).any(|part| part.len() >= 32 && part.chars().all(|letter| letter.is_ascii_alphanumeric()));
    app_password || long
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_and_sensitive_tokens_never_reach_an_agent() {
        let hidden = vec!["hr7kq2xp".to_owned()];
        let lines = [
            ("signed in with ABCDE-12345-fghij-67890-KLMNO", "signed in with [secret]"),
            ("login flow: appPassword ZXCvbnmASDFghjkQWERtyuiop1234567890abcdEFGH done", "login flow: appPassword [secret] done"),
            ("request with Authorization: Basic YW5uOnNlY3JldA==", "request with Authorization: [secret]"),
            ("GET https://ann:hunter2@cloud.example.com/ocs/v2.php", "GET https://ann:[secret]@cloud.example.com/ocs/v2.php"),
            ("form password=hunter2&user=ann", "form password=[secret]&user=ann"),
            ("{\"token\":\"abcdef\",\"x\":1}", "{\"token\":\"[secret]\",\"x\":1}"),
            ("timeline: opened hr7kq2xp at 41", "timeline: opened [hidden] at 41"),
            ("call: joined design1 with 3 people", "call: joined design1 with 3 people"),
        ];
        for (line, redacted) in lines {
            assert_eq!(redact(line, &hidden), redacted, "{line}");
        }
    }

    #[test]
    fn the_log_is_the_newest_lines_with_a_word_on_what_it_is() {
        let lines: Vec<String> = (0..5).map(|line| format!("line {line}")).collect();
        let answer = text(&lines, 2, &[]);
        assert!(answer.ends_with("line 3\nline 4"), "{answer}");
        assert!(answer.contains("2 lines"));
        assert_eq!(text(&[], 10, &[]), "Vox Nubis has logged nothing in this run.");
        keep("a kept line with ABCDE-12345-fghij-67890-KLMNO\n");
        keep("   ");
        assert!(text(&kept(), 1, &[]).ends_with("\na kept line with [secret]"));
    }
}
