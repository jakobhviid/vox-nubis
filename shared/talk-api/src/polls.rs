//! Polls (Talk's poll API, v1; capability `talk-polls`, drafts `talk-polls-drafts` and `edit-draft-poll`).
//!
//! Creating a poll posts it: a `comment` whose text is `{object}`, a `talk-poll` object with the poll's id
//! ([`crate::chat::Message::poll_id`]). Votes arrive as `poll_voted` system messages without a parent, so a poll is
//! fetched again to show its new state; closing posts `poll_closed`.
//!
//! **What a poll shows depends on who asks.** In a public poll (`resultMode` 0) the votes and voters appear only
//! once the account has voted, or the poll is closed; in a hidden one (1) only once it is closed, and then without
//! who voted for what. Before that `votes` is `[]` and `numVoters` 0, whatever others did.

use crate::IntentTicket;
use crate::chat::BASE;
use crate::ocs;
use crate::serde_lenient::{map_or_empty, EachOrSkip};
use crate::{Client, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

impl Client {
    /// Posts a poll, or keeps it as a draft for the account (not posted).
    pub async fn create_poll(&self, ticket: &IntentTicket, token: &str, poll: &NewPoll) -> Result<Poll> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/poll/{token}"))?.json(poll);
        let made = ocs::send(request, "making a poll").await?.data;
        if !poll.draft {
            self.wrote(crate::Writing::Posted { token });
        }
        Ok(made)
    }

    /// Changes a draft (capability `edit-draft-poll`). `poll.draft` is ignored: it stays a draft.
    pub async fn edit_draft_poll(&self, ticket: &IntentTicket, token: &str, poll_id: i64, poll: &NewPoll) -> Result<Poll> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/poll/{token}/draft/{poll_id}"))?.json(poll);
        Ok(ocs::send(request, "editing a draft poll").await?.data)
    }

    /// The conversation's draft polls (moderators').
    pub async fn draft_polls(&self, token: &str) -> Result<Vec<Poll>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/poll/{token}/drafts"))?;
        Ok(ocs::send::<EachOrSkip<_>>(request, "draft polls").await?.data.0)
    }

    /// A poll as the account may see it now.
    pub async fn poll(&self, token: &str, poll_id: i64) -> Result<Poll> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/poll/{token}/{poll_id}"))?;
        Ok(ocs::send(request, "a poll").await?.data)
    }

    /// Votes, by option index (from 0); replaces an earlier vote. More than `maxVotes` options is refused (400,
    /// `options`). Answers the poll as it is after.
    pub async fn vote_poll(&self, ticket: &IntentTicket, token: &str, poll_id: i64, option_ids: &[u32]) -> Result<Poll> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{BASE}/poll/{token}/{poll_id}"))?
            .json(&serde_json::json!({ "optionIds": option_ids }));
        Ok(ocs::send(request, "voting").await?.data)
    }

    /// Closes a poll (its author or a moderator). Answers it closed, with its results; a draft is deleted this way,
    /// and answers `None`.
    pub async fn close_poll(&self, ticket: &IntentTicket, token: &str, poll_id: i64) -> Result<Option<Poll>> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/poll/{token}/{poll_id}"))?;
        Ok(ocs::send(request, "closing a poll").await?.data)
    }
}

/// A poll to make.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NewPoll {
    pub question: String,
    pub options: Vec<String>,
    pub result_mode: PollResultMode,
    /// How many options one may vote for; `0` for any number.
    pub max_votes: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub draft: bool,
    /// Posts it into a thread (capability `threads`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<i64>,
}

/// Whether votes show as they come or only when the poll closes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub enum PollResultMode {
    /// Results show to whoever voted, with who voted for what.
    #[default]
    Public,
    /// Results show when it closes, as counts only.
    Hidden,
}

impl From<u8> for PollResultMode {
    fn from(value: u8) -> Self {
        if value == 1 {
            Self::Hidden
        } else {
            Self::Public
        }
    }
}

impl From<PollResultMode> for u8 {
    fn from(value: PollResultMode) -> Self {
        match value {
            PollResultMode::Public => 0,
            PollResultMode::Hidden => 1,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(from = "u8")]
pub enum PollStatus {
    Open,
    Closed,
    Draft,
}

impl From<u8> for PollStatus {
    fn from(value: u8) -> Self {
        match value {
            1 => Self::Closed,
            2 => Self::Draft,
            _ => Self::Open,
        }
    }
}

/// A poll, as the account may see it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Poll {
    pub id: i64,
    pub question: String,
    pub options: Vec<String>,
    pub actor_type: String,
    pub actor_id: String,
    #[serde(default)]
    pub actor_display_name: String,
    pub status: PollStatus,
    pub result_mode: PollResultMode,
    pub max_votes: u32,
    /// Votes by `option-<index>`, when the account may see them; `[]` before.
    #[serde(default, deserialize_with = "map_or_empty")]
    pub votes: BTreeMap<String, u32>,
    #[serde(default)]
    pub num_voters: Option<u32>,
    /// The options the account voted for.
    #[serde(default)]
    pub voted_self: Vec<u32>,
    /// Who voted for what: public polls, once closed.
    #[serde(default)]
    pub details: Vec<PollVote>,
}

impl Poll {
    /// The votes for an option, by index, when they are known.
    pub fn votes_for(&self, option: usize) -> u32 {
        self.votes.get(&format!("option-{option}")).copied().unwrap_or(0)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PollVote {
    pub actor_type: String,
    pub actor_id: String,
    #[serde(default)]
    pub actor_display_name: String,
    pub option_id: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_poll_before_and_after_votes() {
        let fresh: Poll = serde_json::from_str(
            r#"{"id":1,"question":"Tea or coffee?","options":["Tea","Coffee","Water"],"actorType":"users",
            "actorId":"alice","actorDisplayName":"Alice","status":0,"resultMode":0,"maxVotes":1,"votes":[],
            "numVoters":0,"votedSelf":[]}"#,
        )
        .unwrap();
        assert!(fresh.votes.is_empty() && fresh.status == PollStatus::Open);
        let closed: Poll = serde_json::from_str(
            r#"{"id":1,"question":"Q","options":["Tea","Coffee"],"actorType":"users","actorId":"alice",
            "status":1,"resultMode":0,"maxVotes":1,"votes":{"option-1":1},"numVoters":1,
            "details":[{"actorType":"users","actorId":"bob","actorDisplayName":"Bob","optionId":1}],"votedSelf":[]}"#,
        )
        .unwrap();
        assert_eq!((closed.votes_for(0), closed.votes_for(1)), (0, 1));
        assert_eq!(closed.details[0].actor_id, "bob");
        let draft: Poll = serde_json::from_str(
            r#"{"id":2,"question":"Draft?","options":["A","B"],"actorType":"users","actorId":"alice","status":2,"resultMode":1,"maxVotes":0}"#,
        )
        .unwrap();
        assert_eq!((draft.status, draft.result_mode), (PollStatus::Draft, PollResultMode::Hidden));
    }

    #[test]
    fn a_new_poll_serialises_as_talk_wants() {
        let poll = NewPoll { question: "Q".into(), options: vec!["A".into()], max_votes: 1, ..Default::default() };
        assert_eq!(serde_json::to_string(&poll).unwrap(), r#"{"question":"Q","options":["A"],"resultMode":0,"maxVotes":1}"#);
    }
}
