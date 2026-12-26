//! New Conversation, New Group and Join Open Conversation on the Mac (ROADMAP.md, M3, step 8; docs/mac-design.md,
//! "Other parts, briefly"), as Linux's New Conversation dialog has them.
//!
//! **The logic is the core's** (`vox_core::people`): the picker's search, ranking and what is hidden; what a choice
//! makes ([`StartPlan`]: one user is a one-to-one, anything else a group), the group's name from its members, starting
//! it with each member added, and joining an open conversation. The bridge keeps the picker between calls and makes
//! records of its answers.
//!
//! **A conversation started settles as a change does** (`crate::details`): the conversation goes into the list at
//! once as the server answered it (`AccountDriver::answer`), the listener hears
//! [`crate::account::AccountEvent::ListUpdated`], and the list is fetched, so Swift opens it by its token.

use std::sync::{Arc, Mutex};

use talk_api::conversations::{Conversation, ConversationType};
use talk_api::participants::ParticipantSource;
use vox_core::failure::Action;
use vox_core::people::{self, Plan};

use crate::account::Account;
use crate::details::{not_connected, ready_session, Candidate, PickerAccount, SEARCH_LIMIT};
use crate::failure::worded;
use crate::{cancellable, BridgeError};

/// What the people chosen make, for the sheet's button (Linux's Talk or Next).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum StartPlan {
    /// Nobody chosen yet.
    Nobody,
    /// One user: their one-to-one, the one there is or a new one.
    OneToOne,
    /// Several, or a group, a team, an address: a group conversation, named first.
    Group,
}

/// A conversation started: its token, to open, and what could not be done, in words ("Cannot add Anna: ...").
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Started {
    pub token: String,
    pub problems: Vec<String>,
}

/// An open conversation the account may join.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct JoinableConversation {
    pub token: String,
    pub name: String,
    /// Its description's first line, else what kind it is (`vox_core::people::open_line`).
    pub line: String,
    /// Guests may join it with a link, not only the server's users.
    pub public: bool,
    pub avatar_version: String,
}

impl JoinableConversation {
    fn of(conversation: &Conversation) -> Self {
        JoinableConversation {
            token: conversation.token.clone(),
            name: conversation.display_name.clone(),
            line: people::open_line(conversation),
            public: conversation.kind == ConversationType::Public,
            avatar_version: conversation.avatar_version.clone(),
        }
    }
}

impl Account {
    /// A conversation started or joined: into the list at once, as the server answered it, the listener told.
    fn settle_started(&self, conversation: Conversation) -> String {
        let token = self.named_token(&conversation.token);
        self.driver.answer(conversation);
        token
    }
}

#[uniffi::export]
impl Account {
    /// New Conversation's people picker: the account itself is never offered.
    pub fn conversation_starter(&self) -> Result<Arc<ConversationStarter>, BridgeError> {
        let session = self.driver.session().ok_or_else(not_connected)?;
        let sources = people::sources(&session.talk());
        let mut picker = people::Picker::new();
        if sources.contains(&ParticipantSource::Phones) {
            picker.offer_phone_numbers();
        }
        picker.hide(ParticipantSource::Users, &session.account.user_id);
        Ok(Arc::new(ConversationStarter { account: self.clone_for_picker(), sources, picker: Mutex::new(picker) }))
    }

    /// Whether the server lists open conversations (`listable-rooms`): Join Open Conversation… is offered only then.
    pub fn lists_open_conversations(&self) -> bool {
        self.driver.session().is_some_and(|session| session.talk().has("listable-rooms"))
    }

    /// The open conversations `term` finds (all of them for an empty one), in the server's order.
    pub async fn open_conversations(&self, term: String) -> Result<Vec<JoinableConversation>, BridgeError> {
        let session = ready_session(&self.driver).await?;
        let found = cancellable(None, async move { Ok(session.client.open_conversations(term.trim()).await?) }).await?;
        Ok(found.iter().map(JoinableConversation::of).collect())
    }

    /// Joins an open conversation for good (`vox_core::people::join_open`): its token, to open.
    pub async fn join_open(&self, token: String) -> Result<String, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.join_open(token)).await,
        };
        let session = ready_session(&self.driver).await?;
        let conversation = cancellable(None, async move {
            people::join_open(&session.client, &token).await.map_err(|error| worded(Action::OpenConversation, error))
        })
        .await?;
        Ok(self.settle_started(conversation))
    }
}

/// New Conversation's picker (`vox_core::people::Picker`): what is typed is searched, a slow answer never overwriting
/// a newer one; the people chosen are kept here, in the order chosen, and make the [`StartPlan`].
#[derive(uniffi::Object)]
pub struct ConversationStarter {
    account: PickerAccount,
    sources: Vec<ParticipantSource>,
    picker: Mutex<people::Picker>,
}

impl ConversationStarter {
    fn picker(&self) -> std::sync::MutexGuard<'_, people::Picker> {
        self.picker.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn chosen_people(&self) -> Vec<people::Person> {
        self.picker().selected().to_vec()
    }
}

#[uniffi::export]
impl ConversationStarter {
    /// Those `term` finds, less those chosen; none where a newer search was asked for meanwhile.
    pub async fn search(&self, term: String) -> Result<Option<Vec<Candidate>>, BridgeError> {
        let search = self.picker().search(&term);
        if search.term.is_empty() {
            self.picker().clear_results();
            return Ok(Some(Vec::new()));
        }
        let session = self.account.driver.session().ok_or_else(not_connected)?;
        let (sources, term) = (self.sources.clone(), search.term.clone());
        let found = cancellable(None, async move {
            session.client.people_search(&term, "new", &sources, SEARCH_LIMIT).await.map_err(|error| worded(Action::StartConversation, error))
        })
        .await?;
        let mut picker = self.picker();
        if !picker.answer(search.number, found) {
            return Ok(None);
        }
        Ok(Some(picker.results().into_iter().map(Candidate::of).collect()))
    }

    /// Chooses someone the last search found; `false` where they are no longer among its results.
    pub fn choose(&self, candidate: Candidate) -> bool {
        let source = candidate.source();
        let mut picker = self.picker();
        let Some(index) = picker.results().iter().position(|person| person.source == source && person.id == candidate.id) else { return false };
        picker.pick(index).is_some()
    }

    /// Takes a choice back (a token deleted).
    pub fn unchoose(&self, candidate: Candidate) {
        self.picker().remove(candidate.source(), &candidate.id);
    }

    /// Those chosen, in the order chosen.
    pub fn chosen(&self) -> Vec<Candidate> {
        self.picker().selected().iter().map(Candidate::of).collect()
    }

    /// What the people chosen make.
    pub fn plan(&self) -> StartPlan {
        match self.picker().plan() {
            None => StartPlan::Nobody,
            Some(Plan::OneToOne { .. }) => StartPlan::OneToOne,
            Some(Plan::Group { .. }) => StartPlan::Group,
        }
    }

    /// The name a group of those chosen gets unless another is typed (`vox_core::people::group_name`).
    pub fn group_name(&self) -> String {
        people::group_name(&self.chosen_people())
    }

    /// Starts the conversation: the one-to-one or the group the choice makes, or, `as_group`, a group named `name`
    /// with those chosen, none at all for New Group. A member who cannot be added is in [`Started::problems`]; the
    /// rest are added all the same.
    pub async fn start(&self, as_group: bool, name: String) -> Result<Started, BridgeError> {
        let session = self.account.driver.session().ok_or_else(not_connected)?;
        // One lock for both: the guard a `match` on `self.picker()` holds would deadlock `chosen_people`.
        let plan = {
            let picker = self.picker();
            match picker.plan() {
                Some(plan) if !as_group => plan,
                _ => Plan::Group { members: picker.selected().to_vec() },
            }
        };
        let started = cancellable(None, async move {
            people::start(&session.client, &plan, &name).await.map_err(|error| worded(Action::StartConversation, error))
        })
        .await?;
        let problems = started
            .not_added
            .iter()
            .map(|(person, error)| vox_core::failure::say_on(Action::AddPeople, &person.name, error))
            .collect();
        let token = self.account.named(&started.conversation.token);
        self.account.driver.answer(started.conversation);
        Ok(Started { token, problems })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_open_conversation_says_what_it_is() {
        let conversation: Conversation = serde_json::from_value(serde_json::json!({
            "id": 1, "token": "open", "type": 3, "displayName": "Book club", "description": "", "participantType": 3, "lastActivity": 1,
            "avatarVersion": "v2"
        }))
        .unwrap();
        let open = JoinableConversation::of(&conversation);
        assert_eq!((open.name.as_str(), open.line.as_str(), open.public, open.avatar_version.as_str()), ("Book club", "Public conversation", true, "v2"));
    }
}
