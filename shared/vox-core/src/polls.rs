//! A poll as the apps show it: what can be done with it now, its results when the account may see them, and whether
//! a choice is one the server will take.
//!
//! Results are visible once the poll is closed, or in a public poll once the account has voted: before that Talk
//! sends no votes at all ([`talk_api::polls`]). An option's share is of the voters, not of the votes, so in a poll
//! that takes several choices the shares add up to more than the whole, as each says how many picked it. Who picked
//! an option shows where Talk tells it: a public poll's `details`, never an anonymous one's.
//!
//! **A new poll** ([`new_poll`]) needs a question and two different options at least; empty options are dropped,
//! and a maximum of choices as large as the options is any number, as it means the same.

use talk_api::polls::{NewPoll, Poll, PollResultMode, PollStatus};

use crate::i18n::{fill, tr, tr_in, tr_n};

/// One option, with its result when visible.
#[derive(Clone, Debug, PartialEq)]
pub struct OptionView {
    pub index: u32,
    pub text: String,
    pub votes: u32,
    /// Of the voters, from 0 to 1.
    pub share: f32,
    pub voted_self: bool,
    /// Who picked it, by name, where Talk tells it (a public poll's results); empty otherwise.
    pub voters: Vec<String>,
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
    /// Anonymous: the results show when it ends, as counts only.
    pub anonymous: bool,
    pub closed: bool,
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
            let voters = if results_visible && poll.result_mode == PollResultMode::Public {
                poll.details
                    .iter()
                    .filter(|vote| vote.option_id as usize == index)
                    .map(|vote| if vote.actor_display_name.is_empty() { vote.actor_id.clone() } else { vote.actor_display_name.clone() })
                    .collect()
            } else {
                Vec::new()
            };
            OptionView {
                index: index as u32,
                text: text.clone(),
                votes,
                share: if base > 0 { votes as f32 / base as f32 } else { 0.0 },
                voted_self: poll.voted_self.contains(&(index as u32)),
                voters,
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
        anonymous: poll.result_mode == PollResultMode::Hidden,
        closed: poll.status == PollStatus::Closed,
    }
}

/// The line under a poll's question: who made it, and its state or how many answers may be chosen ("By Alice ·
/// Pick one").
pub fn byline(poll: &Poll, view: &PollView) -> String {
    let status = match poll.status {
        // Translators: a poll's state, after who made it (By Alice · Closed).
        PollStatus::Closed => tr_in("poll", "Closed").to_string(),
        PollStatus::Draft => tr_in("poll", "Draft").to_string(),
        PollStatus::Open => match view.max_choices {
            // Translators: how many of a poll's answers may be chosen, after who made it (By Alice · Pick one).
            // {count} is 2 or more.
            Some(1) => tr("Pick one").to_string(),
            Some(count) => fill(tr("Pick up to {count}"), &[("count", &count)]),
            None => tr("Pick any").to_string(),
        },
    };
    // Translators: under a poll's question: {name} made it, {status} is its state or how many answers may be chosen.
    fill(tr("By {name} · {status}"), &[("name", &poll.actor_display_name), ("status", &status)])
}

/// The line under an option's result: its votes and its share.
pub fn result_line(option: &OptionView) -> String {
    // Translators: under a poll's answer: its votes and its share of them.
    fill(
        tr_n("{count} vote · {percent}%", "{count} votes · {percent}%", u64::from(option.votes)),
        &[("count", &option.votes), ("percent", &format!("{:.0}", option.share * 100.0))],
    )
}

/// How many people voted, under the answers.
pub fn voters_line(voters: u32) -> String {
    // Translators: under a poll's answers: how many people voted.
    fill(tr_n("{count} person voted", "{count} people voted", u64::from(voters)), &[("count", &voters)])
}

/// The line under a poll's question in the timeline: whether it ended.
pub fn card_line(ended: bool) -> &'static str {
    // Translators: under a poll's question in the timeline; a click opens the poll.
    if ended {
        tr("Poll · ended, see the results")
    } else {
        tr("Poll · open to vote or see the results")
    }
}

/// Why a new poll cannot be made as it is.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NewPollError {
    #[error("the poll has no question")]
    NoQuestion,
    #[error("the poll has fewer than two options")]
    TooFewOptions,
    #[error("an option is there twice")]
    Repeated,
}

impl NewPollError {
    /// What the new poll's window says under its fields.
    pub fn words(&self) -> &'static str {
        match self {
            // Translators: in the window that makes a poll, while it has no question.
            NewPollError::NoQuestion => tr("Write a question."),
            // Translators: in the window that makes a poll, while fewer than two answers are filled in.
            NewPollError::TooFewOptions => tr("Give at least two options."),
            // Translators: in the window that makes a poll, when two answers are the same.
            NewPollError::Repeated => tr("Each option must be different."),
        }
    }
}

/// A poll to make from what was typed: the question and options trimmed, empty options dropped, `max_votes` 0 for
/// any number (and as many as the options or more, which is the same), anonymous for results shown only when it
/// ends.
pub fn new_poll(question: &str, options: &[String], anonymous: bool, max_votes: u32) -> Result<NewPoll, NewPollError> {
    let question = question.trim();
    if question.is_empty() {
        return Err(NewPollError::NoQuestion);
    }
    let options: Vec<String> = options.iter().map(|option| option.trim().to_string()).filter(|option| !option.is_empty()).collect();
    if options.len() < 2 {
        return Err(NewPollError::TooFewOptions);
    }
    let mut seen = std::collections::BTreeSet::new();
    if !options.iter().all(|option| seen.insert(option.to_lowercase())) {
        return Err(NewPollError::Repeated);
    }
    let max_votes = if max_votes as usize >= options.len() { 0 } else { max_votes };
    Ok(NewPoll {
        question: question.to_string(),
        options,
        result_mode: if anonymous { PollResultMode::Hidden } else { PollResultMode::Public },
        max_votes,
        ..Default::default()
    })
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
    fn who_voted_shows_in_a_public_poll_only() {
        let mut public = poll(1, 0, 1, serde_json::json!({"option-0": 1, "option-1": 1}), 2, vec![0]);
        public.details = serde_json::from_value(serde_json::json!([
            {"actorType": "users", "actorId": "bob", "actorDisplayName": "Bob", "optionId": 1},
            {"actorType": "users", "actorId": "alice", "actorDisplayName": "", "optionId": 0}
        ]))
        .unwrap();
        let shown = view(&public, false);
        assert_eq!(shown.options[0].voters, vec!["alice"]);
        assert_eq!(shown.options[1].voters, vec!["Bob"]);
        assert_eq!(result_line(&shown.options[1]), "1 vote · 50%");
        assert_eq!(voters_line(2), "2 people voted");
        let mut anonymous = public.clone();
        anonymous.result_mode = PollResultMode::Hidden;
        let hidden = view(&anonymous, false);
        assert!(hidden.anonymous && hidden.closed && hidden.options.iter().all(|option| option.voters.is_empty()));
    }

    #[test]
    fn the_byline_says_who_and_how_many_choices() {
        let mut open = poll(0, 0, 1, serde_json::json!([]), 0, vec![]);
        open.actor_display_name = "Alice".into();
        assert_eq!(byline(&open, &view(&open, false)), "By Alice · Pick one");
        open.max_votes = 2;
        assert_eq!(byline(&open, &view(&open, false)), "By Alice · Pick up to 2");
        assert_eq!(card_line(true), "Poll · ended, see the results");
    }

    #[test]
    fn a_new_poll_needs_a_question_and_two_different_options() {
        let options = |texts: &[&str]| texts.iter().map(|text| text.to_string()).collect::<Vec<_>>();
        assert_eq!(new_poll(" ", &options(&["A", "B"]), false, 1).unwrap_err(), NewPollError::NoQuestion);
        assert_eq!(new_poll("Q", &options(&["A", " ", ""]), false, 1).unwrap_err(), NewPollError::TooFewOptions);
        assert_eq!(new_poll("Q", &options(&["Tea", " tea "]), false, 1).unwrap_err(), NewPollError::Repeated);
        assert_eq!(NewPollError::TooFewOptions.words(), "Give at least two options.");
        let made = new_poll(" Lunch? ", &options(&[" Pizza", "", "Sushi", "Salad"]), true, 2).unwrap();
        assert_eq!((made.question.as_str(), made.options.len(), made.max_votes, made.result_mode), ("Lunch?", 3, 2, PollResultMode::Hidden));
        // As many choices as options is any number.
        assert_eq!(new_poll("Q", &options(&["A", "B"]), false, 2).unwrap().max_votes, 0);
        assert_eq!(new_poll("Q", &options(&["A", "B"]), false, 0).unwrap().max_votes, 0);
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
