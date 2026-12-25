//! Settings: a conversation's (moderators change them for everyone), the account's own in a conversation
//! (notifications, archive, important, sensitive, tags), and the account's Talk settings.
//!
//! Each conversation setting answers the conversation as it is after the change, so an app replaces what it holds
//! (`vox_core::conversations::ConversationList::upsert`). Where Talk refuses, the reason is the error's message
//! ([`crate::Error::server_message`]): Talk's own words where it has some (a password the policy refuses, a picture
//! that is not square), else the name of what was wrong (`type` for a conversation type that does not take the
//! setting, `value`, `breakout-room`).

use crate::IntentTicket;
use crate::chat::BASE as V1;
use crate::conversations::{Conversation, Listable, NotificationLevel, BASE};
use crate::ocs;
use crate::{Client, Result};
use serde::{Deserialize, Serialize};

impl Client {
    /// Renames a group or public conversation (up to 255 characters; moderators only).
    pub async fn rename_conversation(&self, ticket: &IntentTicket, token: &str, name: &str) -> Result<Conversation> {
        self.ticketed(ticket);
        self.room_setting(reqwest::Method::PUT, token, "", Some(serde_json::json!({ "roomName": name })), "renaming").await
    }

    /// Sets the description (capability `room-description`; up to `config => conversations => description-length`
    /// characters). Empty removes it.
    pub async fn set_description(&self, ticket: &IntentTicket, token: &str, description: &str) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "description": description });
        self.room_setting(reqwest::Method::PUT, token, "/description", Some(body), "the description").await
    }

    /// Deletes a conversation for everyone (`canDeleteConversation`). A one-to-one is left instead
    /// ([`Client::remove_self`]).
    pub async fn delete_conversation(&self, ticket: &IntentTicket, token: &str) -> Result<()> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/room/{token}"))?;
        ocs::send::<serde_json::Value>(request, "deleting the conversation").await.map(|_| ())
    }

    /// Opens a group conversation to guests with a link (it becomes public), with a password when given; or closes
    /// a public one to guests again. Where the server forces passwords (`config => conversations =>
    /// force-passwords`), opening it needs one. Breakout rooms are refused (`breakout-room`).
    pub async fn set_public(&self, ticket: &IntentTicket, token: &str, public: bool, password: Option<&str>) -> Result<Conversation> {
        self.ticketed(ticket);
        if public {
            const WHAT: &str = "allowing guests";
            let mut request = self.request(reqwest::Method::POST, &format!("{BASE}/room/{token}/public"))?;
            if let Some(password) = password {
                request = request.json(&serde_json::json!({ "password": password }));
            }
            let answer: Conversation = match ocs::send_with_reason(request, WHAT).await {
                Ok(answer) => answer.data,
                Err((error, reason)) => return Err(password_needed(error, reason.as_deref(), password)),
            };
            if password_missing_from(&answer, password) {
                return self.conversation(token).await;
            }
            Ok(answer)
        } else {
            self.room_setting(reqwest::Method::DELETE, token, "/public", None, "disallowing guests").await
        }
    }

    /// Locks the conversation (read-only: nobody posts) or unlocks it.
    pub async fn set_read_only(&self, ticket: &IntentTicket, token: &str, read_only: bool) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "state": u8::from(read_only) });
        self.room_setting(reqwest::Method::PUT, token, "/read-only", Some(body), "read-only").await
    }

    /// Sets a public conversation's password; empty removes it. A password the policy refuses is a 400 whose message
    /// says why.
    pub async fn set_password(&self, ticket: &IntentTicket, token: &str, password: &str) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "password": password });
        self.room_setting(reqwest::Method::PUT, token, "/password", Some(body), "the password").await
    }

    /// Who can find and join the conversation without an invitation (capability `listable-rooms`).
    pub async fn set_listable(&self, ticket: &IntentTicket, token: &str, scope: Listable) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "scope": u8::from(scope) });
        self.room_setting(reqwest::Method::PUT, token, "/listable", Some(body), "who can join").await
    }

    /// Turns the lobby on (only moderators chat and call) or off; `opens_at` (seconds since the epoch) turns it off
    /// by itself (capability `webinary-lobby`), and `None` with the lobby on keeps it on with no time.
    pub async fn set_lobby(&self, ticket: &IntentTicket, token: &str, on: bool, opens_at: Option<i64>) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "state": u8::from(on), "timer": opens_at });
        self.room_setting(reqwest::Method::PUT, token, "/webinar/lobby", Some(body), "the lobby").await
    }

    /// What new participants may do ([`crate::conversations::permissions`]; `0` for the server's default). Call
    /// permissions have no endpoint of their own here: Talk ignores them since Talk 20.
    pub async fn set_default_permissions(&self, ticket: &IntentTicket, token: &str, permissions: u32) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "permissions": permissions });
        self.room_setting(reqwest::Method::PUT, token, "/permissions/default", Some(body), "default permissions").await
    }

    /// When the account is notified of messages here (capability `notification-levels`).
    pub async fn set_notification_level(&self, ticket: &IntentTicket, token: &str, level: NotificationLevel) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "level": u8::from(level) });
        self.room_setting(reqwest::Method::POST, token, "/notify", Some(body), "the notification level").await
    }

    /// Whether calls here ring for the account (capability `notification-calls`).
    pub async fn set_call_notifications(&self, ticket: &IntentTicket, token: &str, on: bool) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "level": u8::from(on) });
        self.room_setting(reqwest::Method::POST, token, "/notify-calls", Some(body), "call notifications").await
    }

    /// Messages disappear this many seconds after they are sent; `0` keeps them (capability `message-expiration`;
    /// moderators only).
    pub async fn set_message_expiration(&self, ticket: &IntentTicket, token: &str, seconds: u64) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "seconds": seconds });
        self.room_setting(reqwest::Method::POST, token, "/message-expiration", Some(body), "message expiration").await
    }

    /// Archives the conversation for the account, or brings it back (capability `archived-conversations-v2`).
    pub async fn set_archived(&self, ticket: &IntentTicket, token: &str, archived: bool) -> Result<Conversation> {
        self.ticketed(ticket);
        let method = if archived { reqwest::Method::POST } else { reqwest::Method::DELETE };
        self.room_setting(method, token, "/archive", None, "archiving").await
    }

    /// Whether only moderators may mention `@all` (capability `mention-permissions`).
    pub async fn set_mention_permissions(&self, ticket: &IntentTicket, token: &str, moderators_only: bool) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "mentionPermissions": u8::from(moderators_only) });
        self.room_setting(reqwest::Method::PUT, token, "/mention-permissions", Some(body), "mention permissions").await
    }

    /// Important: the account is notified here even on Do not disturb (capability `important-conversations`).
    pub async fn set_important(&self, ticket: &IntentTicket, token: &str, important: bool) -> Result<Conversation> {
        self.ticketed(ticket);
        let method = if important { reqwest::Method::POST } else { reqwest::Method::DELETE };
        self.room_setting(method, token, "/important", None, "important").await
    }

    /// Sensitive: no message previews in the list or notifications (capability `sensitive-conversations`).
    pub async fn set_sensitive(&self, ticket: &IntentTicket, token: &str, sensitive: bool) -> Result<Conversation> {
        self.ticketed(ticket);
        let method = if sensitive { reqwest::Method::POST } else { reqwest::Method::DELETE };
        self.room_setting(method, token, "/sensitive", None, "sensitive").await
    }

    /// Sets the conversation's picture: a square PNG or JPEG (capability `avatar`; moderators only; not a
    /// one-to-one). A picture that is not square is refused ("Avatar image is not square").
    pub async fn set_conversation_avatar(&self, ticket: &IntentTicket, token: &str, image: Vec<u8>, mime_type: &str) -> Result<Conversation> {
        self.ticketed(ticket);
        let extension = if mime_type == "image/png" { "png" } else { "jpg" };
        let part = reqwest::multipart::Part::bytes(image)
            .file_name(format!("avatar.{extension}"))
            .mime_str(mime_type)
            .map_err(crate::Error::Network)?;
        let form = reqwest::multipart::Form::new().part("file", part);
        let request = self.request(reqwest::Method::POST, &format!("{V1}/room/{token}/avatar"))?.multipart(form);
        Ok(ocs::send(request, "the conversation's picture").await?.data)
    }

    /// Makes one emoji the conversation's picture, on a background colour (six hex digits, no `#`) or the default.
    /// Anything but one emoji is refused ("Invalid emoji character").
    pub async fn set_emoji_avatar(&self, ticket: &IntentTicket, token: &str, emoji: &str, color: Option<&str>) -> Result<Conversation> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::POST, &format!("{V1}/room/{token}/avatar/emoji"))?
            .json(&serde_json::json!({ "emoji": emoji, "color": color }));
        Ok(ocs::send(request, "the conversation's emoji").await?.data)
    }

    /// Removes the conversation's picture, back to the generated one.
    pub async fn delete_conversation_avatar(&self, ticket: &IntentTicket, token: &str) -> Result<Conversation> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{V1}/room/{token}/avatar"))?;
        Ok(ocs::send(request, "removing the conversation's picture").await?.data)
    }

    /// The account's tags for sorting its conversations, in their order (capability `conversation-tags`), the
    /// built-in favourites and other among them.
    pub async fn conversation_tags(&self) -> Result<Vec<ConversationTag>> {
        let request = self.request(reqwest::Method::GET, &format!("{BASE}/tags"))?;
        Ok(ocs::send(request, "tags").await?.data)
    }

    pub async fn create_tag(&self, ticket: &IntentTicket, name: &str) -> Result<ConversationTag> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::POST, &format!("{BASE}/tags"))?.json(&serde_json::json!({ "name": name }));
        Ok(ocs::send(request, "making a tag").await?.data)
    }

    pub async fn rename_tag(&self, ticket: &IntentTicket, tag_id: &str, name: &str) -> Result<ConversationTag> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::PUT, &format!("{BASE}/tags/{tag_id}"))?.json(&serde_json::json!({ "name": name }));
        Ok(ocs::send(request, "renaming a tag").await?.data)
    }

    pub async fn delete_tag(&self, ticket: &IntentTicket, tag_id: &str) -> Result<()> {
        self.ticketed(ticket);
        let request = self.request(reqwest::Method::DELETE, &format!("{BASE}/tags/{tag_id}"))?;
        ocs::send::<serde_json::Value>(request, "deleting a tag").await.map(|_| ())
    }

    /// Puts the tags in this order; answers them all.
    pub async fn reorder_tags(&self, ticket: &IntentTicket, ordered_ids: &[String]) -> Result<Vec<ConversationTag>> {
        self.ticketed(ticket);
        let request =
            self.request(reqwest::Method::PUT, &format!("{BASE}/tags/reorder"))?.json(&serde_json::json!({ "orderedIds": ordered_ids }));
        Ok(ocs::send(request, "ordering tags").await?.data)
    }

    pub async fn set_tag_collapsed(&self, ticket: &IntentTicket, tag_id: &str, collapsed: bool) -> Result<ConversationTag> {
        self.ticketed(ticket);
        let request = self
            .request(reqwest::Method::PUT, &format!("{BASE}/tags/{tag_id}/collapsed"))?
            .json(&serde_json::json!({ "collapsed": collapsed }));
        Ok(ocs::send(request, "collapsing a tag").await?.data)
    }

    /// Puts the conversation under exactly these custom tags; none takes it out of all.
    pub async fn assign_tags(&self, ticket: &IntentTicket, token: &str, tag_ids: &[String]) -> Result<Conversation> {
        self.ticketed(ticket);
        let body = serde_json::json!({ "tagIds": tag_ids });
        self.room_setting(reqwest::Method::POST, token, "/tags", Some(body), "tagging").await
    }

    /// One of the account's Talk settings ([`TalkSetting`]), as Talk's settings API takes them.
    pub async fn set_talk_setting(&self, ticket: &IntentTicket, setting: TalkSetting) -> Result<()> {
        self.ticketed(ticket);
        let (key, value) = setting.key_value();
        let request = self
            .request(reqwest::Method::POST, &format!("{V1}/settings/user"))?
            .json(&serde_json::json!({ "key": key, "value": value }));
        ocs::send::<serde_json::Value>(request, "a Talk setting").await.map(|_| ())
    }

    async fn room_setting(
        &self,
        method: reqwest::Method,
        token: &str,
        suffix: &str,
        body: Option<serde_json::Value>,
        what: &'static str,
    ) -> Result<Conversation> {
        let mut request = self.request(method, &format!("{BASE}/room/{token}{suffix}"))?;
        if let Some(body) = body {
            request = request.json(&body);
        }
        Ok(ocs::send(request, what).await?.data)
    }
}

/// Talk refuses opening a conversation without a password where it forces passwords (400, `password`): the app asks
/// for one then. With a password given, the same reason is the policy refusing it, which stays as it is.
fn password_needed(error: crate::Error, reason: Option<&str>, password: Option<&str>) -> crate::Error {
    match error {
        crate::Error::Status { what, status: 400, message } if reason == Some("password") && password.is_none_or(str::is_empty) => crate::Error::PasswordNeeded { what, message },
        error => error,
    }
}

/// Talk 24 answers opening a conversation with a password before it notes the password on the conversation it
/// answers (`hasPassword` false, though the password is set and the last message is "You set a password"); Talk 25
/// answers it after. Such an answer is read again.
fn password_missing_from(answer: &Conversation, password: Option<&str>) -> bool {
    password.is_some_and(|password| !password.is_empty()) && !answer.has_password
}

/// A tag the account sorts its conversations under.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationTag {
    #[serde(deserialize_with = "crate::serde_lenient::string_or_number")]
    pub id: String,
    pub name: String,
    /// From 0 at the top.
    #[serde(default)]
    pub sort_order: i64,
    #[serde(default)]
    pub collapsed: bool,
    /// `custom`, or the built-in `favorites` and `other`, whose place is fixed.
    #[serde(rename = "type", default)]
    pub kind: String,
}

/// The account's Talk settings that its settings API takes (Talk's `settings.md`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TalkSetting {
    /// Whether others see when the account has read (`config => chat => read-privacy`).
    ReadPrivacyPrivate(bool),
    /// Whether others see the account typing (`config => chat => typing-privacy`).
    TypingPrivacyPrivate(bool),
    /// The folder attachments are uploaded into (`config => attachments => folder`).
    AttachmentFolder(String),
    PlaySounds(bool),
    /// When an archived conversation comes back to the list by itself (`config => conversations => unarchive`, Talk
    /// 25.0.6 and later).
    Unarchive(Unarchive),
}

/// When an archived conversation comes back to the list by itself, on others' messages (never on one's own, system
/// messages or calls): the account's Talk setting `conversations_unarchive`, the same on every device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unarchive {
    /// It stays archived: the server's default.
    #[default]
    Never,
    /// On a mention, `@all`, a reply to one's own message, or any message in a one-to-one.
    Mention,
    /// On any message.
    Always,
}

impl Unarchive {
    pub const ALL: [Unarchive; 3] = [Unarchive::Never, Unarchive::Mention, Unarchive::Always];

    pub fn key(self) -> &'static str {
        match self {
            Self::Never => "never",
            Self::Mention => "mention",
            Self::Always => "always",
        }
    }

    pub fn parse(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|choice| choice.key() == key)
    }
}

impl TalkSetting {
    fn key_value(&self) -> (&'static str, serde_json::Value) {
        let yes_no = |on: bool| serde_json::Value::String(if on { "yes" } else { "no" }.into());
        match self {
            Self::ReadPrivacyPrivate(private) => ("read_status_privacy", u8::from(*private).into()),
            Self::TypingPrivacyPrivate(private) => ("typing_privacy", u8::from(*private).into()),
            Self::AttachmentFolder(folder) => ("attachment_folder", folder.clone().into()),
            Self::PlaySounds(on) => ("play_sounds", yes_no(*on)),
            Self::Unarchive(choice) => ("conversations_unarchive", choice.key().into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_without_a_password_where_one_is_forced_asks_for_one() {
        let refused = || crate::Error::Status { what: "allowing guests", status: 400, message: Some("Password needs to be set".into()) };
        let needed = password_needed(refused(), Some("password"), None);
        assert!(matches!(needed, crate::Error::PasswordNeeded { .. }), "{needed}");
        assert_eq!((needed.status(), needed.server_message()), (Some(400), Some("Password needs to be set")));
        assert!(matches!(password_needed(refused(), Some("password"), Some("")), crate::Error::PasswordNeeded { .. }), "an empty password is none");
        assert!(matches!(password_needed(refused(), Some("password"), Some("short")), crate::Error::Status { .. }), "a password the policy refuses");
        assert!(matches!(password_needed(refused(), Some("breakout-room"), None), crate::Error::Status { .. }));
    }

    #[test]
    fn talk_settings_are_keyed_as_talk_has_them() {
        assert_eq!(TalkSetting::ReadPrivacyPrivate(true).key_value(), ("read_status_privacy", 1.into()));
        assert_eq!(TalkSetting::PlaySounds(false).key_value(), ("play_sounds", "no".into()));
        assert_eq!(TalkSetting::Unarchive(Unarchive::Always).key_value(), ("conversations_unarchive", "always".into()));
        assert_eq!(Unarchive::parse("mention"), Some(Unarchive::Mention));
        assert_eq!(Unarchive::parse("sometimes"), None);
        assert_eq!(TalkSetting::AttachmentFolder("/Chat".into()).key_value(), ("attachment_folder", "/Chat".into()));
    }

    #[test]
    fn a_public_answer_without_its_new_password_is_read_again() {
        // Talk 24.0.11's answer to `POST /room/{token}/public` with a password (Nextcloud 34.0.7, the lab's
        // ind-vox-nc-old-1).
        let answer: Conversation = serde_json::from_str(r#"{"id":53,"token":"hrzretos","type":3,"name":"Pw probe","displayName":"Pw probe","objectType":"","objectId":"","participantType":1,"participantFlags":0,"readOnly":0,"hasPassword":false,"hasCall":false,"callStartTime":0,"callRecording":0,"canStartCall":true,"lastActivity":1798015434,"lastReadMessage":355,"unreadMessages":0,"unreadMention":false,"unreadMentionDirect":false,"isFavorite":false,"canLeaveConversation":true,"canDeleteConversation":true,"notificationLevel":1,"notificationCalls":1,"lobbyState":0,"lobbyTimer":0,"lastPing":0,"sessionId":"0","sipEnabled":0,"actorType":"users","actorId":"alice","attendeeId":102,"permissions":510,"attendeePermissions":0,"callPermissions":0,"defaultPermissions":0,"canEnableSIP":false,"attendeePin":"","description":"","lastCommonReadMessage":355,"listable":0,"callFlag":0,"messageExpiration":0,"avatarVersion":"b17bd89d","isCustomAvatar":false,"breakoutRoomMode":0,"breakoutRoomStatus":0,"recordingConsent":0,"mentionPermissions":0,"liveTranscriptionLanguageId":"","lastPinnedId":0,"hiddenPinnedId":0,"isArchived":false,"isImportant":false,"isSensitive":false,"tagIds":[],"hasScheduledMessages":0,"attributes":0,"lastMessage":{"id":357,"token":"hrzretos","actorType":"users","actorId":"alice","actorDisplayName":"Alice","timestamp":1798015434,"message":"You set a password","messageParameters":{"actor":{"type":"user","id":"alice","name":"Alice","mention-id":"alice"}},"systemMessage":"password_set","messageType":"system","isReplyable":false,"referenceId":"","reactions":{},"expirationTimestamp":0,"markdown":false,"threadId":357}}"#).unwrap();
        assert!(password_missing_from(&answer, Some("Contract-Test-Passw0rd!")));
        assert!(!password_missing_from(&answer, None) && !password_missing_from(&answer, Some("")));
        let talk_25 = Conversation { has_password: true, ..answer };
        assert!(!password_missing_from(&talk_25, Some("Contract-Test-Passw0rd!")));
    }

    #[test]
    fn reads_a_tag() {
        let tag: ConversationTag =
            serde_json::from_str(r#"{"id":"7323419348928512","name":"Work","sortOrder":0,"collapsed":false,"type":"custom"}"#).unwrap();
        assert_eq!(tag.kind, "custom");
    }
}
