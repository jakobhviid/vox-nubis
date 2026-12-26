//! Polls on the Mac (ROADMAP.md, M3, step 8; docs/mac-design.md, "Polls"): a poll as the account may
//! see it, voting and changing one's vote, ending it, and making one, as Linux's poll dialogs do.
//!
//! **The rules are the core's** (`vox_core::polls`): what shows when (results once voted in a public poll, or once
//! ended; who voted only in a public one), whether a choice is one the server takes, who may end it, and what a new
//! poll needs. A refusal the core finds is said before asking the server; a failure comes back in the core's words
//! (`crate::failure::worded`).

use talk_api::IntentTicket;
use talk_api::polls::Poll;
use vox_core::failure::Action;
use vox_core::polls;

use crate::account::Account;
use crate::details::ready_session;
use crate::failure::worded;
use crate::scheduled::refused;
use crate::{cancellable, BridgeError};

/// One of a poll's options, with its result where it shows.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PollOption {
    pub index: u32,
    pub text: String,
    pub votes: u32,
    /// Of the voters, from 0 to 1.
    pub share: f32,
    pub voted_self: bool,
    /// "2 votes · 50%", where the results show.
    pub result_line: Option<String>,
    /// Who picked it, by name: a public poll's results only.
    pub voters: Vec<String>,
}

/// A poll as the account may see it now.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PollDetails {
    pub id: i64,
    pub question: String,
    /// "By Alice · Pick one".
    pub byline: String,
    pub options: Vec<PollOption>,
    pub results_visible: bool,
    /// Open: a choice may be sent, and sent again to change it.
    pub can_vote: bool,
    /// Its author or a moderator, while it is open.
    pub can_close: bool,
    /// How many options may be picked; none for any number.
    pub max_choices: Option<u32>,
    /// "2 people voted", where the results show.
    pub voters_line: Option<String>,
    /// Results show when it ends, as counts only.
    pub anonymous: bool,
    pub closed: bool,
    /// The account voted: Vote reads Change Vote.
    pub voted: bool,
}

impl PollDetails {
    fn of(poll: &Poll, author_or_moderator: bool) -> Self {
        let view = polls::view(poll, author_or_moderator);
        PollDetails {
            id: poll.id,
            question: poll.question.clone(),
            byline: polls::byline(poll, &view),
            options: view
                .options
                .iter()
                .map(|option| PollOption {
                    index: option.index,
                    text: option.text.clone(),
                    votes: option.votes,
                    share: option.share,
                    voted_self: option.voted_self,
                    result_line: view.results_visible.then(|| polls::result_line(option)),
                    voters: option.voters.clone(),
                })
                .collect(),
            results_visible: view.results_visible,
            can_vote: view.can_vote,
            can_close: view.can_close,
            max_choices: view.max_choices,
            voters_line: view.voters.map(polls::voters_line),
            anonymous: view.anonymous,
            closed: view.closed,
            voted: !poll.voted_self.is_empty(),
        }
    }
}

/// Why a new poll cannot be made as typed ("Give at least two options."), where it cannot: shown under the fields,
/// with Create Poll dimmed.
#[uniffi::export]
pub fn new_poll_refusal(question: String, options: Vec<String>) -> Option<String> {
    polls::new_poll(&question, &options, false, 0).err().map(|error| error.words().to_string())
}

impl Account {
    /// Whether the account may end `poll` in conversation `token`: its author, or a moderator there.
    fn author_or_moderator(&self, token: &str, poll: &Poll) -> bool {
        let own = self.driver.session().is_some_and(|session| poll.actor_type == "users" && poll.actor_id == session.account.user_id);
        own || self.driver.conversation(token).is_some_and(|conversation| conversation.participant_type.is_moderator())
    }
}

#[uniffi::export]
impl Account {
    /// A poll as the account may see it now.
    pub async fn poll(&self, token: String, poll_id: i64) -> Result<PollDetails, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.poll(token, poll_id)).await,
        };
        let session = ready_session(&self.driver).await?;
        let asked = token.clone();
        let poll = cancellable(None, async move { session.client.poll(&asked, poll_id).await.map_err(|error| worded(Action::ShowPoll, error)) }).await?;
        Ok(PollDetails::of(&poll, self.author_or_moderator(&token, &poll)))
    }

    /// Votes for `choice` (options by index), replacing an earlier vote. Checked as the server would first, against
    /// the poll as it is now (`vox_core::polls::check_choice`): a refusal comes back in the core's words, unsent.
    pub async fn vote(&self, token: String, poll_id: i64, choice: Vec<u32>) -> Result<PollDetails, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.vote(token, poll_id, choice)).await,
        };
        let session = ready_session(&self.driver).await?;
        let asked = token.clone();
        let poll = cancellable(None, async move {
            let poll = session.client.poll(&asked, poll_id).await.map_err(|error| worded(Action::Vote, error))?;
            polls::check_choice(&poll, &choice).map_err(|error| refused(&error.words()))?;
            session.client.vote_poll(&IntentTicket::person(), &asked, poll_id, &choice).await.map_err(|error| worded(Action::Vote, error))
        })
        .await?;
        log::info!("polls: voted for {} options", poll.voted_self.len());
        Ok(PollDetails::of(&poll, self.author_or_moderator(&token, &poll)))
    }

    /// Ends a poll (its author or a moderator): nobody votes any more, and its results show to everyone.
    pub async fn end_poll(&self, token: String, poll_id: i64) -> Result<PollDetails, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.end_poll(token, poll_id)).await,
        };
        let session = ready_session(&self.driver).await?;
        let asked = token.clone();
        let poll = cancellable(None, async move {
            match session.client.close_poll(&IntentTicket::person(), &asked, poll_id).await.map_err(|error| worded(Action::EndPoll, error))? {
                Some(poll) => Ok(poll),
                None => session.client.poll(&asked, poll_id).await.map_err(|error| worded(Action::ShowPoll, error)),
            }
        })
        .await?;
        log::info!("polls: ended a poll");
        Ok(PollDetails::of(&poll, self.author_or_moderator(&token, &poll)))
    }

    /// Makes a poll and posts it in the conversation: `anonymous` shows the results only when it ends, as counts;
    /// `max_votes` 0 for any number of choices. Refused before asking where the core refuses it
    /// ([`new_poll_refusal`]).
    pub async fn create_poll(&self, token: String, question: String, options: Vec<String>, anonymous: bool, max_votes: u32) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.create_poll(token, question, options, anonymous, max_votes)).await,
        };
        let poll = polls::new_poll(&question, &options, anonymous, max_votes).map_err(|error| refused(error.words()))?;
        let session = ready_session(&self.driver).await?;
        cancellable(None, async move { session.client.create_poll(&IntentTicket::person(), &token, &poll).await.map_err(|error| worded(Action::CreatePoll, error)) }).await?;
        log::info!("polls: made a poll with {} options", options.len());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll(json: serde_json::Value) -> Poll {
        let mut base = serde_json::json!({
            "id": 5, "question": "Lunch?", "options": ["Pizza", "Sushi"], "actorType": "users", "actorId": "alice",
            "actorDisplayName": "Alice", "status": 0, "resultMode": 0, "maxVotes": 1, "votes": [], "numVoters": 0, "votedSelf": []
        });
        for (key, value) in json.as_object().unwrap() {
            base[key] = value.clone();
        }
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn a_poll_before_voting_shows_no_results() {
        let details = PollDetails::of(&poll(serde_json::json!({})), false);
        assert_eq!(details.byline, "By Alice · Pick one");
        assert!(details.can_vote && !details.can_close && !details.results_visible && !details.voted);
        assert!(details.options.iter().all(|option| option.result_line.is_none()));
        assert_eq!(details.voters_line, None);
    }

    #[test]
    fn an_ended_public_poll_says_who_voted_for_what() {
        let ended = poll(serde_json::json!({
            "status": 1, "votes": {"option-0": 2}, "numVoters": 2, "votedSelf": [0],
            "details": [{"actorType": "users", "actorId": "bob", "actorDisplayName": "Bob", "optionId": 0},
                        {"actorType": "users", "actorId": "alice", "actorDisplayName": "Alice", "optionId": 0}]
        }));
        let details = PollDetails::of(&ended, true);
        assert!(details.closed && !details.can_vote && !details.can_close && details.voted);
        assert_eq!(details.options[0].result_line.as_deref(), Some("2 votes · 100%"));
        assert_eq!(details.options[0].voters, vec!["Bob", "Alice"]);
        assert_eq!(details.voters_line.as_deref(), Some("2 people voted"));
    }

    #[test]
    fn a_new_poll_is_refused_in_the_cores_words() {
        assert_eq!(new_poll_refusal("Q".into(), vec!["A".into(), " ".into()]).as_deref(), Some("Give at least two options."));
        assert_eq!(new_poll_refusal("Q".into(), vec!["A".into(), "B".into()]), None);
    }
}
