//! The details inspector on the Mac (ROADMAP.md, M3, step 8; docs/mac-design.md, "The details inspector"): the
//! conversation's details with what the person is offered, its participants with what may be done to each, Add People,
//! its shared items and pins, and the changes the inspector makes.
//!
//! **The logic stays in the core, shared with Linux's panel:** what is offered is `vox_core::details::Offers`, the
//! choices are its tables, the participants' order, line and actions are `vox_core::participants` and
//! `vox_core::details::participant_line`, the shared items' sections are `vox_core::shared_items`, the pins
//! `vox_core::pins`, and Add People's search is `vox_core::people::Picker`. The bridge makes them into records.
//!
//! **A change settles as on Linux:** one's own settings in the conversation (notifications, calls, important,
//! sensitive) and Delete are intents (`AccountDriver::act_and_wait`), shown at once and ended by the server's answer;
//! the conversation's own settings go into the list as the server answered them (`AccountDriver::answer`), or the
//! conversation is fetched again alone where the answer is not the conversation (`AccountDriver::stale`), and the
//! listener hears [`crate::account::AccountEvent::ListUpdated`] either way. A failure comes back already in the core's words
//! (`crate::failure::worded`, Talk's own where it gives a reason, such as a password its policy refuses), so Swift
//! shows the error's `localizedDescription`.
//!
//! **What the inspector draws is the store's** (docs/store.md, stage 4a): the details and the participants come to the
//! open conversation's views as `TimelineEvent::Details` and `TimelineEvent::People` (`crate::timeline`), told as
//! the store's open view changes (`AccountDriver::open_view`), from any device; the inspector keeps no copy. The
//! participants are the store's while a view wants them ([`Account::want_participants`]), fetched again after a
//! change made here or a membership notice.

use talk_api::IntentTicket;
use std::sync::{Arc, Mutex};

use talk_api::chat::SharedKind;
use talk_api::conversations::{Conversation, ConversationType, Listable};
use talk_api::participants::{Participant, ParticipantSource, PermissionMethod};
use vox_core::details::{self as core, Offers};
use vox_core::failure::Action;
use vox_core::store::{Action as StoreAction, Gesture, Origin};
use vox_core::i18n::{fill, tr, tr_n};
use vox_core::shared_items::{self, Content, Item};

use crate::account::{Account, Status};
use crate::conversations::{ConversationKind, Notifications};
use crate::failure::{worded, worded_on};
use crate::timeline::FileView;
use crate::{cancellable, BridgeError};

/// How many of each kind the overview of shared items shows.
const OVERVIEW_LIMIT: u32 = 7;
/// How many items one page of a kind brings, and how many pins are asked for.
const PAGE_LIMIT: u32 = 50;
/// How many people Add People's search shows.
pub(crate) const SEARCH_LIMIT: u32 = 20;

/// What the inspector offers (`vox_core::details::Offers`): what is not offered is not shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct DetailsOffers {
    pub edit: bool,
    pub picture: bool,
    pub people: bool,
    pub add_people: bool,
    pub bans: bool,
    pub level: bool,
    pub calls: bool,
    pub important: bool,
    pub sensitive: bool,
    pub archive: bool,
    pub read_only: bool,
    pub expiration: bool,
    pub lobby: bool,
    pub mentions: bool,
    pub listable: bool,
    pub permissions: bool,
    pub guests: bool,
    pub link: bool,
    pub passwords_forced: bool,
    pub clear_history: bool,
    pub leave: bool,
    pub delete: bool,
    /// Any of the conversation's own settings (the Settings tab's Conversation Settings section).
    pub settings: bool,
    /// The moderators' part, the Settings tab (`vox_core::details::Offers::moderation`).
    pub moderation: bool,
    /// Any notification row (the Notifications section).
    pub notifications: bool,
}

impl From<Offers> for DetailsOffers {
    fn from(offers: Offers) -> Self {
        DetailsOffers {
            edit: offers.edit,
            picture: offers.picture,
            people: offers.people,
            add_people: offers.add_people,
            bans: offers.bans,
            level: offers.level,
            calls: offers.calls,
            important: offers.important,
            sensitive: offers.sensitive,
            archive: offers.archive,
            read_only: offers.read_only,
            expiration: offers.expiration,
            lobby: offers.lobby,
            mentions: offers.mentions,
            listable: offers.listable,
            permissions: offers.permissions,
            guests: offers.guests,
            link: offers.link,
            passwords_forced: offers.passwords_forced,
            clear_history: offers.clear_history,
            leave: offers.leave,
            delete: offers.delete,
            settings: offers.settings(),
            moderation: offers.moderation(),
            notifications: offers.notifications(),
        }
    }
}

/// Who can join without an invitation (Talk's open conversation).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum OpenTo {
    NoOne,
    Users,
    Everyone,
}

impl From<Listable> for OpenTo {
    fn from(listable: Listable) -> Self {
        match listable {
            Listable::None => OpenTo::NoOne,
            Listable::Users => OpenTo::Users,
            Listable::Everyone => OpenTo::Everyone,
        }
    }
}

impl From<OpenTo> for Listable {
    fn from(open: OpenTo) -> Self {
        match open {
            OpenTo::NoOne => Listable::None,
            OpenTo::Users => Listable::Users,
            OpenTo::Everyone => Listable::Everyone,
        }
    }
}

/// A conversation's details, as the inspector shows them.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConversationDetails {
    pub token: String,
    pub name: String,
    /// The name as set, for Edit… (a one-to-one's display name is the other person's).
    pub own_name: String,
    pub description: String,
    pub kind: ConversationKind,
    pub offers: DetailsOffers,
    /// The notification level in effect.
    pub notifications: Notifications,
    pub calls: bool,
    pub important: bool,
    pub sensitive: bool,
    pub archived: bool,
    pub read_only: bool,
    /// Message expiration, in seconds; 0 is off.
    pub expiration: u64,
    pub lobby: bool,
    /// When the lobby opens by itself, in seconds since the epoch.
    pub lobby_opens_at: Option<i64>,
    pub mentions_moderators_only: bool,
    pub open_to: OpenTo,
    /// The conversation's default permissions as their switches show them (`vox_core::details::shown_defaults`).
    pub default_permissions: u32,
    /// Guests may join by the link (a public conversation).
    pub guests_allowed: bool,
    pub has_password: bool,
    pub link: String,
    /// Changes when the picture does.
    pub avatar_version: String,
    /// The picture is one set for it (an image or an emoji), not the generated one: Remove Picture is offered.
    pub custom_picture: bool,
}

/// One of a row's choices: its title, translated, and what it sets.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ExpirationChoice {
    pub title: String,
    pub seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OpenToChoice {
    pub title: String,
    pub open_to: OpenTo,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct LevelChoice {
    pub title: String,
    pub level: Notifications,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PermissionChoice {
    pub title: String,
    pub bit: u32,
}

/// Message Expiration's choices, in order.
#[uniffi::export]
pub fn expiration_choices() -> Vec<ExpirationChoice> {
    core::EXPIRATIONS.iter().map(|(title, seconds)| ExpirationChoice { title: tr(title).to_string(), seconds: *seconds }).collect()
}

/// Open Conversation's choices, in order.
#[uniffi::export]
pub fn open_to_choices() -> Vec<OpenToChoice> {
    core::LISTABLE.iter().map(|(title, listable)| OpenToChoice { title: tr(title).to_string(), open_to: (*listable).into() }).collect()
}

/// The notification levels, in order.
#[uniffi::export]
pub fn level_choices() -> Vec<LevelChoice> {
    core::LEVELS
        .iter()
        .map(|(title, level)| LevelChoice {
            title: tr(title).to_string(),
            level: match level {
                talk_api::conversations::NotificationLevel::Always => Notifications::AllMessages,
                talk_api::conversations::NotificationLevel::Never => Notifications::Off,
                _ => Notifications::MentionsOnly,
            },
        })
        .collect()
}

/// The permissions' switches, in order.
#[uniffi::export]
pub fn permission_choices() -> Vec<PermissionChoice> {
    core::PERMISSIONS.iter().map(|(bit, title)| PermissionChoice { title: tr(title).to_string(), bit: *bit }).collect()
}

/// The permissions to send after one switch is turned, or none where nothing changes (`vox_core::details::toggled`).
#[uniffi::export]
pub fn toggled_permissions(current: u32, bit: u32, on: bool) -> Option<u32> {
    core::toggled(current, bit, on)
}

/// A change the inspector makes to the conversation.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum DetailsChange {
    Notifications { level: Notifications },
    CallNotifications { on: bool },
    Important { on: bool },
    Sensitive { on: bool },
    ReadOnly { on: bool },
    Expiration { seconds: u64 },
    /// The lobby on or off; on, it opens by itself at `opens_at` (none: when a moderator turns it off).
    Lobby { on: bool, opens_at: Option<i64> },
    MentionsModeratorsOnly { on: bool },
    OpenTo { open_to: OpenTo },
    /// The default permissions; none goes back to the server's default.
    DefaultPermissions { bits: Option<u32> },
    /// Guests allowed or not, with a password where one is asked for first.
    Guests { allowed: bool, password: Option<String> },
    /// The guests' password; empty removes it.
    Password { password: String },
    /// Edit…'s name and description.
    Edit { name: String, description: String },
}

/// How a change ended, where it did not fail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ChangeOutcome {
    Done,
    /// The server wants a password before guests are allowed (an admin turned forced passwords on since the
    /// capabilities were read): ask for one, and allow guests with it.
    PasswordNeeded,
}

/// What a person may be: a user with an account, a guest, a group or team added as a whole, and so on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum PersonKind {
    User,
    Guest,
    Email,
    Group,
    Team,
    Federated,
    Phone,
    Other,
}

impl PersonKind {
    fn of(actor_type: &str) -> Self {
        match actor_type {
            "users" => PersonKind::User,
            "guests" => PersonKind::Guest,
            "emails" => PersonKind::Email,
            "groups" => PersonKind::Group,
            "circles" => PersonKind::Team,
            "federated_users" => PersonKind::Federated,
            "phones" => PersonKind::Phone,
            _ => PersonKind::Other,
        }
    }
}

/// What the account may do to one participant (`vox_core::participants::actions`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct PersonActions {
    pub promote: bool,
    pub demote: bool,
    pub remove: bool,
    pub permissions: bool,
    pub resend_invitation: bool,
    pub ban: bool,
}

/// A participant, as the People tab lists them.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Person {
    pub attendee_id: i64,
    pub name: String,
    /// The line under the name: role, status, the call (`vox_core::details::participant_line`).
    pub line: String,
    pub actor_type: String,
    pub actor_id: String,
    pub kind: PersonKind,
    /// A user's picture is theirs (`Account::user_picture`).
    pub user_id: Option<String>,
    pub status: Option<Status>,
    pub in_call: bool,
    pub moderator: bool,
    /// What they may do here, as their switches show it.
    pub permissions: u32,
    pub actions: PersonActions,
}

/// Someone banned from the conversation.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Banned {
    pub id: i64,
    pub name: String,
    /// The moderators' note with the ban.
    pub note: String,
}

/// The People tab: the participants in the core's order, then the banned.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct People {
    pub people: Vec<Person>,
    pub banned: Vec<Banned>,
    /// "5 Participants".
    pub heading: String,
    /// "2 online".
    pub online: String,
    /// "4 people · 1 online", as the header line has it.
    pub summary: String,
}

/// Something done to a participant.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PersonChange {
    Promote,
    Demote,
    ResendInvitation,
    Remove,
    /// Their own permissions; none goes back to the conversation's.
    Permissions { bits: Option<u32> },
    /// Banned, with a note only moderators see.
    Ban { note: String },
}

/// A kind of shared item (`vox_core::shared_items::ORDER`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum SharedItemKind {
    Media,
    File,
    Voice,
    Audio,
    Recording,
    Link,
    Poll,
    Location,
    DeckCard,
    Other,
}

impl SharedItemKind {
    fn of(kind: SharedKind) -> Self {
        match kind {
            SharedKind::Media => Self::Media,
            SharedKind::File => Self::File,
            SharedKind::Voice => Self::Voice,
            SharedKind::Audio => Self::Audio,
            SharedKind::Recording => Self::Recording,
            SharedKind::Link => Self::Link,
            SharedKind::Poll => Self::Poll,
            SharedKind::Location => Self::Location,
            SharedKind::DeckCard => Self::DeckCard,
            SharedKind::Other | SharedKind::Pinned => Self::Other,
        }
    }

    fn talks(self) -> SharedKind {
        match self {
            Self::Media => SharedKind::Media,
            Self::File => SharedKind::File,
            Self::Voice => SharedKind::Voice,
            Self::Audio => SharedKind::Audio,
            Self::Recording => SharedKind::Recording,
            Self::Link => SharedKind::Link,
            Self::Poll => SharedKind::Poll,
            Self::Location => SharedKind::Location,
            Self::DeckCard => SharedKind::DeckCard,
            Self::Other => SharedKind::Other,
        }
    }
}

/// What a shared item is.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SharedContent {
    File { file: FileView },
    Link { url: String, text: String },
    Poll { id: i64, question: String },
    /// A place, a Deck card or anything else: its name, and its page when it has one.
    Object { name: String, link: Option<String> },
}

/// One shared item, with the message that shared it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SharedItem {
    pub message_id: i64,
    pub author: String,
    /// Seconds since the epoch.
    pub timestamp: i64,
    pub content: SharedContent,
}

impl SharedItem {
    fn of(item: Item) -> Self {
        let content = match item.content {
            Content::File(file) => SharedContent::File { file: FileView::of(&file) },
            Content::Link { url, text } => SharedContent::Link { url, text },
            Content::Poll { id, question } => SharedContent::Poll { id, question },
            Content::Object { name, link } => SharedContent::Object { name, link },
        };
        SharedItem { message_id: item.message_id, author: item.author, timestamp: item.timestamp, content }
    }
}

/// One kind's newest items.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SharedSection {
    pub kind: SharedItemKind,
    /// Its heading ("Photos and Videos").
    pub title: String,
    pub items: Vec<SharedItem>,
    /// There may be more than shown: Show All.
    pub more: bool,
}

/// A pinned message.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PinnedItem {
    pub message_id: i64,
    pub author: String,
    pub timestamp: i64,
    /// Its text on one line.
    pub text: String,
}

/// The Shared tab: the pins, then each kind's newest items.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SharedOverview {
    pub pinned: Vec<PinnedItem>,
    pub sections: Vec<SharedSection>,
}

/// A page of one kind's items, newest first.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SharedPage {
    pub items: Vec<SharedItem>,
    /// For the next page; none after the last.
    pub older: Option<i64>,
}

/// A status word as Talk sends it.
fn status_of(word: &str) -> Status {
    match word {
        "online" => Status::Online,
        "away" => Status::Away,
        "busy" => Status::Busy,
        "dnd" => Status::DoNotDisturb,
        "invisible" => Status::Invisible,
        "offline" => Status::Offline,
        _ => Status::Other,
    }
}

impl ConversationDetails {
    pub(crate) fn of(conversation: &Conversation, talk: &talk_api::capabilities::TalkCapabilities, link: String) -> Self {
        let level = core::LEVELS[core::level_index(conversation)].1;
        ConversationDetails {
            token: conversation.token.clone(),
            name: conversation.display_name.clone(),
            own_name: conversation.name.clone(),
            description: conversation.description.clone(),
            kind: conversation.kind.into(),
            offers: Offers::of(conversation, talk).into(),
            notifications: match level {
                talk_api::conversations::NotificationLevel::Always => Notifications::AllMessages,
                talk_api::conversations::NotificationLevel::Never => Notifications::Off,
                _ => Notifications::MentionsOnly,
            },
            calls: conversation.notification_calls == 1,
            important: conversation.is_important,
            sensitive: conversation.is_sensitive,
            archived: conversation.is_archived,
            read_only: conversation.read_only == 1,
            expiration: u64::try_from(conversation.message_expiration).unwrap_or(0),
            lobby: conversation.lobby_on(),
            lobby_opens_at: conversation.lobby_opens_at(),
            mentions_moderators_only: conversation.mention_permissions == 1,
            open_to: conversation.listable.into(),
            default_permissions: core::shown_defaults(conversation.default_permissions),
            guests_allowed: conversation.kind == ConversationType::Public,
            has_password: conversation.has_password,
            link,
            avatar_version: conversation.avatar_version.clone(),
            custom_picture: conversation.is_custom_avatar,
        }
    }
}

fn person(conversation: &Conversation, participant: &Participant, can_ban: bool) -> Person {
    let actions = vox_core::participants::actions(conversation.participant_type, conversation.attendee_id, participant, can_ban);
    Person {
        attendee_id: participant.attendee_id,
        name: participant.name().to_string(),
        line: core::participant_line(participant),
        actor_type: participant.actor_type.clone(),
        actor_id: participant.actor_id.clone(),
        kind: PersonKind::of(&participant.actor_type),
        user_id: (participant.actor_type == "users").then(|| participant.actor_id.clone()),
        status: participant.status.as_deref().filter(|_| !participant.is_collective()).map(status_of),
        in_call: participant.in_call(),
        moderator: participant.participant_type.is_moderator(),
        permissions: participant.permissions,
        actions: PersonActions {
            promote: actions.promote,
            demote: actions.demote,
            remove: actions.remove,
            permissions: actions.set_permissions,
            resend_invitation: actions.resend_invitation,
            ban: actions.ban,
        },
    }
}

pub(crate) fn people(conversation: &Conversation, participants: &[Participant], bans: &[talk_api::participants::Ban], can_ban: bool) -> People {
    let online = vox_core::participants::online_count(participants);
    People {
        people: vox_core::participants::ordered(participants).into_iter().map(|participant| person(conversation, participant, can_ban)).collect(),
        banned: bans
            .iter()
            .map(|ban| Banned {
                id: ban.id,
                name: if ban.banned_display_name.is_empty() { ban.banned_actor_id.clone() } else { ban.banned_display_name.clone() },
                note: ban.internal_note.clone(),
            })
            .collect(),
        // Translators: the heading of a conversation's participants, and how many of them are online under it.
        heading: fill(tr_n("{count} Participant", "{count} Participants", participants.len() as u64), &[("count", &participants.len())]),
        online: fill(tr_n("{count} online", "{count} online", online as u64), &[("count", &online)]),
        summary: vox_core::participants::summary(participants),
    }
}

fn pinned_item(message: &talk_api::chat::Message) -> PinnedItem {
    let text = talk_api::rich::plain_text(&message.message, &message.message_parameters);
    PinnedItem { message_id: message.id, author: message.actor_display_name.clone(), timestamp: message.timestamp, text: text.split_whitespace().collect::<Vec<_>>().join(" ") }
}

pub(crate) fn not_connected() -> BridgeError {
    BridgeError::Unreachable { reason: "not connected".into() }
}

/// The account's session for a request, waited for while connecting is under way (right after a launch or a
/// sign-in: `AccountDriver::ready_session`), so the request goes rather than failing as not connected.
pub(crate) async fn ready_session(driver: &vox_core::driver::AccountDriver) -> Result<vox_core::driver::Session, BridgeError> {
    if let Some(session) = driver.session().filter(|_| driver.is_ready()) {
        return Ok(session);
    }
    let driver = driver.clone();
    cancellable(None, async move { driver.ready_session().await.ok_or_else(not_connected) }).await
}

impl Account {
    /// A change's answer: the conversation settled into the list, or the failure, with the list told either way so
    /// what shows goes back to the server's.
    async fn settle_or_say(&self, token: &str, answer: Result<Conversation, BridgeError>) -> Result<(), BridgeError> {
        match answer {
            Ok(conversation) => {
                self.settle(token, Some(conversation)).await;
                Ok(())
            }
            Err(error) => {
                self.driver.list_touched();
                Err(error)
            }
        }
    }

    async fn session_and_conversation(&self, token: &str) -> Result<(vox_core::driver::Session, Conversation), BridgeError> {
        let session = ready_session(&self.driver).await?;
        let conversation = self.driver.conversation(token).ok_or(BridgeError::Failed { reason: String::new(), kind: crate::failure::FailureKind::NotFound })?;
        Ok((session, conversation))
    }

    /// After a change: the conversation as the server left it into the list at once, or fetched again alone where
    /// the answer was not the conversation; the listener told either way.
    async fn settle(&self, token: &str, answer: Option<Conversation>) {
        match answer {
            Some(conversation) => self.driver.answer(conversation),
            None => {
                self.driver.stale(token);
                self.driver.list_touched();
            }
        }
    }

    /// One's own setting in the conversation, as an intent: shown at once, the server's value again where refused.
    async fn act_on(&self, action: StoreAction, gesture: Gesture, words: Action) -> Result<(), BridgeError> {
        let driver = self.driver.clone();
        cancellable(None, async move { driver.act_and_wait(Origin::Person(gesture), action).await.map(|_| ()).map_err(|error| worded(words, error)) }).await
    }
}

#[uniffi::export]
impl Account {
    /// Makes a change to the conversation; the list follows ([module docs](self)).
    pub async fn change_details(&self, token: String, change: DetailsChange) -> Result<ChangeOutcome, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.change_details(token, change)).await,
        };
        let (session, old) = self.session_and_conversation(&token).await?;
        let key = self.driver.key(&token).ok_or_else(not_connected)?;
        let own = match &change {
            DetailsChange::Notifications { level } => Some(StoreAction::SetNotificationLevel { conversation: key, level: (*level).into() }),
            DetailsChange::CallNotifications { on } => Some(StoreAction::SetCallNotifications { conversation: key, on: *on }),
            DetailsChange::Important { on } => Some(StoreAction::SetImportant { conversation: key, important: *on }),
            DetailsChange::Sensitive { on } => Some(StoreAction::SetSensitive { conversation: key, sensitive: *on }),
            _ => None,
        };
        if let Some(action) = own {
            return self.act_on(action, Gesture::Click, Action::ChangeSetting).await.map(|()| ChangeOutcome::Done);
        }
        let asked = token.clone();
        let answer = cancellable(None, async move {
            let client = &session.client;
            let token = asked.as_str();
            let answer = match change {
                // One's own settings went as intents above.
                DetailsChange::Notifications { .. } | DetailsChange::CallNotifications { .. } | DetailsChange::Important { .. } | DetailsChange::Sensitive { .. } => return Ok(None),
                DetailsChange::ReadOnly { on } => client.set_read_only(&IntentTicket::person(), token, on).await,
                DetailsChange::Expiration { seconds } => client.set_message_expiration(&IntentTicket::person(), token, seconds).await,
                DetailsChange::Lobby { on, opens_at } => client.set_lobby(&IntentTicket::person(), token, on, opens_at.filter(|_| on)).await,
                DetailsChange::MentionsModeratorsOnly { on } => client.set_mention_permissions(&IntentTicket::person(), token, on).await,
                DetailsChange::OpenTo { open_to } => client.set_listable(&IntentTicket::person(), token, open_to.into()).await,
                DetailsChange::DefaultPermissions { bits } => client.set_default_permissions(&IntentTicket::person(), token, bits.unwrap_or(talk_api::conversations::permissions::DEFAULT)).await,
                DetailsChange::Guests { allowed, password } => match client.set_public(&IntentTicket::person(), token, allowed, password.as_deref().filter(|password| !password.is_empty())).await {
                    Err(talk_api::Error::PasswordNeeded { .. }) => return Ok(None),
                    answer => answer,
                },
                DetailsChange::Password { password } => client.set_password(&IntentTicket::person(), token, &password).await,
                DetailsChange::Edit { name, description } => {
                    return core::edit(client, &old, &name, &description).await.map(|()| Some(None)).map_err(|error| worded(Action::ChangeSetting, error));
                }
            };
            answer.map(|conversation| Some(Some(conversation))).map_err(|error| worded(Action::ChangeSetting, error))
        })
        .await;
        match answer {
            Ok(Some(conversation)) => {
                self.settle(&token, conversation).await;
                Ok(ChangeOutcome::Done)
            }
            Ok(None) => Ok(ChangeOutcome::PasswordNeeded),
            Err(error) => {
                self.driver.list_touched();
                Err(error)
            }
        }
    }

    /// Change Picture…: an image (PNG, JPEG, WebP or BMP; the Mac turns others into PNG first) as the conversation's
    /// picture, its middle square, upright, at most 512 pixels wide, uploaded as a PNG
    /// (`vox_core::pictures::square_avatar`, as on Linux).
    pub async fn set_picture(&self, token: String, image: Vec<u8>) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.set_picture(token, image)).await,
        };
        let (session, _) = self.session_and_conversation(&token).await?;
        let asked = token.clone();
        let answer = cancellable(None, async move {
            let local = |what: &str| talk_api::Error::Local { what: "reading the picture", source: std::io::Error::other(what.to_string()) };
            let square = tokio::task::spawn_blocking(move || vox_core::pictures::square_avatar(&image)).await.map_err(|error| worded(Action::ChangeSetting, local(&error.to_string())))?;
            let png = square.ok_or_else(|| worded(Action::ChangeSetting, local("not a picture that can be read (PNG, JPEG, WebP or BMP)")))?;
            session.client.set_conversation_avatar(&IntentTicket::person(), &asked, png, "image/png").await.map_err(|error| worded(Action::ChangeSetting, error))
        })
        .await;
        self.settle_or_say(&token, answer).await
    }

    /// Choose Emoji…: one emoji as the conversation's picture, on `colour` (six hex digits, no `#`) or Talk's default
    /// behind it. The server draws it, as Linux's picker sets it; anything but one emoji is refused in Talk's words.
    pub async fn set_emoji_picture(&self, token: String, emoji: String, colour: Option<String>) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.set_emoji_picture(token, emoji, colour)).await,
        };
        let (session, _) = self.session_and_conversation(&token).await?;
        let asked = token.clone();
        let colour = colour.map(|colour| colour.trim_start_matches('#').to_ascii_lowercase()).filter(|colour| colour.len() == 6 && colour.bytes().all(|byte| byte.is_ascii_hexdigit()));
        let answer = cancellable(None, async move { session.client.set_emoji_avatar(&IntentTicket::person(), &asked, emoji.trim(), colour.as_deref()).await.map_err(|error| worded(Action::ChangeSetting, error)) }).await;
        self.settle_or_say(&token, answer).await
    }

    /// Remove Picture: back to the generated picture.
    pub async fn remove_picture(&self, token: String) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.remove_picture(token)).await,
        };
        let (session, _) = self.session_and_conversation(&token).await?;
        let asked = token.clone();
        let answer = cancellable(None, async move { session.client.delete_conversation_avatar(&IntentTicket::person(), &asked).await.map_err(|error| worded(Action::ChangeSetting, error)) }).await;
        self.settle_or_say(&token, answer).await
    }

    /// Clear History…, once the person said so: every message deleted for everyone.
    pub async fn clear_history(&self, token: String) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.clear_history(token)).await,
        };
        let (session, _) = self.session_and_conversation(&token).await?;
        let asked = token.clone();
        cancellable(None, async move { session.client.clear_history(&IntentTicket::person(), &asked).await.map(|_| ()).map_err(|error| worded(Action::ChangeSetting, error)) }).await?;
        // Its row's last message follows from the conversation fetched alone.
        self.driver.stale(&token);
        Ok(())
    }

    /// Delete Conversation…, once the person said so: gone for everyone, out of the list once the server has said so.
    pub async fn delete_conversation(&self, token: String) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.delete_conversation(token)).await,
        };
        let conversation = self.driver.key(&token).ok_or_else(not_connected)?;
        self.act_on(StoreAction::DeleteConversation { conversation }, Gesture::Confirm, Action::DeleteConversation).await?;
        crate::timeline::locked(&self.reading_places).forget(&token);
        Ok(())
    }

    /// The details' People shows: the store fetches the participants where none are known or what is known is old,
    /// with the banned where the account may see them, and follows them from then on; they come to the open
    /// conversation's views as `TimelineEvent::People` (`AccountDriver::want_participants`).
    pub fn want_participants(&self, token: String) {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return account.want_participants(token),
        };
        let Some(conversation) = self.driver.conversation(&token) else { return };
        let talk = self.driver.session().as_ref().map_or_else(crate::allowed::nothing_known, vox_core::driver::Session::talk);
        self.driver.want_participants(&token, Offers::of(&conversation, &talk).bans);
    }

    /// Does something to a participant; the list follows.
    pub async fn change_person(&self, token: String, person: Person, change: PersonChange) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.change_person(token, person, change)).await,
        };
        let (session, _) = self.session_and_conversation(&token).await?;
        let asked = token.clone();
        let answer = cancellable(None, async move {
            let client = &session.client;
            let attendee = person.attendee_id;
            let result = match change {
                PersonChange::Promote => client.promote_moderator(&IntentTicket::person(), &asked, attendee).await,
                PersonChange::Demote => client.demote_moderator(&IntentTicket::person(), &asked, attendee).await,
                PersonChange::ResendInvitation => client.resend_invitations(&IntentTicket::person(), &asked, Some(attendee)).await,
                PersonChange::Remove => client.remove_attendee(&IntentTicket::person(), &asked, attendee).await,
                PersonChange::Permissions { bits } => {
                    client.set_attendee_permissions(&IntentTicket::person(), &asked, attendee, PermissionMethod::Set, bits.unwrap_or(talk_api::conversations::permissions::DEFAULT)).await
                }
                PersonChange::Ban { note } => client.ban(&IntentTicket::person(), &asked, &person.actor_type, &person.actor_id, note.trim()).await.map(|_| ()),
            };
            result.map_err(|error| worded_on(Action::ChangeParticipant, &person.name, error))
        })
        .await;
        // The participants as the server has them now, refused or not.
        self.driver.participants_changed(&token);
        answer?;
        self.settle(&token, None).await;
        Ok(())
    }

    /// Lifts a ban.
    pub async fn unban(&self, token: String, ban_id: i64) -> Result<(), BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.unban(token, ban_id)).await,
        };
        let (session, _) = self.session_and_conversation(&token).await?;
        let asked = token.clone();
        let answer = cancellable(None, async move { session.client.unban(&IntentTicket::person(), &asked, ban_id).await.map_err(|error| worded(Action::ChangeParticipant, error)) }).await;
        self.driver.participants_changed(&token);
        answer
    }

    /// Add People's search, for a conversation: the account and those already in are not offered.
    pub async fn people_picker(&self, token: String) -> Result<Arc<PeoplePicker>, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.people_picker(token)).await,
        };
        let session = ready_session(&self.driver).await?;
        let own_user = session.account.user_id.clone();
        let sources = vox_core::people::sources(&session.talk());
        let client = session.client.clone();
        let asked = token.clone();
        let participants = cancellable(None, async move { client.participants(&asked, false).await.map_err(|error| worded(Action::ShowParticipants, error)) }).await?;
        let mut picker = vox_core::people::Picker::new();
        if sources.contains(&ParticipantSource::Phones) {
            picker.offer_phone_numbers();
        }
        for (source, id) in core::already_in(&own_user, &participants) {
            picker.hide(source, id);
        }
        Ok(Arc::new(PeoplePicker { account: self.clone_for_picker(), token, sources, picker: Mutex::new(picker) }))
    }

    /// A user's picture at `size` pixels (Nextcloud's sizes: 64, 128, 256, 512).
    pub async fn user_picture(&self, user_id: String, size: u32, dark: bool) -> Result<crate::conversations::PictureData, BridgeError> {
        let session = ready_session(&self.driver).await?;
        let bytes = cancellable(None, async move { Ok(session.client.user_avatar(&user_id, size, dark).await?) }).await?;
        Ok(crate::conversations::PictureData::of(bytes))
    }

    /// The Shared tab: the pins that hold now, then each kind's newest items.
    pub async fn shared_overview(&self, token: String) -> Result<SharedOverview, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.shared_overview(token)).await,
        };
        let (session, _) = self.session_and_conversation(&token).await?;
        let pins = session.talk().has("pinned-messages");
        let (overview, pinned) = cancellable(None, async move {
            let client = &session.client;
            let pinned = async {
                if pins {
                    client.pinned_messages(&token, PAGE_LIMIT).await.unwrap_or_default()
                } else {
                    Vec::new()
                }
            };
            let (overview, pinned) = tokio::join!(client.shared_overview(&token, OVERVIEW_LIMIT), pinned);
            Ok((overview.map_err(|error| worded(Action::ShowSharedItems, error))?, pinned))
        })
        .await?;
        let pinned = vox_core::pins::Pins::new(pinned);
        Ok(SharedOverview {
            pinned: pinned.list(vox_core::now_seconds()).into_iter().map(pinned_item).collect(),
            sections: shared_items::sections(&overview)
                .into_iter()
                .map(|section| SharedSection {
                    kind: SharedItemKind::of(section.kind),
                    title: shared_items::title(section.kind).to_string(),
                    more: section.items.len() >= OVERVIEW_LIMIT as usize,
                    items: section.items.into_iter().map(SharedItem::of).collect(),
                })
                .collect(),
        })
    }

    /// A page of one kind's items, older than `before` (none: the newest).
    pub async fn shared_page(&self, token: String, kind: SharedItemKind, before: Option<i64>) -> Result<SharedPage, BridgeError> {
        let token = match self.route(token) {
            crate::app::Routed::Here(token) => token,
            crate::app::Routed::There(account, token) => return Box::pin(account.shared_page(token, kind, before)).await,
        };
        let (session, _) = self.session_and_conversation(&token).await?;
        let page = cancellable(None, async move {
            session.client.shared_items(&token, kind.talks(), before, PAGE_LIMIT).await.map_err(|error| worded(Action::ShowSharedItems, error))
        })
        .await?;
        let older = page.messages.iter().map(|message| message.id).min().filter(|_| page.messages.len() >= PAGE_LIMIT as usize);
        Ok(SharedPage { items: shared_items::items(kind.talks(), &page.messages).into_iter().map(SharedItem::of).collect(), older })
    }
}

/// Someone Add People found.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Candidate {
    pub kind: PersonKind,
    /// What they are added by: a user, group or team id, an email address, a cloud id, a phone number.
    pub id: String,
    pub name: String,
    /// The line under the name (`vox_core::people::Person::detail`).
    pub detail: String,
    pub status: Option<Status>,
}

impl Candidate {
    pub(crate) fn of(person: &vox_core::people::Person) -> Self {
        let kind = match person.source {
            ParticipantSource::Users => PersonKind::User,
            ParticipantSource::Groups => PersonKind::Group,
            ParticipantSource::Emails => PersonKind::Email,
            ParticipantSource::Teams => PersonKind::Team,
            ParticipantSource::FederatedUsers => PersonKind::Federated,
            ParticipantSource::Phones => PersonKind::Phone,
        };
        Candidate { kind, id: person.id.clone(), name: person.name.clone(), detail: person.detail().to_string(), status: person.status.as_deref().map(status_of) }
    }

    pub(crate) fn source(&self) -> ParticipantSource {
        match self.kind {
            PersonKind::Group => ParticipantSource::Groups,
            PersonKind::Email | PersonKind::Guest => ParticipantSource::Emails,
            PersonKind::Team => ParticipantSource::Teams,
            PersonKind::Federated => ParticipantSource::FederatedUsers,
            PersonKind::Phone => ParticipantSource::Phones,
            PersonKind::User | PersonKind::Other => ParticipantSource::Users,
        }
    }
}

/// The handle Add People keeps on the account: the driver, enough to add and settle.
pub(crate) struct PickerAccount {
    pub(crate) driver: vox_core::driver::AccountDriver,
    /// The app, which names the conversations started for Swift (`crate::app`).
    pub(crate) app: Arc<crate::app::VoxApp>,
}

impl PickerAccount {
    /// How Swift names this account's conversation `token`.
    pub(crate) fn named(&self, token: &str) -> String {
        match self.driver.account_key() {
            Some(key) => self.app.named(&key.conversation(token)),
            None => token.to_string(),
        }
    }
}

impl Account {
    pub(crate) fn clone_for_picker(&self) -> PickerAccount {
        PickerAccount { driver: self.driver.clone(), app: self.app.clone() }
    }
}

/// Add People (`vox_core::people::Picker`): what is typed is searched among the sources the server lets the
/// conversation have, a slow answer never overwriting a newer one, and each person picked is added at once.
#[derive(uniffi::Object)]
pub struct PeoplePicker {
    account: PickerAccount,
    token: String,
    sources: Vec<ParticipantSource>,
    picker: Mutex<vox_core::people::Picker>,
}

impl PeoplePicker {
    fn picker(&self) -> std::sync::MutexGuard<'_, vox_core::people::Picker> {
        self.picker.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[uniffi::export]
impl PeoplePicker {
    /// Those `term` finds, who can be added; none where a newer search was asked for meanwhile.
    pub async fn search(&self, term: String) -> Result<Option<Vec<Candidate>>, BridgeError> {
        let search = self.picker().search(&term);
        if search.term.is_empty() {
            self.picker().clear_results();
            return Ok(Some(Vec::new()));
        }
        let session = self.account.driver.session().ok_or_else(not_connected)?;
        let (sources, token, term) = (self.sources.clone(), self.token.clone(), search.term.clone());
        let found = cancellable(None, async move { session.client.people_search(&term, &token, &sources, SEARCH_LIMIT).await.map_err(|error| worded(Action::AddPeople, error)) }).await?;
        let mut picker = self.picker();
        if !picker.answer(search.number, found) {
            return Ok(None);
        }
        Ok(Some(picker.results().into_iter().map(Candidate::of).collect()))
    }

    /// Adds someone found: the words to say ("Anna added"); they are not offered again unless it failed.
    pub async fn add(&self, candidate: Candidate) -> Result<String, BridgeError> {
        let session = self.account.driver.session().ok_or_else(not_connected)?;
        let source = candidate.source();
        self.picker().hide(source, &candidate.id);
        let (token, id, name) = (self.token.clone(), candidate.id.clone(), candidate.name.clone());
        let added = cancellable(None, async move { session.client.add_participant(&IntentTicket::person(), &token, &id, source).await.map_err(|error| worded_on(Action::AddPeople, &name, error)) }).await;
        if added.is_err() {
            self.picker().unhide(source, &candidate.id);
        }
        self.account.driver.participants_changed(&self.token);
        self.account.driver.list_touched();
        self.account.driver.stale(&self.token);
        added?;
        // Translators: said after a person was added to the conversation; {name} is their name.
        Ok(fill(tr("{name} added"), &[("name", &candidate.name)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conversation(fields: serde_json::Value) -> Conversation {
        let mut base = serde_json::json!({
            "id": 1, "token": "t", "type": 3, "name": "release", "displayName": "Release planning", "description": "Plans",
            "participantType": 1, "attendeeId": 1, "permissions": 254, "lastActivity": 1, "lobbyState": 1, "lobbyTimer": 1900000000,
            "messageExpiration": 3600, "listable": 1, "hasPassword": true, "canLeaveConversation": true
        });
        base.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn the_details_carry_the_conversations_settings_and_offers() {
        let details = ConversationDetails::of(&conversation(serde_json::json!({})), &crate::allowed::nothing_known(), "https://cloud.example.com/call/t".into());
        assert_eq!((details.name.as_str(), details.own_name.as_str(), details.description.as_str()), ("Release planning", "release", "Plans"));
        assert!(details.lobby && details.guests_allowed && details.has_password);
        assert_eq!(details.lobby_opens_at, Some(1_900_000_000));
        assert_eq!((details.expiration, details.open_to), (3600, OpenTo::Users));
        assert!(details.offers.edit && details.offers.read_only && details.offers.settings && details.offers.leave);
        assert!(!details.offers.lobby && !details.offers.level, "nothing the server may lack before its capabilities are known");
        assert_eq!(details.notifications, Notifications::MentionsOnly);
    }

    #[test]
    fn the_choices_are_the_cores_tables() {
        assert_eq!(expiration_choices().len(), 6);
        assert_eq!(expiration_choices()[1], ExpirationChoice { title: "1 hour".into(), seconds: 3600 });
        assert_eq!(open_to_choices().iter().map(|choice| choice.open_to).collect::<Vec<_>>(), [OpenTo::NoOne, OpenTo::Users, OpenTo::Everyone]);
        assert_eq!(level_choices()[0].level, Notifications::AllMessages);
        assert_eq!(permission_choices().len(), 7);
        assert_eq!(toggled_permissions(0, 1, false), None);
    }

    fn participant(attendee_id: i64, actor_type: &str, name: &str, kind: u8, status: Option<&str>) -> Participant {
        serde_json::from_value(serde_json::json!({
            "attendeeId": attendee_id, "actorType": actor_type, "actorId": name.to_lowercase(), "displayName": name,
            "participantType": kind, "status": status
        }))
        .unwrap()
    }

    #[test]
    fn people_come_in_the_cores_order_with_their_actions_and_the_banned_last() {
        let list = vec![participant(2, "users", "Bob", 3, Some("online")), participant(1, "users", "Alice", 1, None), participant(3, "groups", "Admins", 3, None)];
        let ban = serde_json::from_value(serde_json::json!({
            "id": 9, "moderatorActorType": "users", "moderatorActorId": "alice", "bannedActorType": "users", "bannedActorId": "eve",
            "bannedTime": 1, "internalNote": "spam"
        }))
        .unwrap();
        let people = people(&conversation(serde_json::json!({})), &list, &[ban], true);
        assert_eq!(people.people.iter().map(|person| person.name.as_str()).collect::<Vec<_>>(), ["Alice", "Bob", "Admins"]);
        assert_eq!(people.people[0].actions, PersonActions { promote: false, demote: false, remove: false, permissions: false, resend_invitation: false, ban: false }, "not on oneself");
        assert!(people.people[1].actions.promote && people.people[1].actions.ban && people.people[1].user_id.as_deref() == Some("bob"));
        assert_eq!(people.people[1].status, Some(Status::Online));
        assert_eq!((people.people[2].kind, people.people[2].status), (PersonKind::Group, None));
        assert_eq!(people.banned, [Banned { id: 9, name: "eve".into(), note: "spam".into() }]);
        assert_eq!((people.heading.as_str(), people.online.as_str()), ("3 Participants", "1 online"));
        assert_eq!(people.summary, "2 people · 1 online");
    }

    #[test]
    fn a_kind_goes_to_talk_and_back() {
        for kind in [SharedItemKind::Media, SharedItemKind::File, SharedItemKind::Link, SharedItemKind::Poll, SharedItemKind::DeckCard, SharedItemKind::Other] {
            assert_eq!(SharedItemKind::of(kind.talks()), kind);
        }
    }

    #[test]
    fn a_candidate_is_added_by_its_source() {
        let candidate = Candidate { kind: PersonKind::Email, id: "a@example.com".into(), name: "A".into(), detail: String::new(), status: None };
        assert_eq!(candidate.source(), ParticipantSource::Emails);
        assert_eq!(Candidate { kind: PersonKind::Group, ..candidate }.source(), ParticipantSource::Groups);
    }
}
