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
        drafts.save("alice@cloud", "abc", &Draft { text: "half a thought".into(), reply_to: None });
        assert_eq!(drafts.load("alice@cloud", "abc").unwrap().text, "half a thought");
        drafts.save("alice@cloud", "abc", &Draft { text: "  ".into(), reply_to: None });
        assert!(drafts.load("alice@cloud", "abc").is_none());
    }
}
