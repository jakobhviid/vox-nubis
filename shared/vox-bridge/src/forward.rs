//! Forward… on the Mac (ROADMAP.md, M3, step 8; SPEC.md, "Forwarding"): the conversations a message may go to, and
//! forwarding it to one or more of them with an optional note.
//!
//! **The rules are the core's** (`vox_core::forward`): which conversations are offered and in what order (favourites,
//! then the most recent, archived ones last; with a search, ranked as Go To ranks, with what Go To learned on this
//! Mac), what a message forwards (its files, shared from the account's files, and its text quoted under its author),
//! the note going first, and the outcome in words.

use std::sync::Arc;

use vox_core::forward::{self, Forwarded};

use crate::account::Account;
use crate::conversations::ConversationRow;
use crate::failure::FailureKind;
use crate::timeline::{locked, Conversation};
use crate::{cancellable, BridgeError};

/// What forwarding did, in words: the conversations it reached in one sentence (none where it reached none), and each
/// one it could not reach with why.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ForwardOutcome {
    pub said: Option<String>,
    pub problems: Vec<String>,
    /// How many conversations it reached, for the log.
    pub reached: u32,
}

/// What Forward… says as its sheet opens for a message: the words for the files that will not go (`None` when every
/// one goes), and whether anything goes at all, so the sheet says why at once and Forward stays dim with nothing to
/// send.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ForwardPreview {
    pub withheld: Option<String>,
    pub sends: bool,
}

impl From<&Forwarded> for ForwardPreview {
    fn from(forwarded: &Forwarded) -> Self {
        Self { withheld: forwarded.withheld_words(), sends: !forwarded.is_empty() }
    }
}

#[uniffi::export]
impl Account {
    /// The conversations a message from `from` may be forwarded to, for what is typed (`filter`; empty for all), in
    /// the core's order.
    pub fn forward_targets(&self, from: String, filter: String) -> Vec<ConversationRow> {
        // The message's account's conversations: Talk forwards within one server (`crate::app`).
        let from = match self.route(from) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.forward_targets(token, filter),
        };
        let list = self.driver.list();
        let account = self.driver.session().map(|session| session.account.key()).unwrap_or_default();
        let targets = self.palette.with_learned(|learned| forward::targets(list.all(), &from, &filter, learned, &account).into_iter().cloned().collect::<Vec<_>>());
        self.rows(&targets)
    }
}

#[uniffi::export]
impl Conversation {
    /// Forwards message `id` to each conversation of `targets` in turn, with `note` (empty for none) first. One that
    /// fails does not stop the rest; each conversation forwarded to is stale after (the store fetches it).
    pub async fn forward(&self, id: i64, targets: Vec<String>, note: String) -> Result<ForwardOutcome, BridgeError> {
        self.forward_part(id, None, targets, note).await
    }

    /// What forwarding message `id` would leave out, said as Forward…'s sheet opens ([`ForwardPreview`]): a message
    /// the timeline holds or the thread pane fetched. One no longer held anywhere sends nothing and says nothing.
    pub fn forward_preview(&self, id: i64) -> ForwardPreview {
        let message = locked(&self.inner.shown).message(id);
        message.map_or(ForwardPreview { withheld: None, sends: false }, |message| ForwardPreview::from(&Forwarded::of(&message)))
    }

    /// A message dragged onto another conversation's row: all of it as Forward… sends it, or with `file` (its id)
    /// that one file alone, dragged from its card (DESIGN.md, "Drag and drop": a bubble that is only a file).
    pub async fn pass_on(&self, id: i64, file: Option<String>, target: String) -> Result<ForwardOutcome, BridgeError> {
        if vox_core::store::ConversationKey::token_of(&target) == self.inner.token {
            return Ok(ForwardOutcome { said: None, problems: Vec::new(), reached: 0 });
        }
        self.forward_part(id, file, vec![target], String::new()).await
    }
}

impl Conversation {
    async fn forward_part(&self, id: i64, file: Option<String>, targets: Vec<String>, note: String) -> Result<ForwardOutcome, BridgeError> {
        let message = locked(&self.inner.shown).message(id);
        let Some(message) = message else { return Err(BridgeError::Failed { reason: String::new(), kind: FailureKind::NotFound }) };
        let forwarded = match file {
            None => Forwarded::of(&message),
            Some(file) => Forwarded::files(message.files().into_iter().filter(|candidate| candidate.id == file)),
        };
        if forwarded.is_empty() {
            // A file its owner did not let be shared on is said so, not sent.
            return Ok(ForwardOutcome { said: None, problems: forwarded.withheld_words().into_iter().collect(), reached: 0 });
        }
        let inner = Arc::clone(&self.inner);
        // Swift's names to this account's tokens: the targets are the message's account's (`crate::app`).
        let named: Vec<(String, String)> = targets
            .into_iter()
            .map(|named| vox_core::store::ConversationKey::token_of(&named).to_string())
            .map(|token| {
                let name = inner.account.conversation(&token).map(|conversation| conversation.display_name).unwrap_or_default();
                (token, name)
            })
            .collect();
        let author = message.actor_display_name.clone();
        let (client, sent) = (inner.session.client.clone(), forwarded.clone());
        let tokens: Vec<String> = named.iter().map(|(token, _)| token.clone()).collect();
        let (reached, failures) = cancellable(None, async move { Ok(forward::send_each(&client, &named, &author, &sent, Some(note.as_str())).await) }).await?;
        inner.account.list_touched();
        // Each conversation forwarded to is stale: the store fetches a few alone, or one list for more.
        for token in &tokens {
            inner.account.stale(token);
        }
        let (said, problems) = forward::said(&forwarded, &reached, &failures);
        Ok(ForwardOutcome { said, problems, reached: reached.len() as u32 })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::rich::FileRef;

    #[test]
    fn the_sheet_says_a_withheld_file_as_it_opens() {
        let withheld = FileRef { id: "43".into(), name: "Talk recording.mp3".into(), path: "Talk/Talk recording.mp3".into(), permissions: Some(1), ..FileRef::default() };
        let own = FileRef { id: "44".into(), name: "notes.pdf".into(), path: "Talk/notes.pdf".into(), permissions: Some(27), ..FileRef::default() };
        let alone = ForwardPreview::from(&Forwarded::files([withheld.clone()]));
        assert_eq!(alone, ForwardPreview { withheld: Some("Talk recording.mp3 was not shared: its owner does not let it be shared.".into()), sends: false });
        let mixed = ForwardPreview::from(&Forwarded::files([own.clone(), withheld]));
        assert!(mixed.sends && mixed.withheld.is_some(), "the rest goes, and the left out file is said");
        assert_eq!(ForwardPreview::from(&Forwarded::files([own])), ForwardPreview { withheld: None, sends: true });
    }
}
