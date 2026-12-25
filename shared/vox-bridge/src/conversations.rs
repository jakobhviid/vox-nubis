//! The conversation list on the Mac (ROADMAP.md, M3, step 4): the sidebar's sections and rows, the row's actions,
//! the search with its message results, Go to Conversation, the conversations' pictures, the account's status, and
//! the gate on opening in passing.
//!
//! **The logic stays in the core, shared with Linux:** the sections, the search by name and Go to Conversation's
//! order are `vox_core::sidebar`; the filter's rows, words and what it remembers are `vox_core::list_filter`; a row's words are `vox_core::conversations` (`RowPreview`, `row_label`); the row's
//! actions are the driver's (`AccountDriver::set_favorite` and the rest), each held against older lists. The bridge
//! turns them into records Swift draws as they are. Each action tells the listener [`AccountEvent::ListUpdated`] once
//! it returns, so the list is read again in one place, the same as after a refresh.
//!
//! **Pictures** come as the server's bytes, for the platform to decode (ARCHITECTURE.md, "The Mac's sidebar"): ImageIO
//! scales a photo down to the row's size as it decodes it, and AppKit draws Talk's SVG pictures. Talk's emoji pictures
//! come as their emoji and colour (`pictures::EmojiAvatar`), as a renderer may draw an SVG's text without colour.

use talk_api::IntentTicket;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use talk_api::capabilities::TalkCapabilities;
use talk_api::conversations::{Conversation, ConversationType, NotificationLevel};
use talk_api::search::MessageSearch;
use talk_api::user_status::StatusType;
use vox_core::conversations::{self as core_conversations, RowPreview, SortOrder as CoreOrder};
use vox_core::pictures::EmojiAvatar;
use vox_core::driver::Session;
use vox_core::list_filter::{ListFilter, Show};
use vox_core::sidebar;

use crate::details::ready_session;
use crate::account::{Account, AccountEvent, Status};
use crate::{cancellable, BridgeError};

/// The orders the list can be in; favourites come first in each (SPEC.md, "The conversation list"). Not `SortOrder`,
/// which is Foundation's in Swift.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ListOrder {
    LatestActivity,
    OldestActivity,
    Name,
    UnreadFirst,
    /// The person's own order, by dragging.
    Manual,
}

impl From<ListOrder> for CoreOrder {
    fn from(order: ListOrder) -> Self {
        match order {
            ListOrder::LatestActivity => CoreOrder::LatestActivity,
            ListOrder::OldestActivity => CoreOrder::OldestActivity,
            ListOrder::Name => CoreOrder::Name,
            ListOrder::UnreadFirst => CoreOrder::UnreadFirst,
            ListOrder::Manual => CoreOrder::Manual,
        }
    }
}

/// What the sidebar shows: the filter's Show section (`vox_core::list_filter::Show`), one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum ListShow {
    All,
    Unread,
    Mentions,
    Favorites,
    Archived,
}

impl From<ListShow> for Show {
    fn from(show: ListShow) -> Self {
        match show {
            ListShow::All => Show::All,
            ListShow::Unread => Show::Unread,
            ListShow::Mentions => Show::Mentions,
            ListShow::Favorites => Show::Favorites,
            ListShow::Archived => Show::Archived,
        }
    }
}

impl From<Show> for ListShow {
    fn from(show: Show) -> Self {
        match show {
            Show::All => ListShow::All,
            Show::Unread => ListShow::Unread,
            Show::Mentions => ListShow::Mentions,
            Show::Favorites => ListShow::Favorites,
            Show::Archived => ListShow::Archived,
        }
    }
}

/// What the list says while a filter keeps nothing.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ListShowEmpty {
    pub title: String,
    pub description: String,
}

/// A conversation's kind, as its picture and words tell it apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum ConversationKind {
    OneToOne,
    Group,
    Public,
    /// Talk's own updates.
    Changelog,
    /// A one-to-one whose other person was deleted.
    FormerOneToOne,
    NoteToSelf,
    Other,
}

impl From<ConversationType> for ConversationKind {
    fn from(kind: ConversationType) -> Self {
        match kind {
            ConversationType::OneToOne => Self::OneToOne,
            ConversationType::Group => Self::Group,
            ConversationType::Public => Self::Public,
            ConversationType::Changelog => Self::Changelog,
            ConversationType::FormerOneToOne => Self::FormerOneToOne,
            ConversationType::NoteToSelf => Self::NoteToSelf,
            ConversationType::Other(_) => Self::Other,
        }
    }
}

/// When the account is notified of new messages in a conversation, as the row menu offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Notifications {
    AllMessages,
    MentionsOnly,
    Off,
}

impl From<Notifications> for NotificationLevel {
    fn from(level: Notifications) -> Self {
        match level {
            Notifications::AllMessages => NotificationLevel::Always,
            Notifications::MentionsOnly => NotificationLevel::Mention,
            Notifications::Off => NotificationLevel::Never,
        }
    }
}

/// A conversation's row, as the sidebar shows it (docs/mac-design.md, "The sidebar").
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConversationRow {
    pub token: String,
    pub name: String,
    pub kind: ConversationKind,
    /// The last activity, in seconds since the epoch: the row's time, which the app words in the Mac's format.
    pub last_activity: i64,
    /// What shows under the name: the draft when one is typed there, else the last message ("You: ...", "Bob: ...").
    pub preview: String,
    /// The preview is a draft: "Draft:" goes before it, in the accent colour.
    pub draft: bool,
    /// The last message is a call's start, end or miss: a call icon goes beside it.
    pub last_is_call: bool,
    pub unread: u32,
    /// An unread message mentions the account.
    pub mentioned: bool,
    /// The unread capsule's text ("7", "99+", or "@" for a mention); empty while nothing is unread
    /// (`vox_core::sidebar::Capsule`).
    pub capsule: String,
    /// The capsule is in the accent colour (its messages alert the person), grey otherwise (mentions only with none
    /// among them, or notifications off).
    pub badge_accent: bool,
    /// A call is on: a small green handset by the time.
    pub has_call: bool,
    pub favorite: bool,
    pub archived: bool,
    /// Marked sensitive: no preview, and never shown to an AI agent (`vox_core::mcp::views`), its row covered in a
    /// picture of the window.
    pub sensitive: bool,
    /// The notification level in effect (the server's default read for the conversation's kind).
    pub notifications: Notifications,
    /// Talk lets the account leave it (not the last moderator of a group, say).
    pub can_leave: bool,
    /// What the person may do in it now (`vox_core::allowed`): the open conversation's composer, menus and call
    /// buttons follow it.
    pub here: crate::allowed::Here,
    /// The other person's status in a one-to-one, and its message.
    pub other_status: Option<Status>,
    /// The presence dot on its picture: a one-to-one's other person's (`vox_core::statuses::dot`); none for a group.
    pub presence: Option<crate::account::StatusColour>,
    pub status_message: Option<String>,
    /// Changes when its picture does: the key a picture is kept under.
    pub avatar_version: String,
    /// The address that opens it in Talk's web app (Copy Link, Open in Browser).
    pub link: String,
}

impl ConversationRow {
    /// `unread`: the row's badge, its breakout rooms' unread messages that alert among it (`sidebar::row_unread`).
    fn of(conversation: &Conversation, unread: sidebar::RowUnread, own_user: &str, draft: Option<&vox_core::drafts::Draft>, link: String, talk: &TalkCapabilities) -> Self {
        let preview = RowPreview::new(conversation, own_user, draft);
        let one_to_one = conversation.kind == ConversationType::OneToOne;
        let other_status = conversation.status.as_deref().filter(|_| one_to_one).map(|status| match status {
            "online" => Status::Online,
            "away" => Status::Away,
            "busy" => Status::Busy,
            "dnd" => Status::DoNotDisturb,
            "invisible" => Status::Invisible,
            "offline" => Status::Offline,
            _ => Status::Other,
        });
        let capsule = sidebar::Capsule::of(conversation, unread);
        let notifications = match conversation.notifications().effective(conversation.kind) {
            NotificationLevel::Always => Notifications::AllMessages,
            NotificationLevel::Never => Notifications::Off,
            _ => Notifications::MentionsOnly,
        };
        Self {
            token: conversation.token.clone(),
            name: conversation.display_name.clone(),
            kind: conversation.kind.into(),
            last_activity: conversation.last_activity,
            preview: preview.text,
            draft: preview.draft,
            last_is_call: core_conversations::last_message_is_call(conversation),
            unread: unread.messages,
            mentioned: unread.mentioned,
            capsule: capsule.as_ref().map(|capsule| capsule.text.clone()).unwrap_or_default(),
            badge_accent: capsule.is_some_and(|capsule| capsule.accent),
            has_call: conversation.has_call,
            favorite: conversation.is_favorite,
            archived: conversation.is_archived,
            sensitive: conversation.is_sensitive,
            notifications,
            can_leave: conversation.can_leave_conversation,
            here: crate::allowed::Here::of(conversation, talk),
            other_status,
            presence: vox_core::statuses::dot(conversation.status.as_deref().filter(|_| one_to_one)).map(Into::into),
            status_message: conversation.status_message.clone().filter(|message| one_to_one && !message.is_empty()),
            avatar_version: conversation.avatar_version.clone(),
            link,
        }
    }
}

/// The list in the sidebar's sections (`vox_core::sidebar::Sections`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ConversationSections {
    pub favorites: Vec<ConversationRow>,
    /// The rest not archived; while searching, the archived matches after them (marked by their `archived`).
    pub conversations: Vec<ConversationRow>,
    /// While the filter narrows the list (Unread, Mentions, Favorites, Archived), its rows alone; empty for All
    /// Conversations and while searching.
    pub shown: Vec<ConversationRow>,
    /// The Archived filter's badge: how many archived ones need the person; zero shows none.
    pub archived_badge: u32,
    /// Something archived needs the person: the badge in the accent colour.
    pub archived_attention: bool,
    /// The server archives conversations (`archived-conversations-v2`): Archive in the row menu, and Archive Instead
    /// when leaving.
    pub can_archive: bool,
}

/// A conversation's picture, for the platform to draw. Not `Picture`, which a framework of Swift's names too.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum PictureData {
    /// A photo or a drawn picture (PNG, JPEG): the platform decodes it at the size it shows.
    Raster { bytes: Vec<u8> },
    /// Talk's own SVG (a group's or a public conversation's icon).
    Vector { bytes: Vec<u8> },
    /// An emoji on a colour (six hex digits), as Talk draws an emoji picture.
    Emoji { emoji: String, colour: String },
}

impl PictureData {
    pub(crate) fn of(bytes: Vec<u8>) -> Self {
        if let Some(emoji) = EmojiAvatar::from_svg(&bytes) {
            return PictureData::Emoji { emoji: emoji.emoji, colour: emoji.color };
        }
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]).to_lowercase();
        if head.contains("<svg") {
            PictureData::Vector { bytes }
        } else {
            PictureData::Raster { bytes }
        }
    }
}

/// A message the search found (Talk's `talk-message` provider).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MessageHit {
    /// Its conversation, and that conversation's name as the list has it (empty if it is not in the list).
    pub token: String,
    pub conversation_name: String,
    pub message_id: i64,
    /// The server's line for it: "Alice in Design review".
    pub title: String,
    /// The text around the match.
    pub excerpt: String,
    /// When it was posted, in seconds since the epoch.
    pub timestamp: i64,
}

/// A page of found messages.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MessageHits {
    pub hits: Vec<MessageHit>,
    /// For the next page; none after the last.
    pub cursor: Option<String>,
}

/// Someone found by name (Nextcloud's autocomplete), for Go to Conversation and the search's From: token.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PersonHit {
    pub user_id: String,
    pub name: String,
    /// The line under the name (their user id, or what else tells them apart).
    pub detail: String,
    /// The one-to-one with them, when the list has one.
    pub one_to_one: Option<String>,
}

impl From<Status> for StatusType {
    fn from(status: Status) -> Self {
        match status {
            Status::Online => StatusType::Online,
            Status::Away => StatusType::Away,
            Status::Busy => StatusType::Busy,
            Status::DoNotDisturb => StatusType::Dnd,
            Status::Invisible => StatusType::Invisible,
            Status::Offline => StatusType::Offline,
            Status::Other => StatusType::Other,
        }
    }
}

/// What a screen reader says for a row, in Linux's words: "Release planning, 12:48: Leon: can you check. 3 unread
/// messages, mentioned. A call is on". `time` as the row shows it.
#[uniffi::export]
pub fn row_label(row: ConversationRow, time: String) -> String {
    let preview = RowPreview { draft: row.draft, text: row.preview.clone() };
    core_conversations::row_label(&row.name, row.presence.map(Into::into), &time, &preview.spoken(), row.unread, row.mentioned, row.has_call)
}

/// An unread capsule's text for a count: "7", "99+" above 99, "@" for a mention (`vox_core::sidebar::capsule_text`),
/// for a badge that is not a row's (the Archived header's).
#[uniffi::export]
pub fn capsule_text(count: u32, mentioned: bool) -> String {
    sidebar::capsule_text(count, mentioned)
}

/// Every choice of the filter's Show section, in the menu's order.
#[uniffi::export]
pub fn list_shows() -> Vec<ListShow> {
    Show::ALL.into_iter().map(Into::into).collect()
}

/// A filter's name in the settings.
#[uniffi::export]
pub fn list_show_key(show: ListShow) -> String {
    Show::from(show).key().to_string()
}

/// The filter to open with, from the one kept: never Archived.
#[uniffi::export]
pub fn list_show_at_launch(key: String) -> ListShow {
    Show::at_launch(&key).into()
}

/// Whether a filter is kept for the next launch: every one but Archived.
#[uniffi::export]
pub fn list_show_remembered(show: ListShow) -> bool {
    Show::from(show).remembered()
}

/// Whether the filter's menu offers `show`: Archived only where the server archives, or while it shows.
#[uniffi::export]
pub fn list_show_offered(show: ListShow, can_archive: bool, current: ListShow) -> bool {
    Show::from(show).offered(can_archive, current.into())
}

/// Whether the row one opened stays while `show` shows, once read, until another is opened.
#[uniffi::export]
pub fn list_show_holds_open_row(show: ListShow) -> bool {
    Show::from(show).holds_open_row()
}

/// A filter's name, in the menu and over the list.
#[uniffi::export]
pub fn list_show_title(show: ListShow) -> String {
    Show::from(show).title().to_string()
}

/// What the list says while `show` keeps nothing; none for All Conversations.
#[uniffi::export]
pub fn list_show_empty(show: ListShow) -> Option<ListShowEmpty> {
    Show::from(show).empty().map(|(title, description)| ListShowEmpty { title: title.to_string(), description: description.to_string() })
}

/// The Manual order after a row is dragged to just before `before` (or to the end), given the order shown.
#[uniffi::export]
pub fn move_in_order(shown: Vec<String>, moved: String, before: Option<String>) -> Vec<String> {
    core_conversations::move_in_order(&shown, &moved, before.as_deref())
}

/// The order to show while the pointer moves over the list: the rows shown keep their places, new ones come below.
#[uniffi::export]
pub fn held_order(shown: Vec<String>, wanted: Vec<String>) -> Vec<String> {
    sidebar::held_order(&shown, &wanted)
}

/// Next or Previous Conversation (and Unread, given the unread rows alone): the conversation `by` rows on from `open`
/// in the list as shown, wrapping round.
#[uniffi::export]
pub fn step_conversation(shown: Vec<String>, open: Option<String>, by: i32) -> Option<String> {
    sidebar::step(&shown, open.as_deref(), by as isize)
}

/// How long the rows hold still after the pointer moved over the list, in milliseconds.
#[uniffi::export]
pub fn pointer_rest_millis() -> u64 {
    u64::try_from(sidebar::POINTER_REST.as_millis()).unwrap_or(u64::MAX)
}

impl Account {
    fn own_user(&self) -> String {
        self.driver.session().map(|session| session.account.user_id).unwrap_or_default()
    }

    pub(crate) fn rows<'a>(&self, conversations: impl IntoIterator<Item = &'a Conversation>) -> Vec<ConversationRow> {
        let session = self.driver.session();
        let own_user = session.as_ref().map(|session| session.account.user_id.clone()).unwrap_or_default();
        let drafts = session.as_ref().map(|session| self.files.drafts(&session.account.key())).unwrap_or_default();
        let link = |token: &str| session.as_ref().map(|session| session.client.conversation_link(token)).unwrap_or_default();
        let talk = session.as_ref().map_or_else(crate::allowed::nothing_known, Session::talk);
        let list = self.driver.list();
        conversations
            .into_iter()
            .map(|conversation| ConversationRow::of(conversation, sidebar::row_unread(&list, conversation), &own_user, drafts.get(&conversation.token), link(&conversation.token), &talk))
            .collect()
    }

    /// Tells the listener the list changed, after an action of the list's own.
    fn list_changed(&self) {
        self.listener.event(AccountEvent::ListUpdated { removed: Vec::new() });
    }
}

#[uniffi::export]
impl Account {
    /// The list in its sections, in `order` (`manual`, the account's own order for Manual, by token), found by
    /// `search` (the search field's text; empty for none, and then narrowed by `show`). `open` is the open row and
    /// `shown` the rows this filter showed last (empty after it changed), for the row one opened staying once read
    /// (`vox_core::list_filter::rows`). `archived_badge_all`: the Archived badge counts every unread one rather than
    /// those that need the person.
    #[allow(clippy::too_many_arguments)]
    pub fn conversations(&self, order: ListOrder, manual: Vec<String>, search: String, show: ListShow, open: Option<String>, shown: Vec<String>, archived_badge_all: bool) -> ConversationSections {
        let list = self.driver.list();
        let wanted = sidebar::Wanted { order: order.into(), manual: &manual, search: &search, filter: ListFilter::new(show.into()), open: open.as_deref(), shown: &shown, count_all: archived_badge_all };
        let sections = sidebar::sections(&list, &wanted);
        let can_archive = self.driver.session().is_some_and(|session| session.talk().has("archived-conversations-v2"));
        ConversationSections {
            favorites: self.rows(sections.favorites),
            conversations: self.rows(sections.conversations),
            shown: self.rows(sections.shown),
            archived_badge: u32::try_from(sections.archived_badge).unwrap_or(u32::MAX),
            archived_attention: sections.archived_attention,
            can_archive,
        }
    }

    /// One conversation's row, as the list has it now.
    pub fn conversation(&self, token: String) -> Option<ConversationRow> {
        let conversation = self.driver.conversation(&token)?;
        self.rows([&conversation]).pop()
    }

    /// Go to Conversation's matches for what is typed, at most `limit` (`vox_core::sidebar::quick_switch`).
    pub fn quick_switch(&self, term: String, limit: u32) -> Vec<ConversationRow> {
        let list = self.driver.list();
        self.rows(sidebar::quick_switch(&list, &term, limit as usize))
    }

    /// The conversation open in the main window or a window of its own (none: none is): the list follows its read
    /// marks and newest message, and its notifications are not posted while the app is in use.
    pub fn set_open(&self, token: Option<String>) {
        // Opening one takes its notifications off the screen (SPEC.md, "Notifications").
        self.withdraw(self.driver.set_open(token.as_deref()));
    }

    /// Fetches the list now (Try Again's kin, and coming back from a sleep).
    pub fn refresh(&self) {
        self.driver.refresh();
    }

    /// Favourite or not.
    pub async fn set_favorite(&self, token: String, favorite: bool) -> Result<(), BridgeError> {
        let driver = self.driver.clone();
        let result = cancellable(None, async move { Ok(driver.set_favorite(&token, favorite).await?) }).await;
        self.list_changed();
        result
    }

    /// Archive or Unarchive: the same every time; the app offers Undo (Edit > Undo Archive).
    pub async fn set_archived(&self, token: String, archived: bool) -> Result<(), BridgeError> {
        let driver = self.driver.clone();
        let result = cancellable(None, async move { Ok(driver.set_archived(&token, archived).await?) }).await;
        self.list_changed();
        result
    }

    /// Mark as Read, up to the last message.
    pub async fn mark_read(&self, token: String) -> Result<(), BridgeError> {
        let driver = self.driver.clone();
        let result = cancellable(None, async move { driver.mark_read(&token).await.map_err(BridgeError::from) }).await;
        self.list_changed();
        // Its notifications go, here as on the server.
        result.map(|read| self.withdraw(read.withdraw))
    }

    /// Puts a conversation's read marker at `marker`: Undo after Mark Unread from Here, once its timeline has closed.
    pub async fn move_read_marker(&self, token: String, marker: i64) -> Result<(), BridgeError> {
        let Some(session) = self.driver.session() else { return Ok(()) };
        let driver = self.driver.clone();
        let result = cancellable(None, async move {
            driver.forget_read_mark(&token);
            if let Some(conversation) = session.client.mark_read(&IntentTicket::person(), &token, marker).await? {
                driver.hold_change(conversation);
            }
            Ok(())
        })
        .await;
        self.list_changed();
        result
    }

    /// Mark as Unread.
    pub async fn mark_unread(&self, token: String) -> Result<(), BridgeError> {
        let driver = self.driver.clone();
        let result = cancellable(None, async move { Ok(driver.mark_unread(&token).await?) }).await;
        self.list_changed();
        result
    }

    /// The conversation's notifications.
    pub async fn set_notifications(&self, token: String, level: Notifications) -> Result<(), BridgeError> {
        let driver = self.driver.clone();
        let result = cancellable(None, async move { Ok(driver.set_notification_level(&token, level.into()).await?) }).await;
        self.list_changed();
        result
    }

    /// Leave Conversation, once the person said so.
    pub async fn leave(&self, token: String) -> Result<(), BridgeError> {
        let driver = self.driver.clone();
        let asked = token.clone();
        let result = cancellable(None, async move { Ok(driver.leave(&asked).await?) }).await;
        if result.is_ok() {
            crate::timeline::locked(&self.reading_places).forget(&token);
        }
        let removed = if result.is_ok() { vec![token] } else { Vec::new() };
        self.listener.event(AccountEvent::ListUpdated { removed });
        result
    }

    /// The one-to-one with a user: the one there is, or a new one. Its token.
    pub async fn one_to_one(&self, user_id: String) -> Result<String, BridgeError> {
        let driver = self.driver.clone();
        let result = cancellable(None, async move { Ok(driver.one_to_one(&user_id).await?.token) }).await;
        self.list_changed();
        result
    }

    /// People whose names match `term`, for Go to Conversation and the search's From: token: users only, at most
    /// `limit`, each with the one-to-one the list has with them.
    pub async fn people(&self, term: String, limit: u32) -> Result<Vec<PersonHit>, BridgeError> {
        let Some(session) = self.driver.session() else { return Ok(Vec::new()) };
        let own_user = session.account.user_id.clone();
        let suggestions = cancellable(None, async move {
            Ok(session.client.people_search(&term, "new", &[talk_api::participants::ParticipantSource::Users], limit).await?)
        })
        .await?;
        let list = self.driver.list();
        let one_to_one = |user_id: &str| {
            list.all()
                .find(|conversation| conversation.kind == ConversationType::OneToOne && conversation.name == user_id)
                .map(|conversation| conversation.token.clone())
        };
        Ok(suggestions
            .into_iter()
            .filter_map(vox_core::people::Person::from_suggestion)
            .filter(|person| person.is_user() && person.id != own_user)
            .map(|person| PersonHit { one_to_one: one_to_one(&person.id), detail: person.detail().to_string(), user_id: person.id, name: person.name })
            .collect())
    }

    /// Messages matching `term` in every conversation, or in one (`conversation`, a token: the In: token), or by one
    /// author (`person`, a user id: the From: token), a page at a time (`cursor`, the last page's).
    pub async fn search_messages(
        &self,
        term: String,
        conversation: Option<String>,
        person: Option<String>,
        cursor: Option<String>,
    ) -> Result<MessageHits, BridgeError> {
        let Some(session) = self.driver.session() else { return Ok(MessageHits { hits: Vec::new(), cursor: None }) };
        let page = cancellable(None, async move {
            let mut query = MessageSearch::new(&term);
            query.conversation = conversation.as_deref();
            query.person = person.as_deref();
            query.cursor = cursor;
            query.limit = 25;
            Ok(session.client.search_messages(&query).await?)
        })
        .await?;
        let list = self.driver.list();
        let hits = page
            .hits
            .into_iter()
            .map(|hit| MessageHit {
                conversation_name: list.get(&hit.token).map(|conversation| conversation.display_name.clone()).unwrap_or_default(),
                token: hit.token,
                message_id: hit.message_id,
                title: hit.title,
                excerpt: one_line(&hit.excerpt),
                timestamp: hit.timestamp,
            })
            .collect();
        Ok(MessageHits { hits, cursor: page.cursor.filter(|_| page.has_more) })
    }

    /// A conversation's picture (`dark`: the dark appearance's), as the server has it.
    pub async fn picture(&self, token: String, dark: bool) -> Result<PictureData, BridgeError> {
        let session = ready_session(&self.driver).await?;
        let bytes = cancellable(None, async move { Ok(session.client.conversation_avatar(&token, dark).await?) }).await?;
        Ok(PictureData::of(bytes))
    }

    /// The account's own picture at `size` pixels (Nextcloud's sizes: 64, 128, 256, 512).
    pub async fn own_picture(&self, size: u32, dark: bool) -> Result<PictureData, BridgeError> {
        let session = ready_session(&self.driver).await?;
        let user = self.own_user();
        let bytes = cancellable(None, async move { Ok(session.client.user_avatar(&user, size, dark).await?) }).await?;
        Ok(PictureData::of(bytes))
    }

    /// Sets the account's status; [`AccountEvent::OwnStatus`] follows with the server's.
    pub async fn set_status(&self, status: Status) -> Result<(), BridgeError> {
        let driver = self.driver.clone();
        cancellable(None, async move { Ok(driver.set_status(status.into()).await?) }).await
    }

    /// Set Status Message…'s sheet: the message and emoji as the server has them now (set elsewhere too), the
    /// server's suggestions, and the Clear After choices, as Linux's dialog asks for them. Suggestions the server does
    /// not give leave the list empty.
    pub async fn status_message_form(&self) -> Result<StatusMessageForm, BridgeError> {
        let session = ready_session(&self.driver).await?;
        if !self.driver.statuses_offered() {
            return Err(talk_api::Error::NotOffered { what: "statuses" }.into());
        }
        cancellable(None, async move {
            let (own, predefined) = tokio::join!(session.client.own_status(), session.client.predefined_statuses());
            let predefined = predefined.unwrap_or_default();
            let own = own?.map(|own| vox_core::user_status::fill_predefined(own, &predefined));
            // A message whose time has passed is not offered again (Nextcloud clears it later, by a job).
            let shown = own.map(|own| vox_core::user_status::shown(own.status, own.icon.as_deref(), own.message.as_deref(), own.clear_at, vox_core::now_seconds(), true));
            Ok(StatusMessageForm {
                icon: shown.as_ref().and_then(|shown| shown.icon.clone()),
                message: shown.and_then(|shown| shown.message).unwrap_or_default(),
                suggestions: predefined.iter().map(StatusSuggestion::of).collect(),
                clear_choices: status_clear_choices(),
            })
        })
        .await
    }

    /// Set in the sheet: the message typed and the emoji chosen, or the suggestion `picked` while they are still as it
    /// gave them, until the Clear After choice at `clear_choice` (`vox_core::user_status::message_change` and
    /// `clear_at`, with the system's offset from UTC now); nothing typed clears it. [`AccountEvent::OwnStatus`]
    /// follows.
    pub async fn change_status_message(&self, message: String, icon: Option<String>, picked: Option<StatusSuggestion>, clear_choice: u32, clock: Arc<dyn crate::scheduled::LocalClock>) -> Result<(), BridgeError> {
        use vox_core::user_status::{self as core_status, MessageChange};
        let session = ready_session(&self.driver).await?;
        if !self.driver.statuses_offered() {
            return Err(talk_api::Error::NotOffered { what: "statuses" }.into());
        }
        let picked = picked.map(|picked| talk_api::user_status::PredefinedStatus { id: picked.id, icon: picked.icon, message: picked.message, clear_at: None });
        let change = core_status::message_change(&message, icon.as_deref(), picked.as_ref());
        let rule = core_status::clear_choices().into_iter().nth(clear_choice as usize).and_then(|(_, rule)| rule);
        let now = vox_core::now_seconds();
        let clear_at = core_status::clear_at(rule.as_ref(), now, i64::from(clock.offset_at(now)));
        let driver = self.driver.clone();
        cancellable(None, async move {
            let result = match change {
                MessageChange::Predefined { id } => session.client.set_predefined_status_message(&IntentTicket::person(), &id, clear_at).await.map(|_| ()),
                MessageChange::Clear => session.client.clear_status_message(&IntentTicket::person()).await,
                MessageChange::Custom { icon, message } => session.client.set_custom_status_message(&IntentTicket::person(), icon.as_deref(), &message, clear_at).await.map(|_| ()),
            };
            driver.refresh_own_status();
            Ok(result?)
        })
        .await
    }

    /// Clear Message: the message and its emoji gone, the status kept. [`AccountEvent::OwnStatus`] follows.
    pub async fn clear_status_message(&self) -> Result<(), BridgeError> {
        let session = ready_session(&self.driver).await?;
        if !self.driver.statuses_offered() {
            return Err(talk_api::Error::NotOffered { what: "statuses" }.into());
        }
        let driver = self.driver.clone();
        cancellable(None, async move {
            let result = session.client.clear_status_message(&IntentTicket::person()).await;
            driver.refresh_own_status();
            Ok(result?)
        })
        .await
    }
}

/// What Set Status Message…'s sheet starts from ([`Account::status_message_form`]).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StatusMessageForm {
    /// The message's emoji, where it has one.
    pub icon: Option<String>,
    /// The message, empty for none.
    pub message: String,
    /// The server's suggestions, in its order.
    pub suggestions: Vec<StatusSuggestion>,
    /// Clear After's choices, translated, Don't Clear first ([`status_clear_choices`]).
    pub clear_choices: Vec<String>,
}

/// One of the server's suggested messages ("In a meeting"), with its own Clear After choice.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct StatusSuggestion {
    pub id: String,
    pub icon: String,
    pub message: String,
    /// Which of [`StatusMessageForm::clear_choices`] picking it chooses.
    pub clear_choice: u32,
}

impl StatusSuggestion {
    fn of(status: &talk_api::user_status::PredefinedStatus) -> Self {
        let clear_choice = vox_core::user_status::clear_choice_of(status.clear_at.as_ref()) as u32;
        StatusSuggestion { id: status.id.clone(), icon: status.icon.clone(), message: status.message.clone(), clear_choice }
    }
}

/// When a status message clears by itself, as offered (`vox_core::user_status::clear_choices`), translated.
#[uniffi::export]
pub fn status_clear_choices() -> Vec<String> {
    vox_core::user_status::clear_choices().into_iter().map(|(title, _)| vox_core::i18n::tr(title).to_string()).collect()
}

/// The gate on opening a conversation in passing (`vox_core::conversations::Passing`): the arrow keys move the
/// selection at once, and the conversation opens once it rests ([`Passing::moved_to`], then [`Passing::rested`]
/// after that long); a click opens at once ([`Passing::opened`]).
#[derive(Default, uniffi::Object)]
pub struct Passing {
    gate: Mutex<core_conversations::Passing>,
}

#[uniffi::export]
impl Passing {
    #[uniffi::constructor]
    pub fn new() -> Arc<Passing> {
        Arc::new(Passing::default())
    }

    /// The selection moved to `token` by the keyboard: how long to wait, in milliseconds, before asking
    /// [`Passing::rested`].
    pub fn moved_to(&self, token: String) -> u64 {
        let wait = self.gate.lock().unwrap_or_else(std::sync::PoisonError::into_inner).moved_to(&token, Instant::now());
        u64::try_from(wait.as_millis()).unwrap_or(u64::MAX)
    }

    /// The conversation to open, once the selection rested on it; none while it still moves, or once opened.
    pub fn rested(&self) -> Option<String> {
        self.gate.lock().unwrap_or_else(std::sync::PoisonError::into_inner).rested(Instant::now())
    }

    /// A conversation opened another way (a click, Go to Conversation): nothing waits to open.
    pub fn opened(&self) {
        self.gate.lock().unwrap_or_else(std::sync::PoisonError::into_inner).opened();
    }
}

/// Text on one line: runs of white space (line breaks among them) become one space.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_suggestion_carries_its_clear_after_choice() {
        let list: Vec<talk_api::user_status::PredefinedStatus> = serde_json::from_str(
            r#"[{"id":"meeting","icon":"📅","message":"In a meeting","clearAt":{"type":"period","time":3600}},
            {"id":"vacationing","icon":"🌴","message":"Vacationing","clearAt":null}]"#,
        )
        .unwrap();
        let suggestions: Vec<StatusSuggestion> = list.iter().map(StatusSuggestion::of).collect();
        assert_eq!((suggestions[0].clear_choice, suggestions[1].clear_choice), (3, 0));
        let choices = status_clear_choices();
        assert_eq!((choices.len(), choices[0].as_str(), choices[3].as_str()), (7, "Don't Clear", "1 Hour"));
    }

    fn conversation(json: serde_json::Value) -> Conversation {
        let mut base = serde_json::json!({
            "id": 1, "token": "t", "type": 2, "displayName": "Release planning", "participantType": 3, "lastActivity": 10,
            "permissions": 254, "readOnly": 0
        });
        base.as_object_mut().unwrap().extend(json.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    fn own_unread(conversation: &Conversation) -> sidebar::RowUnread {
        sidebar::row_unread(&vox_core::conversations::ConversationList::default(), conversation)
    }

    #[test]
    fn a_row_carries_the_cores_words_and_marks() {
        let group = conversation(serde_json::json!({
            "unreadMessages": 3, "unreadMention": true, "hasCall": true, "isFavorite": true, "notificationLevel": 0,
            "lastMessage": {"id": 5, "token": "t", "actorType": "users", "actorId": "leon", "actorDisplayName": "Leon",
                "timestamp": 10, "message": "can you check", "messageType": "comment", "systemMessage": ""}
        }));
        let row = ConversationRow::of(&group, own_unread(&group), "alice", None, "https://cloud.example.com/index.php/call/t".into(), &crate::allowed::nothing_known());
        assert_eq!(row.preview, "Leon: can you check");
        assert!(row.badge_accent && row.has_call && row.favorite && !row.draft);
        assert_eq!(row.capsule, "@", "a mention says @");
        assert_eq!(row.presence, None, "a group has no dot");
        assert_eq!(row.notifications, Notifications::MentionsOnly, "a group's default is mentions");
        assert_eq!(row_label(row.clone(), "12:48".into()), "Release planning, 12:48: Leon: can you check. 3 unread messages, mentioned. A call is on");

        let draft = vox_core::drafts::Draft { text: "see you".into(), ..Default::default() };
        let one = conversation(serde_json::json!({"type": 1, "name": "bob", "status": "dnd", "statusMessage": "Away today", "unreadMessages": 1}));
        let row = ConversationRow::of(&one, own_unread(&one), "alice", Some(&draft), String::new(), &crate::allowed::nothing_known());
        assert_eq!((row.preview.as_str(), row.draft), ("see you", true));
        assert_eq!(row.other_status, Some(Status::DoNotDisturb));
        assert_eq!(row.status_message.as_deref(), Some("Away today"));
        assert!(row.badge_accent, "a one-to-one's count is in the accent colour");
        assert_eq!(row.capsule, "1");
        assert_eq!(row.presence, Some(crate::account::StatusColour::DoNotDisturb));
        assert_eq!(row.notifications, Notifications::AllMessages);
        assert_eq!(row_label(row.clone(), String::new()), "Release planning, Do Not Disturb: Draft: see you. 1 unread message");

        let quiet = conversation(serde_json::json!({"unreadMessages": 140, "notificationLevel": 3}));
        let row = ConversationRow::of(&quiet, own_unread(&quiet), "alice", None, String::new(), &crate::allowed::nothing_known());
        assert_eq!((row.capsule.as_str(), row.badge_accent), ("99+", false), "notifications off: grey, 99+ above 99");
    }

    #[test]
    fn pictures_are_told_apart() {
        let emoji = r##"<svg><rect fill="#9141ac"/><text>🤩</text></svg>"##.as_bytes().to_vec();
        assert_eq!(PictureData::of(emoji), PictureData::Emoji { emoji: "🤩".into(), colour: "9141ac".into() });
        let icon = br##"<?xml version="1.0"?><svg viewBox="0 0 44 44"><rect fill="#6B6B6B"/><path d="M1"/></svg>"##.to_vec();
        assert!(matches!(PictureData::of(icon), PictureData::Vector { .. }));
        assert!(matches!(PictureData::of(b"\x89PNG\r\n".to_vec()), PictureData::Raster { .. }));
    }

    #[test]
    fn an_excerpt_is_one_line() {
        assert_eq!(one_line("…list\n* Manage  notifications\n"), "…list * Manage notifications");
    }

    #[test]
    fn the_gate_opens_where_the_selection_rests() {
        let passing = Passing::new();
        assert_eq!(passing.moved_to("a".into()), 300);
        assert_eq!(passing.rested(), None, "not rested yet");
        passing.opened();
        std::thread::sleep(std::time::Duration::from_millis(320));
        assert_eq!(passing.rested(), None, "opened another way");
        assert_eq!(move_in_order(vec!["a".into(), "b".into()], "b".into(), Some("a".into())), ["b", "a"]);
        assert_eq!(pointer_rest_millis(), 4000);
    }
}
