//! A poll as the apps show it: what can be done with it now, its results when the account may see them, and whether
//! a choice is one the server will take.
//!
//! Results are visible once the poll is closed, or in a public poll once the account has voted: before that Talk
//! sends no votes at all ([`talk_api::polls`]). An option's share is of the voters, not of the votes, so in a poll
//! that takes several choices the shares add up to more than the whole, as each says how many picked it.

use talk_api::polls::{Poll, PollResultMode, PollStatus};

/// One option, with its result when visible.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionView {
    pub index: u32,
    pub text: String,
    pub votes: u32,
    /// Of the voters, from 0 to 1.
    pub share: f32,
    pub voted_self: bool,
}

/// What the apps show for a poll.
#[derive(Clone, Debug, PartialEq)]
pub struct PollView {
    pub options: Vec<OptionView>,
    pub results_visible: bool,
    pub can_vote: bool,
    /// The author or a moderator, while it is open (or a draft, which closing deletes).
    pub can_close: bool,
    pub voters: Option<u32>,
    /// How many options may be picked; `None` for any number.
    pub max_choices: Option<u32>,
}

/// The poll as the account sees it; `is_author_or_moderator` decides closing.
pub fn view(poll: &Poll, is_author_or_moderator: bool) -> PollView {
    let results_visible = poll.status == PollStatus::Closed || (poll.result_mode == PollResultMode::Public && !poll.voted_self.is_empty());
    let total_votes: u32 = poll.votes.values().sum();
    let voters = poll.num_voters.filter(|voters| *voters > 0);
    let base = voters.unwrap_or(total_votes);
    let options = poll
        .options
        .iter()
        .enumerate()
        .map(|(index, text)| {
            let votes = if results_visible { poll.votes_for(index) } else { 0 };
            OptionView {
                index: index as u32,
                text: text.clone(),
                votes,
                share: if base > 0 { votes as f32 / base as f32 } else { 0.0 },
                voted_self: poll.voted_self.contains(&(index as u32)),
            }
        })
        .collect();
    PollView {
        options,
        results_visible,
        can_vote: poll.status == PollStatus::Open,
        can_close: is_author_or_moderator && poll.status != PollStatus::Closed,
        voters: if results_visible { poll.num_voters } else { None },
        max_choices: (poll.max_votes > 0).then_some(poll.max_votes),
    }
}

/// Why a choice would be refused.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ChoiceError {
    #[error("the poll is not open")]
    NotOpen,
    #[error("nothing is picked")]
    Empty,
    #[error("an option is picked twice")]
    Repeated,
    #[error("option {0} is not in the poll")]
    Unknown(u32),
    #[error("at most {0} options may be picked")]
    TooMany(u32),
}

impl ChoiceError {
    /// What the poll's window says: why the vote was not sent, and what to do.
    pub fn words(&self) -> String {
        use crate::i18n::{fill, tr, tr_n};
        match self {
            // Translators: in a poll's window, after Vote, when the poll closed meanwhile.
            ChoiceError::NotOpen => tr("This poll is closed.").to_string(),
            // Translators: in a poll's window, after Vote with no option chosen.
            ChoiceError::Empty => tr("Choose an option to vote.").to_string(),
            // An option twice, or one that is not there: the window's own checks cannot make it; the poll changed.
            // Translators: in a poll's window, when the poll changed while it was open.
            ChoiceError::Repeated | ChoiceError::Unknown(_) => tr("The poll changed. Close it and open it again.").to_string(),
            // Translators: in a poll's window, after Vote with too many options chosen.
            ChoiceError::TooMany(most) => fill(tr_n("Choose at most {count} option.", "Choose at most {count} options.", u64::from(*most)), &[("count", most)]),
        }
    }
}

/// Checks a choice before it is sent, as the server would (it answers 400 `options` otherwise).
pub fn check_choice(poll: &Poll, choice: &[u32]) -> Result<(), ChoiceError> {
    if poll.status != PollStatus::Open {
        return Err(ChoiceError::NotOpen);
    }
    if choice.is_empty() {
        return Err(ChoiceError::Empty);
    }
    let mut seen = std::collections::BTreeSet::new();
    for option in choice {
        if *option as usize >= poll.options.len() {
            return Err(ChoiceError::Unknown(*option));
        }
        if !seen.insert(option) {
            return Err(ChoiceError::Repeated);
        }
    }
    if poll.max_votes > 0 && choice.len() as u32 > poll.max_votes {
        return Err(ChoiceError::TooMany(poll.max_votes));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn poll(status: u8, mode: u8, max_votes: u32, votes: serde_json::Value, voters: u32, voted_self: Vec<u32>) -> Poll {
        serde_json::from_value(serde_json::json!({
            "id": 1, "question": "Tea or coffee?", "options": ["Tea", "Coffee", "Water"], "actorType": "users",
            "actorId": "alice", "status": status, "resultMode": mode, "maxVotes": max_votes, "votes": votes,
            "numVoters": voters, "votedSelf": voted_self
        }))
        .unwrap()
    }

    #[test]
    fn a_refused_choice_is_said_in_words() {
        assert_eq!(ChoiceError::Empty.words(), "Choose an option to vote.");
        assert_eq!(ChoiceError::TooMany(2).words(), "Choose at most 2 options.");
        assert_eq!(ChoiceError::TooMany(1).words(), "Choose at most 1 option.");
        assert_eq!(ChoiceError::Unknown(7).words(), "The poll changed. Close it and open it again.");
    }

    #[test]
    fn results_show_after_voting_in_a_public_poll() {
        let before = view(&poll(0, 0, 1, serde_json::json!([]), 0, vec![]), false);
        assert!(!before.results_visible && before.can_vote && !before.can_close);
        assert!(before.options.iter().all(|option| option.votes == 0));
        let after = view(&poll(0, 0, 1, serde_json::json!({"option-1": 1, "option-0": 1}), 2, vec![1]), true);
        assert!(after.results_visible && after.can_close);
        assert_eq!(after.options[1].share, 0.5);
        assert!(after.options[1].voted_self && !after.options[0].voted_self);
    }

    #[test]
    fn hidden_polls_show_only_when_closed_and_shares_are_of_voters() {
        let open = view(&poll(0, 1, 0, serde_json::json!([]), 3, vec![0]), false);
        assert!(!open.results_visible && open.voters.is_none() && open.max_choices.is_none());
        let closed = view(&poll(1, 1, 0, serde_json::json!({"option-0": 2, "option-1": 2}), 2, vec![0]), false);
        assert!(closed.results_visible && !closed.can_vote);
        assert_eq!((closed.options[0].share, closed.options[1].share), (1.0, 1.0));
    }

    #[test]
    fn choices_are_checked_as_the_server_would() {
        let single = poll(0, 0, 1, serde_json::json!([]), 0, vec![]);
        assert_eq!(check_choice(&single, &[1]), Ok(()));
        assert_eq!(check_choice(&single, &[0, 1]), Err(ChoiceError::TooMany(1)));
        assert_eq!(check_choice(&single, &[]), Err(ChoiceError::Empty));
        assert_eq!(check_choice(&single, &[3]), Err(ChoiceError::Unknown(3)));
        let any = poll(0, 0, 0, serde_json::json!([]), 0, vec![]);
        assert_eq!(check_choice(&any, &[0, 1, 2]), Ok(()));
        assert_eq!(check_choice(&any, &[1, 1]), Err(ChoiceError::Repeated));
        assert_eq!(check_choice(&poll(1, 0, 0, serde_json::json!([]), 0, vec![]), &[0]), Err(ChoiceError::NotOpen));
    }
}
