//! The log an agent reads (`get_log`): the app's recent lines, the newest last, with what must never reach an agent
//! taken out ([`redact`]). Linux keeps its lines here ([`keep`]): what every crate of ours writes through the `log`
//! facade, at info and above ([`install`]), and what else reaches its standard error while AI agents are on (GLib's,
//! GTK's, GStreamer's). The Mac reads its own from the unified log and passes them through [`text`].
//!
//! Vox Nubis logs no message texts, so a sensitive conversation's messages are never in it; its token is replaced,
//! and so is anything shaped like a secret: an app password, a long key, an `Authorization` header's value, a
//! password in a URL or after `password=`.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many lines are kept.
pub const LINES_KEPT: usize = 2000;
/// The longest line kept, in characters: a longer one is cut.
const LINE_LONGEST: usize = 2000;
/// What stands for a secret taken out.
const SECRET: &str = "[secret]";
/// What stands for a sensitive conversation's token.
const HIDDEN: &str = "[hidden]";

static LINES: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());

/// Keeps a line the app logged, with the time it came (UTC), the oldest going past [`LINES_KEPT`].
pub fn keep(line: &str) {
    let line: String = line.trim_end().chars().take(LINE_LONGEST).collect();
    if line.trim().is_empty() {
        return;
    }
    let line = format!("{} {line}", clock(SystemTime::now()));
    let mut lines = LINES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if lines.len() >= LINES_KEPT {
        lines.pop_front();
    }
    lines.push_back(line);
}

/// The time of day of `now` in UTC, to the millisecond: `15:04:19.250`.
fn clock(now: SystemTime) -> String {
    let since = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since.as_secs() % 86_400;
    format!("{:02}:{:02}:{:02}.{:03}", seconds / 3600, seconds / 60 % 60, seconds % 60, since.subsec_millis())
}

/// The crates whose info lines are kept: ours. Other crates (WebRTC's, the HTTP client's) speak at info of every
/// step, so only their warnings and errors are.
fn ours(target: &str) -> bool {
    ["vox", "talk_api", "quickpick"].iter().any(|prefix| target.starts_with(prefix))
}

/// The `log` facade where the platform has no log of its own to read back (Linux): each line at info and above (our
/// crates'; other crates' warnings and errors) kept in the ring with its level and module, and passed to `write` as
/// `vox-nubis: ...` with its end of line, the standard error's form.
struct Facade {
    write: Box<dyn Fn(&str) + Send + Sync>,
}

impl log::Log for Facade {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= log::Level::Warn || (metadata.level() <= log::Level::Info && ours(metadata.target()))
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let words = record.args().to_string();
        keep(&format!("{} {}: {words}", record.level(), record.target()));
        (self.write)(&format!("vox-nubis: {words}\n"));
    }

    fn flush(&self) {}
}

/// Installs the facade ([`Facade`]) as the process's logger, once, before anything logs: `write` writes a line to the
/// standard error. False where a logger was installed already.
pub fn install(write: impl Fn(&str) + Send + Sync + 'static) -> bool {
    let installed = log::set_boxed_logger(Box::new(Facade { write: Box::new(write) })).is_ok();
    if installed {
        log::set_max_level(log::LevelFilter::Info);
    }
    installed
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

/// A line on the account's event for the log, as the Mac's app logs each: what happened, never a title or a
/// message's words (a token, where one is named, is taken out for a sensitive conversation when an agent reads it).
/// None for a list that changed with nothing gone, which comes with every refresh, and for the account's status,
/// which comes with every fetch of it.
pub fn account_event(event: &crate::driver::AccountEvent) -> Option<String> {
    use crate::driver::AccountEvent;
    Some(match event {
        AccountEvent::Connected => "account: connected".to_owned(),
        AccountEvent::SignInNeeded => "account: sign-in needed".to_owned(),
        AccountEvent::CredentialNotKept { reason } => format!("account: the credential was not kept: {reason}"),
        AccountEvent::ConnectFailed => "account: connecting failed, tried again by itself".to_owned(),
        AccountEvent::UntrustedCertificate(certificate) => format!("account: the certificate of {} is not trusted", certificate.host),
        AccountEvent::ListCertificateUntrusted(certificate) => format!("account: the list was refused at the certificate of {}", certificate.host),
        AccountEvent::PushCertificateUntrusted(certificate) => format!("account: Client Push's certificate of {} is not trusted", certificate.host),
        AccountEvent::Banner(banner) => format!("account: banner {}", banner.map_or("none".to_owned(), |banner| format!("{banner:?}"))),
        AccountEvent::ListUpdated { removed, call_over } if removed.is_empty() && call_over.is_none() => return None,
        AccountEvent::ListUpdated { removed, call_over } => {
            format!("account: the list changed, {} gone{}", removed.len(), if call_over.is_some() { ", this client's call over" } else { "" })
        }
        AccountEvent::SignedOutByServer => "account: signed out by the server".to_owned(),
        AccountEvent::Post(posting) => format!("notifications: {} to post, sound {}", posting.posted.len(), posting.sound),
        AccountEvent::Withdraw(ids) => format!("notifications: {} to withdraw", ids.len()),
        AccountEvent::Ring { conversation, audible } => format!("a call rings in {}, aloud {audible}", conversation.token),
        AccountEvent::CallOver { token, missed } => format!("the call in {token} is over{}", if missed.is_some() { ", missed" } else { "" }),
        AccountEvent::RingStopped { token, why } => format!("the ring in {token} stopped: {why:?}"),
        // Told with every fetch of the status, every half minute: too often for a line each.
        AccountEvent::OwnStatus { .. } => return None,
        AccountEvent::LeaveAnswered { notice, .. } => format!("call: a leave told again was answered{}", if notice.is_some() { ", told" } else { "" }),
        AccountEvent::UnarchiveDefaultGiven => "the default for Unarchive on New Messages was given".to_owned(),
        AccountEvent::UnarchiveDefaultAsk => "the default for Unarchive on New Messages is asked about: the account has archived conversations".to_owned(),
    })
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
        assert!(text(&kept(), 1, &[]).ends_with(" a kept line with [secret]"));
    }

    #[test]
    fn each_line_kept_says_when_and_the_facade_keeps_our_info_lines() {
        assert_eq!(clock(UNIX_EPOCH + std::time::Duration::from_millis(86_400_000 * 3 + 54_259_250)), "15:04:19.250");
        let facade = Facade { write: Box::new(|_| {}) };
        let info = |target| log::Metadata::builder().level(log::Level::Info).target(target).build();
        let warn = |target| log::Metadata::builder().level(log::Level::Warn).target(target).build();
        let debug = log::Metadata::builder().level(log::Level::Debug).target("vox_core").build();
        use log::Log;
        assert!(facade.enabled(&info("vox_core::updates")) && facade.enabled(&info("talk_api::ocs")) && facade.enabled(&info("vox_nubis")));
        assert!(!facade.enabled(&info("webrtc_ice::agent")) && facade.enabled(&warn("webrtc_ice::agent")));
        assert!(!facade.enabled(&debug));
        facade.log(&log::Record::builder().level(log::Level::Info).target("vox_core::updates").args(format_args!("Client Push connected")).build());
        let last = kept().into_iter().rev().find(|line| line.contains("Client Push connected")).unwrap();
        assert!(last.ends_with(" INFO vox_core::updates: Client Push connected"), "{last}");
        assert_eq!(last.as_bytes()[2], b':', "{last}");
    }
}
