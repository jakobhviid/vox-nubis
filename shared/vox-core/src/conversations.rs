//! The conversation list: kept by token, updated from full and incremental lists, in the order the app shows.
//!
//! Order: favourites first, then by last activity, newest first, as Talk's web app has it; archived conversations
//! apart, in the same order. An incremental list (`modifiedSince`) misses conversations the account left or was
//! removed from, so a full list replaces the known set now and then ([`ConversationList::needs_full_refresh`]).

use std::collections::HashMap;
use talk_api::chat::Message;
use talk_api::conversations::{Conversation, ConversationList as Fetched};
use crate::i18n::{fill, tr, tr_n};

/// How often a full list replaces incremental ones, in seconds.
pub const FULL_REFRESH_EVERY: i64 = 300;
/// A window coming back into use fetches a full list when the last is older than this, in seconds
/// ([`ConversationList::due_on_return`]).
pub const FULL_ON_RETURN_AFTER: i64 = 60;

#[derive(Clone, Debug, Default)]
pub struct ConversationList {
    by_token: HashMap<String, Conversation>,
    modified_before: Option<i64>,
    talk_hash: Option<String>,
    last_full: Option<i64>,
}

/// The orders the conversation list can be in (SPEC.md, "The conversation list"); favourites come first in each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    LatestActivity,
    OldestActivity,
    Name,
    /// Unread first, those that mention the account before the rest, then by latest activity.
    UnreadFirst,
    /// The person's own order, by dragging.
    Manual,
}

impl SortOrder {
    pub const ALL: [SortOrder; 5] = [Self::LatestActivity, Self::OldestActivity, Self::Name, Self::UnreadFirst, Self::Manual];

    /// Its name in the settings.
    pub fn key(self) -> &'static str {
        match self {
            Self::LatestActivity => "latest",
            Self::OldestActivity => "oldest",
            Self::Name => "name",
            Self::UnreadFirst => "unread",
            Self::Manual => "manual",
        }
    }

    /// From its name in the settings; the default for anything else.
    pub fn parse(key: &str) -> Self {
        Self::ALL.into_iter().find(|order| order.key() == key).unwrap_or_default()
    }
}

/// The last message in one line, as the conversation list shows it under the name: "You: ..." for the account's own,
/// "Name: ..." for someone else's in a group, the text alone in a one-to-one; Markdown without its marks; a system
/// message names people without the `@` of a mention. A call's start, end or miss is marked with an icon beside it, not in the text
/// ([`last_message_is_call`]), as an emoji is drawn only where the system has an emoji font. A sensitive conversation
/// shows none: Talk leaves its last message out of the list, and the open one's row, which follows its timeline
/// ([`follow_timeline`]), must not put it back.
pub fn last_message_preview(conversation: &Conversation, own: &crate::store::identities::Own) -> String {
    use talk_api::conversations::ConversationType;
    if conversation.is_sensitive {
        return String::new();
    }
    let Some(message) = conversation.last_message.as_ref() else { return String::new() };
    let one_line = |text: String| text.split_whitespace().collect::<Vec<_>>().join(" ");
    if message.is_system() {
        return one_line(talk_api::rich::names_text(&message.message, &message.message_parameters));
    }
    let text = talk_api::rich::plain_text(&message.message, &message.message_parameters);
    // A Markdown message without its marks: "## Settings" is "Settings", as a reply's quote shows it.
    let text = one_line(if message.markdown { crate::text::markdown_plain(&text) } else { text });
    if own.is_mine(message) {
        // Translators: the conversation list's preview of one's own last message. {text} is the message.
        fill(tr("You: {text}"), &[("text", &text)])
    } else if conversation.kind == ConversationType::OneToOne || message.actor_display_name.is_empty() {
        text
    } else {
        format!("{}: {text}", message.actor_display_name)
    }
}

/// What a row shows under the name: the draft when one is typed there, marked "Draft:" (in the accent colour), as
/// Slack and Messages show one; the last message otherwise ([`last_message_preview`]). A draft that only replies,
/// with nothing typed, shows the last message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowPreview {
    pub draft: bool,
    /// The text after the mark, on one line.
    pub text: String,
}

impl RowPreview {
    pub fn new(conversation: &Conversation, own: &crate::store::identities::Own, draft: Option<&crate::drafts::Draft>) -> Self {
        match draft.filter(|draft| !draft.text.trim().is_empty()) {
            // Mentions by name, as the timeline shows them, where the draft kept their names.
            Some(draft) => {
                let text = crate::composer::readable_text(&crate::composer::parts_of(&draft.text, &draft.mentions));
                Self { draft: true, text: text.split_whitespace().collect::<Vec<_>>().join(" ") }
            }
            None => Self { draft: false, text: last_message_preview(conversation, own) },
        }
    }

    /// The preview as one string, the mark with it, for a screen reader's [`row_label`].
    pub fn spoken(&self) -> String {
        // Translators: what a screen reader says for a conversation whose typed and unsent message shows in the
        // list. {text} is that message.
        if self.draft { fill(tr("Draft: {text}"), &[("text", &self.text)]) } else { self.text.clone() }
    }
}

/// Whether the last message is a call's start, end or miss, which the list marks with a call icon.
pub fn last_message_is_call(conversation: &Conversation) -> bool {
    conversation.last_message.as_ref().is_some_and(|message| message.is_system() && message.system_message.starts_with("call_"))
}

/// System messages that change the conversation's settings (what the person may do there among them: read-only, the
/// lobby, a moderator's role): a newer one in the open timeline fetches the conversation at once.
const SETTING_CHANGES: [&str; 21] = [
    "read_only",
    "read_only_off",
    "conversation_renamed",
    "description_set",
    "description_removed",
    "lobby_none",
    "lobby_non_moderators",
    "lobby_timer_reached",
    "listable_none",
    "listable_users",
    "listable_all",
    "guests_allowed",
    "guests_disallowed",
    "password_set",
    "password_removed",
    "message_expiration_enabled",
    "message_expiration_disabled",
    "avatar_set",
    "avatar_removed",
    "moderator_promoted",
    "moderator_demoted",
];

/// System messages that start or end the conversation's call: the call's buttons follow the conversation fetched after
/// one, not the list's next refresh up to 30 seconds later.
const CALL_CHANGES: [&str; 5] = ["call_started", "call_ended", "call_ended_everyone", "call_missed", "call_tried"];

/// Whether a system message changes the conversation as the list has it, so that the open conversation fetches it at
/// once (Client Push says nothing of such changes), and its composer, menus and call buttons follow it.
pub fn changes_conversation(system_message: &str) -> bool {
    SETTING_CHANGES.contains(&system_message) || CALL_CHANGES.contains(&system_message)
}

/// The open conversation's subtitle: `line` (the other person's presence in a one-to-one, "4 people · 1 online" in a
/// group), led by "In a call" while this client is in the conversation's call or on its way in, or "On hold" while
/// its call there is on hold (`own`, the call buttons' state; in a one-to-one the call says it all), and by a quiet
/// "Archived" while the conversation is archived (SPEC.md, "Archived conversations").
pub fn header_subtitle(own: crate::calls::Buttons, archived: bool, one_to_one: bool, line: &str) -> String {
    use crate::calls::Buttons;
    let alone = one_to_one || line.is_empty();
    let line = match own {
        // Translators: the open conversation's subtitle while one is in its call.
        Buttons::Joining | Buttons::InCall if alone => tr("In a call").to_string(),
        // Translators: the open conversation's subtitle while one is in its call. {line} is the rest of the subtitle
        // ("4 people · 1 online").
        Buttons::Joining | Buttons::InCall => fill(tr("In a call · {line}"), &[("line", &line)]),
        // Translators: the open conversation's subtitle while one's own call in it is on hold (call waiting's Hold &
        // Answer).
        Buttons::OnHold if alone => tr("On hold").to_string(),
        // Translators: the open conversation's subtitle while one's own call in it is on hold. {line} is the rest of
        // the subtitle ("4 people · 1 online").
        Buttons::OnHold => fill(tr("On hold · {line}"), &[("line", &line)]),
        Buttons::Start { .. } | Buttons::Join => line.to_string(),
    };
    match (archived, line.is_empty()) {
        (false, _) => line,
        // Translators: the open conversation's subtitle while it is archived (out of the conversation list).
        (true, true) => tr("Archived").to_string(),
        // Translators: the open conversation's subtitle while it is archived. {line} is the rest of the subtitle
        // ("4 people · 1 online", "Away").
        (true, false) => fill(tr("Archived · {line}"), &[("line", &line)]),
    }
}

/// Whether a message the person just wrote into the conversation from the app unarchives it (SPEC.md, "Archived
/// conversations"; `driver::AccountDriver::wrote`): where it is archived. What the timeline shows decides nothing
/// (a sensitive conversation's list has no last message to tell one's own message just sent from one found as it
/// opened, or written in another client).
pub fn unarchives_after_writing(conversation: &Conversation) -> bool {
    conversation.is_archived
}

/// The open conversation's row follows its timeline: given the newest message the timeline shows, the conversation
/// with it as the last message when it is newer than the list's (a message, a pin's notice) or the same one changed
/// (edited, deleted), and its activity at least that message's time. None when the list has it already. A proxy's
/// copy of a federated conversation lists its last message without an id (0): compared by time then, so a message
/// that came after the timeline's newest is not covered by it (nor its id taken for Mark as Read).
pub fn follow_timeline(conversation: &Conversation, newest: &Message) -> Option<Conversation> {
    let same = |last: &Message| last.message == newest.message && last.message_type == newest.message_type && last.last_edit_timestamp == newest.last_edit_timestamp;
    match &conversation.last_message {
        Some(last) if last.id == 0 && (last.timestamp > newest.timestamp || (last.timestamp == newest.timestamp && same(last))) => None,
        Some(last) if last.id > newest.id || (last.id == newest.id && same(last)) => None,
        _ => {
            let mut followed = conversation.clone();
            followed.last_message = Some(newest.clone());
            followed.last_activity = followed.last_activity.max(newest.timestamp);
            Some(followed)
        }
    }
}

/// Whether new messages in a conversation alert, as its notification level allows: always, on mention, or never;
/// one-to-ones always by default. The top bar icon's unread mark counts those that do.
pub fn alerts(conversation: &Conversation) -> bool {
    use talk_api::conversations::ConversationType;
    match conversation.notification_level {
        3 => false,
        2 => conversation.unread_mention,
        0 if conversation.kind != ConversationType::OneToOne => conversation.unread_mention,
        _ => true,
    }
}

/// Whether a conversation's notifications are off (Talk's level Never), which its row marks with a crossed-out bell
/// (DESIGN.md, "The main window"; docs/mac-design.md, "The sidebar").
pub fn notifications_off(conversation: &Conversation) -> bool {
    conversation.notifications().effective(conversation.kind) == talk_api::conversations::NotificationLevel::Never
}

/// The words for that bell: its tooltip, and the sentence a screen reader hears at the end of the row.
pub fn notifications_off_words() -> &'static str {
    // Translators: the tooltip of the crossed-out bell on a conversation's row, and what a screen reader says at the
    // end of the row, when the conversation's notifications are off.
    tr("Notifications off")
}

/// The words for a row's waiting look, the clock before its time while a change made here waits for the server to be
/// reached again (`AccountDriver::waiting_for_server`): its tooltip, and the sentence a screen reader hears at the end
/// of the row.
pub fn waiting_words() -> &'static str {
    // Translators: the tooltip of the clock on a conversation's row, and what a screen reader says at the end of the
    // row, while a change made to it (a favourite, archived, read) waits for the server to be reached again.
    tr("Waiting for the server")
}

/// Whether an archived conversation needs the person: an unread mention, an unread message in a one-to-one, or a
/// call on. Plain unread messages in a group do not, so the archive stays calm.
pub fn needs_attention(conversation: &Conversation) -> bool {
    use talk_api::conversations::ConversationType;
    conversation.unread_mention || conversation.has_call || (conversation.kind == ConversationType::OneToOne && conversation.unread_messages > 0)
}

/// The Archived badge on the list's filter: how many archived conversations need the person ([`needs_attention`]), or, with
/// `count_all`, how many have anything unread (or a call). Zero shows no badge.
pub fn archived_badge<'a>(archived: impl IntoIterator<Item = &'a Conversation>, count_all: bool) -> usize {
    archived
        .into_iter()
        .filter(|conversation| needs_attention(conversation) || (count_all && conversation.unread_messages > 0))
        .count()
}

/// An unread count in words, for a badge's accessible label: "1 unread message", "4 unread messages, mentioned".
pub fn unread_words(count: u32, mentioned: bool) -> String {
    // Translators: what a screen reader says for a conversation's unread badge.
    let words = fill(tr_n("{count} unread message", "{count} unread messages", u64::from(count)), &[("count", &count)]);
    // Translators: what a screen reader says for a conversation's unread badge when one was mentioned. {words} is
    // "4 unread messages".
    if mentioned { fill(tr("{words}, mentioned"), &[("words", &words)]) } else { words }
}

/// What a screen reader says for a conversation's row, in the order the eye reads it: "Carol, Away, 08:56: can you
/// check the notes. 4 unread messages, mentioned. A call is on". `time` and `preview` as the row shows them;
/// `presence`, the dot on a one-to-one's picture, said in words after the name. The preview is said as
/// [`spoken_preview`] has it, so a long one does not hold back the count.
pub fn row_label(name: &str, presence: Option<crate::statuses::Colour>, time: &str, preview: &str, unread: u32, mentioned: bool, call: crate::calls::CallMark) -> String {
    let mut label = name.to_string();
    if let Some(presence) = presence {
        label.push_str(&format!(", {}", presence.words()));
    }
    if !time.is_empty() {
        label.push_str(&format!(", {time}"));
    }
    let preview = spoken_preview(preview);
    if !preview.is_empty() {
        label.push_str(&format!(": {preview}"));
    }
    if unread > 0 {
        crate::labels::add_sentence(&mut label, &unread_words(unread, mentioned));
    }
    if let Some(words) = call.words() {
        crate::labels::add_sentence(&mut label, words);
    }
    label
}


/// How many characters of a preview a row's label says: about the two lines a row shows.
pub const SPOKEN_PREVIEW_CHARS: usize = 80;

/// A row's preview as its label says it: cut after [`SPOKEN_PREVIEW_CHARS`] at the end of a word, with "…", and
/// without a lone full stop at its end, which the label's next sentence (or the screen reader's pause after the
/// label) would double ("them.,"). An ellipsis ("...") and other marks stay.
pub fn spoken_preview(preview: &str) -> String {
    let preview = preview.trim();
    let Some((cut_at, _)) = preview.char_indices().nth(SPOKEN_PREVIEW_CHARS) else {
        return match preview.strip_suffix('.') {
            Some(stripped) if !stripped.ends_with('.') => stripped.trim_end().to_string(),
            _ => preview.to_string(),
        };
    };
    let head = &preview[..cut_at];
    // On a word: the head ends one when the next character is a space; else back to the last space, unless that
    // throws away more than half (a long address, or a script written without spaces).
    let head = if preview[cut_at..].starts_with(char::is_whitespace) {
        head
    } else {
        match head.rfind(char::is_whitespace) {
            Some(space) if head[..space].chars().count() >= SPOKEN_PREVIEW_CHARS / 2 => &head[..space],
            _ => head,
        }
    };
    let head = head.trim_end_matches(|character: char| character.is_whitespace() || matches!(character, '.' | ',' | ';' | ':' | '-'));
    format!("{head}…")
}

/// How long the list's selection rests on a row before its conversation opens, when the selection moves through the
/// list (arrow keys), as Mail shows a message in a long mailbox.
pub const OPEN_AFTER_REST: std::time::Duration = std::time::Duration::from_millis(300);

/// The gate on opening a conversation in passing. Opening one joins its room, a request each way (about 50 ms each
/// on the lab), and passing twenty rows must not make twenty joins. A join from this app touches nothing on the
/// account's other devices (ARCHITECTURE.md, "Opening a conversation in passing"), so the gate is about the requests,
/// and a click opens at once.
#[derive(Debug, Default)]
pub struct Passing {
    selected: Option<(String, std::time::Instant)>,
}

impl Passing {
    /// The selection moved to `token` by the keyboard: how long to wait before asking [`Passing::rested`].
    pub fn moved_to(&mut self, token: &str, now: std::time::Instant) -> std::time::Duration {
        self.selected = Some((token.to_string(), now));
        OPEN_AFTER_REST
    }

    /// The conversation to open, once the selection has rested on it; None while it still moves, or once opened.
    pub fn rested(&mut self, now: std::time::Instant) -> Option<String> {
        match &self.selected {
            Some((_, since)) if now.duration_since(*since) >= OPEN_AFTER_REST => self.selected.take().map(|(token, _)| token),
            _ => None,
        }
    }

    /// A conversation opened another way (a click, a notification, a link): nothing waits to open.
    pub fn opened(&mut self) {
        self.selected = None;
    }
}

/// The manual order after moving `moved` to just before `before` (or to the end), given the order shown: what is
/// shown becomes the manual order, with the move applied.
pub fn move_in_order(shown: &[String], moved: &str, before: Option<&str>) -> Vec<String> {
    // Dropped on itself: nothing moves.
    if before == Some(moved) {
        return shown.to_vec();
    }
    let mut order: Vec<String> = shown.iter().filter(|token| *token != moved).cloned().collect();
    let at = before.and_then(|before| order.iter().position(|token| token == before)).unwrap_or(order.len());
    order.insert(at, moved.to_string());
    order
}

/// What a list changed, beyond the conversations themselves.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListChanges {
    /// The capabilities changed on the server: fetch them again.
    pub capabilities_changed: bool,
    /// Conversations gone (left, removed, deleted), by token.
    pub removed: Vec<String>,
    /// Conversations whose read marker the server moved further than the list had it (read or written in on another
    /// device), with the new marker: the notifications it settles are fetched again
    /// ([`crate::store::notifications::Inbox::settled_by_read`]).
    pub read_further: Vec<(String, i64)>,
}

impl ConversationList {
    /// The `modified_since` for the next list, or `None` when a full one is due.
    pub fn next_since(&self, now: i64) -> Option<i64> {
        if self.needs_full_refresh(now) {
            None
        } else {
            self.modified_before
        }
    }

    /// The next list is a full one (after leaving a conversation, say, which an incremental list would miss).
    pub fn force_full_refresh(&mut self) {
        self.last_full = None;
    }

    pub fn needs_full_refresh(&self, now: i64) -> bool {
        self.last_full.is_none_or(|last| now - last >= FULL_REFRESH_EVERY)
    }

    /// Whether the person coming back to the window calls for a full list: an incremental one does not say what went
    /// (a conversation deleted elsewhere, or that the account was removed from), and the person is about to look.
    /// Once a minute at most, so switching between windows costs little.
    pub fn due_on_return(&self, now: i64) -> bool {
        self.last_full.is_some_and(|last| now - last >= FULL_ON_RETURN_AFTER)
    }

    /// Applies a list fetched with `since` (`None`: a full list, which replaces the set).
    pub fn apply(&mut self, fetched: Fetched, since: Option<i64>, now: i64) -> ListChanges {
        let mut changes = ListChanges::default();
        if let Some(hash) = &fetched.talk_hash {
            changes.capabilities_changed = self.talk_hash.as_ref().is_some_and(|known| known != hash);
            self.talk_hash = Some(hash.clone());
        }
        changes.read_further = fetched
            .conversations
            .iter()
            .filter(|conversation| self.by_token.get(&conversation.token).is_some_and(|known| conversation.last_read_message > known.last_read_message))
            .map(|conversation| (conversation.token.clone(), conversation.last_read_message))
            .collect();
        changes.read_further.sort();
        if since.is_none() {
            let fresh: HashMap<String, Conversation> =
                fetched.conversations.into_iter().map(|conversation| (conversation.token.clone(), conversation)).collect();
            changes.removed = self.by_token.keys().filter(|token| !fresh.contains_key(*token)).cloned().collect();
            changes.removed.sort();
            self.by_token = fresh;
            self.last_full = Some(now);
        } else {
            for conversation in fetched.conversations {
                self.by_token.insert(conversation.token.clone(), conversation);
            }
        }
        self.modified_before = fetched.modified_before.or(self.modified_before);
        changes
    }

    /// Replaces one conversation (after marking it read, say).
    pub fn upsert(&mut self, conversation: Conversation) {
        self.by_token.insert(conversation.token.clone(), conversation);
    }

    /// The list without the conversations of `tokens` (a federated pair's quiet copies, `store::pairs`).
    pub fn without(&self, tokens: &std::collections::HashSet<String>) -> Self {
        let mut list = self.clone();
        list.by_token.retain(|token, _| !tokens.contains(token));
        list
    }

    pub fn remove(&mut self, token: &str) -> Option<Conversation> {
        self.by_token.remove(token)
    }

    pub fn get(&self, token: &str) -> Option<&Conversation> {
        self.by_token.get(token)
    }

    /// Every conversation, archived or not, in no order.
    pub fn all(&self) -> impl Iterator<Item = &Conversation> {
        self.by_token.values()
    }

    /// The list as shown: not archived, favourites first, then newest activity first.
    pub fn ordered(&self) -> Vec<&Conversation> {
        self.sorted(false)
    }

    pub fn archived(&self) -> Vec<&Conversation> {
        self.sorted(true)
    }

    fn sorted(&self, archived: bool) -> Vec<&Conversation> {
        self.sorted_by(archived, SortOrder::LatestActivity, &[])
    }

    /// The conversations not archived, in a chosen order; favourites first in every order. `manual` is the
    /// person's own order, by token, for [`SortOrder::Manual`].
    pub fn ordered_by(&self, order: SortOrder, manual: &[String]) -> Vec<&Conversation> {
        self.sorted_by(false, order, manual)
    }

    /// The archived conversations, in a chosen order, favourites first, as [`ConversationList::ordered_by`].
    pub fn archived_by(&self, order: SortOrder, manual: &[String]) -> Vec<&Conversation> {
        self.sorted_by(true, order, manual)
    }

    fn sorted_by(&self, archived: bool, order: SortOrder, manual: &[String]) -> Vec<&Conversation> {
        let mut list: Vec<&Conversation> = self.by_token.values().filter(|conversation| conversation.is_archived == archived).collect();
        let place = |conversation: &Conversation| manual.iter().position(|token| *token == conversation.token);
        list.sort_by(|left, right| {
            let then = match order {
                // Those not placed yet (new ones) first, newest first, so a new conversation is not buried.
                SortOrder::Manual => match (place(left), place(right)) {
                    (Some(left), Some(right)) => left.cmp(&right),
                    (None, Some(_)) => std::cmp::Ordering::Less,
                    (Some(_), None) => std::cmp::Ordering::Greater,
                    (None, None) => right.last_activity.cmp(&left.last_activity),
                },
                order => compare(order, left, right),
            };
            right.is_favorite.cmp(&left.is_favorite).then(then).then_with(|| by_name(left, right))
        });
        list
    }

    /// Unread messages across the list, for a badge.
    pub fn unread_total(&self) -> u32 {
        self.by_token.values().filter(|conversation| !conversation.is_archived).map(|conversation| conversation.unread_messages).sum()
    }
}

/// Two conversations in `order` (any but [`SortOrder::Manual`], which is each account's own), favourites first, then
/// by name: how the list orders them, and how the merged list of several accounts interleaves theirs
/// (`store::views::rows`).
pub fn compare(order: SortOrder, left: &Conversation, right: &Conversation) -> std::cmp::Ordering {
    let then = match order {
        SortOrder::LatestActivity | SortOrder::Manual => right.last_activity.cmp(&left.last_activity),
        SortOrder::OldestActivity => left.last_activity.cmp(&right.last_activity),
        SortOrder::Name => by_name(left, right),
        SortOrder::UnreadFirst => {
            (right.unread_messages > 0).cmp(&(left.unread_messages > 0)).then(right.unread_mention.cmp(&left.unread_mention)).then(right.last_activity.cmp(&left.last_activity))
        }
    };
    right.is_favorite.cmp(&left.is_favorite).then(then).then_with(|| by_name(left, right))
}

fn by_name(left: &Conversation, right: &Conversation) -> std::cmp::Ordering {
    left.display_name.to_lowercase().cmp(&right.display_name.to_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::{Buttons, CallMark};

    #[test]
    fn a_call_starting_or_ending_or_a_setting_changed_fetches_the_conversation() {
        for kind in ["call_started", "call_ended", "call_ended_everyone", "call_missed", "read_only", "read_only_off", "lobby_none", "lobby_non_moderators"] {
            assert!(changes_conversation(kind), "{kind}");
        }
        for kind in ["call_joined", "call_left", "reaction", ""] {
            assert!(!changes_conversation(kind), "{kind}");
        }
    }

    fn conversation(token: &str, activity: i64, favorite: bool) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": token, "type": 2, "displayName": token, "participantType": 3,
            "lastActivity": activity, "isFavorite": favorite, "unreadMessages": 1
        }))
        .unwrap()
    }

    #[test]
    fn the_bell_is_crossed_out_only_when_notifications_are_off() {
        let mut group = conversation("g", 1, false);
        assert!(!notifications_off(&group), "a group's default is mentions");
        group.notification_level = 3;
        assert!(notifications_off(&group));
        group.notification_level = 2;
        assert!(!notifications_off(&group));
        let mut one_to_one = conversation("o", 1, false);
        one_to_one.kind = talk_api::conversations::ConversationType::OneToOne;
        assert!(!notifications_off(&one_to_one), "a one-to-one's default is every message");
        one_to_one.notification_level = 3;
        assert!(notifications_off(&one_to_one));
        assert_eq!(notifications_off_words(), "Notifications off");
    }

    fn fetched(conversations: Vec<Conversation>, hash: &str) -> Fetched {
        Fetched { conversations, talk_hash: Some(hash.into()), modified_before: Some(1000) }
    }

    #[test]
    fn a_read_marker_the_server_moved_further_is_told() {
        let mut list = ConversationList::default();
        let read_to = |token: &str, marker: i64| Conversation { last_read_message: marker, ..conversation(token, 1, false) };
        let first = list.apply(fetched(vec![read_to("a", 10), read_to("b", 10)], "h"), None, 0);
        assert!(first.read_further.is_empty(), "the first list moves nothing");
        let changes = list.apply(fetched(vec![read_to("a", 14), read_to("b", 10), read_to("c", 3)], "h"), Some(1), 1);
        assert_eq!(changes.read_further, vec![("a".to_string(), 14)], "read or written in elsewhere; a new conversation is not");
        let back = list.apply(fetched(vec![read_to("a", 12)], "h"), None, 2);
        assert!(back.read_further.is_empty(), "a marker moved back (Mark Unread) settles nothing");
    }

    #[test]
    fn rows_and_badges_read_as_words() {
        assert_eq!(unread_words(1, false), "1 unread message");
        assert_eq!(unread_words(4, true), "4 unread messages, mentioned");
        assert_eq!(row_label("Carol", None, "08:56", "can you check", 4, false, CallMark::None), "Carol, 08:56: can you check. 4 unread messages");
        assert_eq!(row_label("Design", None, "", "", 0, false, CallMark::On), "Design. A call is on");
        assert_eq!(row_label("Design", None, "", "", 0, false, CallMark::OnHold), "Design. Your call is on hold", "one's own call there on hold");
        assert_eq!(row_label("Carol", None, "08:56", "can you check them?", 1, false, CallMark::On), "Carol, 08:56: can you check them? 1 unread message. A call is on", "a question mark is not followed by a full stop");
        assert_eq!(row_label("Carol", None, "", "Done. ", 1, false, CallMark::None), "Carol: Done. 1 unread message");
        let away = Some(crate::statuses::Colour::Away);
        assert_eq!(row_label("Carol", away, "08:56", "can you check", 0, false, CallMark::None), "Carol, Away, 08:56: can you check", "the dot in words");
    }

    #[test]
    fn a_rows_label_says_a_long_preview_cut_and_no_doubled_stop() {
        assert_eq!(row_label("Carol", None, "08:56", "Leon: can you check them.", 3, false, CallMark::None), "Carol, 08:56: Leon: can you check them. 3 unread messages", "one stop before the count");
        assert_eq!(row_label("Carol", None, "08:56", "Leon: can you check them.", 0, false, CallMark::None), "Carol, 08:56: Leon: can you check them", "no stop for the screen reader's pause to double");
        assert_eq!(spoken_preview("Wait..."), "Wait...", "an ellipsis stays");
        assert_eq!(spoken_preview("Really?"), "Really?");
        assert_eq!(spoken_preview(""), "");
        let long = "Leon: I went through the release notes and the open items, and I think we should move the launch to Thursday. ".repeat(2);
        let spoken = spoken_preview(&long);
        assert_eq!(spoken, "Leon: I went through the release notes and the open items, and I think we should…", "cut at the end of a word");
        assert!(spoken.chars().count() <= SPOKEN_PREVIEW_CHARS + 1);
        assert_eq!(row_label("Release planning", None, "12:48", &long, 3, true, CallMark::None), format!("Release planning, 12:48: {spoken} 3 unread messages, mentioned"), "the count comes soon after the name");
        let word = "x".repeat(200);
        assert_eq!(spoken_preview(&format!("see {word}")).chars().count(), SPOKEN_PREVIEW_CHARS + 1, "a long word is cut inside it rather than leaving only \"see\"");
        let unspaced = "会議は木曜日に移します".repeat(10);
        assert_eq!(spoken_preview(&unspaced).chars().count(), SPOKEN_PREVIEW_CHARS + 1, "a script without spaces is cut at the count");
        let at_a_space = format!("{} {}", "a".repeat(SPOKEN_PREVIEW_CHARS), "tail");
        assert_eq!(spoken_preview(&at_a_space), format!("{}…", "a".repeat(SPOKEN_PREVIEW_CHARS)), "a word that ends at the cut is whole");
        let words = "word ".repeat(15);
        let words = words.trim_end();
        assert_eq!(spoken_preview(&format!("{words}, overlongwordhere")), format!("{words}…"), "no comma before the ellipsis");
    }

    #[test]
    fn a_typed_draft_shows_in_place_of_the_last_message() {
        let mut conversation = conversation("abc", 10, false);
        conversation.last_message = Some(serde_json::from_value(serde_json::json!({
            "id": 5, "token": "abc", "actorType": "users", "actorId": "bob", "actorDisplayName": "Bob",
            "timestamp": 10, "message": "the notes", "messageType": "comment", "systemMessage": ""
        })).unwrap());
        let draft = crate::drafts::Draft { text: "can you\n check".into(), ..Default::default() };
        let shown = RowPreview::new(&conversation, &crate::store::identities::Own::user("alice"), Some(&draft));
        assert_eq!(shown, RowPreview { draft: true, text: "can you check".into() });
        assert_eq!(shown.spoken(), "Draft: can you check");
        let mentioning = crate::drafts::Draft { text: "Hi @alice".into(), mentions: vec![crate::drafts::DraftMention { text: "@alice".into(), name: "Alice".into() }], ..Default::default() };
        assert_eq!(RowPreview::new(&conversation, &crate::store::identities::Own::user("alice"), Some(&mentioning)).spoken(), "Draft: Hi @Alice", "a mention by name");
        let replying = crate::drafts::Draft { text: " ".into(), reply_to: Some(5), reply_label: None, reply_from: None, mentions: Vec::new() };
        assert_eq!(RowPreview::new(&conversation, &crate::store::identities::Own::user("alice"), Some(&replying)), RowPreview { draft: false, text: "Bob: the notes".into() });
        assert_eq!(RowPreview::new(&conversation, &crate::store::identities::Own::user("alice"), None).spoken(), "Bob: the notes");
    }

    #[test]
    fn passing_rows_opens_only_where_the_selection_rests() {
        let start = std::time::Instant::now();
        let at = |millis| start + std::time::Duration::from_millis(millis);
        let mut passing = Passing::default();
        assert_eq!(passing.moved_to("a", at(0)), OPEN_AFTER_REST);
        passing.moved_to("b", at(100));
        assert_eq!(passing.rested(at(300)), None, "a's wait ends while b is selected, 200 ms in");
        assert_eq!(passing.rested(at(400)), Some("b".into()));
        assert_eq!(passing.rested(at(800)), None, "opened once");
        passing.moved_to("c", at(900));
        passing.opened();
        assert_eq!(passing.rested(at(1300)), None, "a click opened another");
    }

    #[test]
    fn favourites_first_then_newest() {
        let mut list = ConversationList::default();
        list.apply(fetched(vec![conversation("old", 1, false), conversation("new", 9, false), conversation("fav", 0, true)], "h"), None, 0);
        let order: Vec<&str> = list.ordered().iter().map(|conversation| conversation.token.as_str()).collect();
        assert_eq!(order, vec!["fav", "new", "old"]);
        assert_eq!(list.unread_total(), 3);
    }

    #[test]
    fn every_order_keeps_favourites_first() {
        let mut list = ConversationList::default();
        let mut quiet = conversation("Bravo", 5, false);
        quiet.unread_messages = 0;
        list.apply(fetched(vec![conversation("alpha", 1, false), quiet, conversation("charlie", 9, false), conversation("fav", 0, true)], "h"), None, 0);
        let order = |sort: SortOrder, manual: &[String]| -> Vec<String> { list.ordered_by(sort, manual).iter().map(|conversation| conversation.token.clone()).collect() };
        assert_eq!(order(SortOrder::LatestActivity, &[]), ["fav", "charlie", "Bravo", "alpha"]);
        assert_eq!(order(SortOrder::OldestActivity, &[]), ["fav", "alpha", "Bravo", "charlie"]);
        assert_eq!(order(SortOrder::Name, &[]), ["fav", "alpha", "Bravo", "charlie"]);
        assert_eq!(order(SortOrder::UnreadFirst, &[]), ["fav", "charlie", "alpha", "Bravo"]);
        // Placed ones in the person's order; one not placed yet goes first.
        let manual = vec!["alpha".to_string(), "Bravo".to_string()];
        assert_eq!(order(SortOrder::Manual, &manual), ["fav", "charlie", "alpha", "Bravo"]);
    }

    #[test]
    fn the_last_message_reads_in_one_line() {
        let with = |message: serde_json::Value, kind: i64| -> Conversation {
            serde_json::from_value(serde_json::json!({
                "id": 1, "token": "t", "type": kind, "displayName": "Group", "participantType": 3, "lastActivity": 1,
                "lastMessage": message
            }))
            .unwrap()
        };
        let message = |actor: &str, name: &str, text: &str, system: &str| serde_json::json!({
            "id": 5, "token": "t", "actorType": "users", "actorId": actor, "actorDisplayName": name, "timestamp": 1,
            "message": text, "messageParameters": {"user1": {"type": "user", "id": "alice", "name": "Alice"}},
            "systemMessage": system, "messageType": if system.is_empty() { "comment" } else { "system" }
        });
        assert_eq!(last_message_preview(&with(message("bob", "Bob", "Hello\nthere", ""), 2), &crate::store::identities::Own::user("alice")), "Bob: Hello there");
        assert_eq!(last_message_preview(&with(message("alice", "Alice", "Mine", ""), 2), &crate::store::identities::Own::user("alice")), "You: Mine");
        assert_eq!(last_message_preview(&with(message("bob", "Bob", "Hi", ""), 1), &crate::store::identities::Own::user("alice")), "Hi");
        let call = with(message("bob", "Bob", "Call with {user1} ended", "call_ended"), 2);
        assert_eq!(last_message_preview(&call, &crate::store::identities::Own::user("alice")), "Call with Alice ended");
        assert!(last_message_is_call(&call));
        assert_eq!(header_subtitle(Buttons::Join, false, true, "Away"), "Away");
        assert_eq!(header_subtitle(Buttons::InCall, false, true, "Away"), "In a call");
        assert_eq!(header_subtitle(Buttons::Joining, false, false, "4 people · 1 online"), "In a call · 4 people · 1 online");
        assert_eq!(header_subtitle(Buttons::InCall, false, false, ""), "In a call");
        assert_eq!(header_subtitle(Buttons::Start { enabled: true }, true, true, "Away"), "Archived · Away");
        assert_eq!(header_subtitle(Buttons::InCall, true, false, "4 people"), "Archived · In a call · 4 people");
        assert_eq!(header_subtitle(Buttons::Join, true, false, ""), "Archived");
        // One's own call there on hold: said as the call is, in its place.
        assert_eq!(header_subtitle(Buttons::OnHold, false, true, "Away"), "On hold");
        assert_eq!(header_subtitle(Buttons::OnHold, false, false, "4 people"), "On hold · 4 people");
        assert_eq!(header_subtitle(Buttons::OnHold, true, false, ""), "Archived · On hold");
        assert!(!last_message_is_call(&with(message("bob", "Bob", "Hi", ""), 2)));
        assert_eq!(last_message_preview(&with(message("bob", "Bob", "{user1} joined", "user_added"), 2), &crate::store::identities::Own::user("alice")), "Alice joined");
        let mut markdown = message("bob", "Bob", "## ⚙️ Manage settings\n\n* **Edit** the [info](https://x.example)", "");
        markdown["markdown"] = serde_json::json!(true);
        assert_eq!(last_message_preview(&with(markdown, 2), &crate::store::identities::Own::user("alice")), "Bob: ⚙️ Manage settings Edit the info");
        let mut sensitive = with(message("bob", "Bob", "Secret", ""), 2);
        sensitive.is_sensitive = true;
        assert_eq!(last_message_preview(&sensitive, &crate::store::identities::Own::user("alice")), "");
    }

    #[test]
    fn the_row_follows_the_open_timeline() {
        let message = |id: i64, text: &str, system: &str| -> Message {
            serde_json::from_value(serde_json::json!({
                "id": id, "token": "t", "actorType": "users", "actorId": "carol", "actorDisplayName": "Carol", "timestamp": id * 10,
                "message": text, "systemMessage": system, "messageType": if system.is_empty() { "comment" } else { "system" }
            }))
            .unwrap()
        };
        let mut conversation = conversation("t", 50, false);
        conversation.last_message = Some(message(5, "Alice pinned a message", "message_pinned"));
        // An unpin's notice, newer: the row takes it, and the activity moves on.
        let followed = follow_timeline(&conversation, &message(6, "Carol unpinned a message", "message_unpinned")).unwrap();
        assert_eq!(followed.last_message.as_ref().map(|last| last.id), Some(6));
        assert_eq!(followed.last_activity, 60);
        // The same message unchanged, or an older one: nothing to do.
        assert!(follow_timeline(&followed, &message(6, "Carol unpinned a message", "message_unpinned")).is_none());
        assert!(follow_timeline(&followed, &message(4, "Older", "")).is_none());
        // The same one edited: taken.
        let mut edited = message(6, "Carol unpinned it", "message_unpinned");
        edited.last_edit_timestamp = Some(70);
        assert!(follow_timeline(&followed, &edited).is_some());
        // A proxy's copy lists its last message without an id: a newer one by time stays the list's.
        let mut proxy = conversation.clone();
        proxy.last_message = Some(message(0, "After the timeline's", ""));
        proxy.last_message.as_mut().unwrap().timestamp = 80;
        assert!(follow_timeline(&proxy, &message(7, "The timeline's newest", "")).is_none(), "the list's is newer");
        let older = follow_timeline(&proxy, &message(9, "Newer in the timeline", "")).expect("the timeline's is newer");
        assert_eq!(older.last_message.map(|last| last.id), Some(9));
    }

    #[test]
    fn the_archive_counts_what_needs_the_person() {
        let archived = |kind: i64, unread: u32, mention: bool, call: bool| -> Conversation {
            serde_json::from_value(serde_json::json!({
                "id": 1, "token": "t", "type": kind, "displayName": "A", "participantType": 3, "lastActivity": 1,
                "unreadMessages": unread, "unreadMention": mention, "hasCall": call, "isArchived": true
            }))
            .unwrap()
        };
        let list = [archived(2, 4, false, false), archived(2, 1, true, false), archived(1, 2, false, false), archived(2, 0, false, true), archived(1, 0, false, false)];
        assert!(!needs_attention(&list[0]) && needs_attention(&list[1]) && needs_attention(&list[2]) && needs_attention(&list[3]));
        assert_eq!(archived_badge(&list, false), 3);
        assert_eq!(archived_badge(&list, true), 4);
        assert_eq!(archived_badge(&list[4..], true), 0);
    }

    #[test]
    fn a_move_makes_the_shown_order_the_manual_one() {
        let shown: Vec<String> = ["a", "b", "c", "d"].map(String::from).to_vec();
        assert_eq!(move_in_order(&shown, "d", Some("b")), ["a", "d", "b", "c"]);
        assert_eq!(move_in_order(&shown, "a", None), ["b", "c", "d", "a"]);
        assert_eq!(move_in_order(&shown, "b", Some("b")), ["a", "b", "c", "d"]);
        for order in SortOrder::ALL {
            assert_eq!(SortOrder::parse(order.key()), order);
        }
    }

    #[test]
    fn coming_back_asks_for_a_full_list_once_a_minute_at_most() {
        let mut list = ConversationList::default();
        assert!(!list.due_on_return(0), "a full list is due anyway before the first");
        list.apply(fetched(vec![conversation("a", 3, false)], "h"), None, 100);
        assert!(!list.due_on_return(100 + FULL_ON_RETURN_AFTER - 1));
        assert!(list.due_on_return(100 + FULL_ON_RETURN_AFTER));
    }

    #[test]
    fn a_full_list_removes_what_is_gone_and_incremental_ones_add() {
        let mut list = ConversationList::default();
        list.apply(fetched(vec![conversation("a", 1, false), conversation("b", 1, false)], "h"), None, 0);
        assert_eq!(list.next_since(10), Some(1000));
        let changes = list.apply(fetched(vec![conversation("c", 2, false)], "h"), Some(1000), 10);
        assert!(changes.removed.is_empty() && list.get("c").is_some());
        assert!(list.next_since(FULL_REFRESH_EVERY).is_none());
        let changes = list.apply(fetched(vec![conversation("a", 3, false)], "h2"), None, FULL_REFRESH_EVERY);
        assert_eq!(changes.removed, vec!["b".to_string(), "c".to_string()]);
        assert!(changes.capabilities_changed);
    }

    #[test]
    fn new_messages_alert_as_the_level_says() {
        let with = |kind: i64, level: i64, mention: bool| -> Conversation {
            serde_json::from_value(serde_json::json!({
                "id": 1, "token": "t", "type": kind, "displayName": "A", "participantType": 3, "lastActivity": 1,
                "notificationLevel": level, "unreadMention": mention
            }))
            .unwrap()
        };
        assert!(alerts(&with(1, 0, false)), "a one-to-one alerts by default");
        assert!(!alerts(&with(2, 0, false)) && alerts(&with(2, 0, true)), "a group on mention by default");
        assert!(alerts(&with(2, 1, false)));
        assert!(!alerts(&with(2, 2, false)) && alerts(&with(2, 2, true)));
        assert!(!alerts(&with(1, 3, true)));
    }
}
