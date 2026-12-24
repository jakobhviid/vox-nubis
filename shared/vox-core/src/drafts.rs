//! What is typed and not sent: kept per conversation, through a closed window and a crash (PRINCIPLES.md, 1).
//! Where it is kept is each platform's ([`DraftStore`]): a file in the user's data folder, say.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

/// A draft: the text, and the message it replies to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub text: String,
    pub reply_to: Option<i64>,
    /// The message replied to as the reply bar names it, its author and the start of its text ("Alice: the
    /// text"), so the bar says it again before that message is loaded, or where it is older than those loaded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_label: Option<String>,
    /// With `reply_to`, a private reply's group conversation, where the message it answers is
    /// (`composer::Reply::from`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_from: Option<String>,
    /// The mentions in the text, with the names their tokens show, so an app that draws mentions as tokens draws
    /// them again (`composer::parts_of`). Linux's composer keeps mentions as text and leaves this empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<DraftMention>,
}

/// A mention in a draft: its text as sent (`@id`) and the name its token shows.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DraftMention {
    pub text: String,
    pub name: String,
}

/// The reply bar's name for a message: its author and its text on one line, at most `REPLY_LABEL_CHARS` characters
/// of it.
pub fn reply_label(author: &str, text: &str) -> String {
    const REPLY_LABEL_CHARS: usize = 120;
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut short: String = line.chars().take(REPLY_LABEL_CHARS).collect();
    if short.len() < line.len() {
        short.push('…');
    }
    format!("{author}: {short}")
}

impl Draft {
    pub fn is_empty(&self) -> bool {
        self.text.trim().is_empty() && self.reply_to.is_none()
    }
}

/// Where drafts are kept. Saving an empty draft removes it.
pub trait DraftStore: Send + Sync {
    fn load(&self, account: &str, token: &str) -> Option<Draft>;
    fn save(&self, account: &str, token: &str, draft: &Draft);
}

/// Drafts in memory: for tests, and for an app that keeps them elsewhere.
#[derive(Default)]
pub struct MemoryDrafts {
    drafts: Mutex<HashMap<(String, String), Draft>>,
}

impl DraftStore for MemoryDrafts {
    fn load(&self, account: &str, token: &str) -> Option<Draft> {
        self.drafts.lock().expect("not poisoned").get(&(account.to_string(), token.to_string())).cloned()
    }

    fn save(&self, account: &str, token: &str, draft: &Draft) {
        let mut drafts = self.drafts.lock().expect("not poisoned");
        let key = (account.to_string(), token.to_string());
        if draft.is_empty() {
            drafts.remove(&key);
        } else {
            drafts.insert(key, draft.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_draft_is_removed() {
        let drafts = MemoryDrafts::default();
        drafts.save("alice@cloud", "abc", &Draft { text: "half a thought".into(), ..Draft::default() });
        assert_eq!(drafts.load("alice@cloud", "abc").unwrap().text, "half a thought");
        drafts.save("alice@cloud", "abc", &Draft { text: "  ".into(), ..Draft::default() });
        assert!(drafts.load("alice@cloud", "abc").is_none());
    }

    #[test]
    fn a_reply_keeps_its_label_and_older_drafts_still_read() {
        assert_eq!(reply_label("Bob", "line one\n  line two"), "Bob: line one line two");
        assert_eq!(reply_label("Bob", &"a".repeat(200)), format!("Bob: {}…", "a".repeat(120)));
        let older: Draft = serde_json::from_str(r#"{"text":"hi","reply_to":5}"#).unwrap();
        assert_eq!((older.reply_to, older.reply_label), (Some(5), None));
        let plain = serde_json::to_string(&Draft { text: "x".into(), ..Draft::default() }).unwrap();
        assert!(!plain.contains("reply_label") && !plain.contains("mentions"), "{plain}");
    }
}
