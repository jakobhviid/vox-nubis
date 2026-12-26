//! What the server and Talk support. Features are decided by these, never by version numbers (ARCHITECTURE.md,
//! "Chat"): Talk names each feature (`edit-messages`, `chat-reference-id`), and its settings live under `config`.
//!
//! Talk changes its capabilities while running (an admin switches signaling, a user changes read privacy); the
//! conversation list's `X-Nextcloud-Talk-Hash` header changes with them, and they are fetched again then
//! ([`crate::conversations::ConversationList::talk_hash`]).
//!
//! Nextcloud's own capabilities say whether the server has Client Push (`notify_push`, [`crate::push`]).

use crate::ocs::{self};
use crate::push::PushEndpoints;
use crate::{Client, Result};
use serde::Deserialize;
use std::collections::BTreeSet;

impl Client {
    /// The server's capabilities, Talk's among them. `None` for `talk` when Talk is not installed or not enabled for
    /// this account.
    pub async fn capabilities(&self) -> Result<Capabilities> {
        Ok(self.capabilities_named().await?.0)
    }

    /// [`Client::capabilities`], with the server's own name from its theming (`theming => name`, "Nextcloud" unless
    /// its admin named it), where the theming app is on: what an account's label starts from.
    pub async fn capabilities_named(&self) -> Result<(Capabilities, Option<String>)> {
        let request = self.request(reqwest::Method::GET, "ocs/v2.php/cloud/capabilities")?;
        let answer = ocs::send::<CapabilitiesData>(request, "capabilities").await?;
        let name = answer.data.theming_name();
        Ok((Capabilities::from(answer.data), name))
    }
}

#[derive(Deserialize)]
struct CapabilitiesData {
    version: ServerVersion,
    capabilities: RawCapabilities,
}

#[derive(Deserialize)]
struct RawCapabilities {
    #[serde(default)]
    spreed: Option<RawTalk>,
    #[serde(default)]
    core: Option<serde_json::Value>,
    #[serde(default)]
    notify_push: Option<serde_json::Value>,
    #[serde(default)]
    user_status: Option<serde_json::Value>,
    #[serde(default)]
    notifications: Option<serde_json::Value>,
    #[serde(default)]
    theming: Option<serde_json::Value>,
}

impl CapabilitiesData {
    fn theming_name(&self) -> Option<String> {
        let name = self.capabilities.theming.as_ref()?.get("name")?.as_str()?.trim();
        (!name.is_empty()).then(|| name.to_string())
    }
}

#[derive(Deserialize)]
struct RawTalk {
    #[serde(default)]
    features: Vec<String>,
    #[serde(default)]
    config: serde_json::Value,
    #[serde(default)]
    version: String,
}

/// Nextcloud's version.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct ServerVersion {
    pub major: u32,
    pub minor: u32,
    pub micro: u32,
    pub string: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Capabilities {
    pub server: ServerVersion,
    /// Talk's, when it is enabled for the account.
    pub talk: Option<TalkCapabilities>,
    /// Whether the server resolves link previews (`core => reference-api`).
    pub reference_api: bool,
    /// Where its Client Push server is (`notify_push => endpoints`), when it has one; without it, clients poll.
    pub push: Option<PushEndpoints>,
    /// What its user_status app takes (`user_status`), when the app is on; without it, nobody there has a status
    /// and every status request is 404 ([`crate::user_status`]).
    pub user_status: Option<UserStatusSupport>,
    /// Whether the notifications app answers (`notifications => ocs-endpoints`): without it there is no list of
    /// notifications, and calls ring from the conversation list.
    pub notifications: bool,
}

/// `user_status`: the app is on (`enabled`), with what it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UserStatusSupport {
    /// An emoji with a message of one's own (`supports_emoji`).
    pub emoji: bool,
    /// Busy among the statuses one may set (`supports_busy`).
    pub busy: bool,
}

impl UserStatusSupport {
    fn from_capability(value: &serde_json::Value) -> Option<Self> {
        let flag = |name: &str| value.get(name).and_then(serde_json::Value::as_bool).unwrap_or(false);
        flag("enabled").then(|| UserStatusSupport { emoji: flag("supports_emoji"), busy: flag("supports_busy") })
    }
}

impl From<CapabilitiesData> for Capabilities {
    fn from(data: CapabilitiesData) -> Self {
        let reference_api = data
            .capabilities
            .core
            .as_ref()
            .and_then(|core| core.get("reference-api"))
            .and_then(|value| value.as_bool())
            .unwrap_or(false);
        Capabilities {
            server: data.version,
            talk: data.capabilities.spreed.map(TalkCapabilities::from),
            reference_api,
            push: data.capabilities.notify_push.as_ref().and_then(PushEndpoints::from_capability),
            user_status: data.capabilities.user_status.as_ref().and_then(UserStatusSupport::from_capability),
            notifications: data
                .capabilities
                .notifications
                .as_ref()
                .and_then(|notifications| notifications.get("ocs-endpoints"))
                .and_then(serde_json::Value::as_array)
                .is_some_and(|endpoints| !endpoints.is_empty()),
        }
    }
}

/// Talk's capabilities: its features by name, and the settings the chat needs.
#[derive(Clone, Debug, PartialEq)]
pub struct TalkCapabilities {
    pub version: String,
    pub features: BTreeSet<String>,
    pub chat: ChatConfig,
    pub attachments: AttachmentsConfig,
    /// The whole `config` tree, for what has no field of its own yet.
    pub config: serde_json::Value,
}

impl TalkCapabilities {
    pub fn has(&self, feature: &str) -> bool {
        self.features.contains(feature)
    }

    /// The account's Unarchive on New Messages (`config => conversations => unarchive`), where the server has it
    /// (Talk 25.0.6 and later).
    pub fn unarchive(&self) -> Option<crate::settings::Unarchive> {
        self.config.get("conversations")?.get("unarchive")?.as_str().and_then(crate::settings::Unarchive::parse)
    }

    /// Talk's capabilities alone (the `spreed` object), as a conversation's own capabilities come; an empty object
    /// or `[]` is none.
    pub(crate) fn from_talk_json(value: serde_json::Value) -> std::result::Result<Option<Self>, String> {
        let empty = match &value {
            serde_json::Value::Object(map) => map.is_empty(),
            serde_json::Value::Array(list) => list.is_empty(),
            serde_json::Value::Null => true,
            _ => false,
        };
        if empty {
            return Ok(None);
        }
        let raw: RawTalk = serde_json::from_value(value).map_err(|error| error.to_string())?;
        Ok(Some(TalkCapabilities::from(raw)))
    }
}

/// `config => chat`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatConfig {
    /// The longest message the server takes, in characters (32000 on current servers).
    pub max_length: usize,
    /// Whether this user shares when they have read (0 public, 1 private); read marks are shown only when public.
    pub read_privacy_private: bool,
    pub typing_privacy_private: bool,
}

/// `config => attachments`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachmentsConfig {
    /// Whether this user may upload files into a chat.
    pub allowed: bool,
    /// The folder, in the user's files, where attachments are uploaded (`/Talk` by default).
    pub folder: String,
    /// Whether the server keeps a folder per conversation, with its own attachment endpoints
    /// ([`crate::files`]).
    pub conversation_subfolders: bool,
}

impl From<RawTalk> for TalkCapabilities {
    fn from(raw: RawTalk) -> Self {
        let config = raw.config;
        let pointer_u64 = |path: &str| config.pointer(path).and_then(|value| value.as_u64());
        let pointer_bool = |path: &str| config.pointer(path).and_then(|value| value.as_bool());
        let chat = ChatConfig {
            max_length: pointer_u64("/chat/max-length").unwrap_or(32000) as usize,
            read_privacy_private: pointer_u64("/chat/read-privacy").unwrap_or(0) == 1,
            typing_privacy_private: pointer_u64("/chat/typing-privacy").unwrap_or(0) == 1,
        };
        let attachments = AttachmentsConfig {
            allowed: pointer_bool("/attachments/allowed").unwrap_or(false),
            folder: config
                .pointer("/attachments/folder")
                .and_then(|value| value.as_str())
                .filter(|folder| !folder.is_empty())
                .unwrap_or("/Talk")
                .to_string(),
            conversation_subfolders: pointer_bool("/attachments/conversation-subfolders").unwrap_or(false),
        };
        TalkCapabilities { version: raw.version, features: raw.features.into_iter().collect(), chat, attachments, config }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_theming_name_is_read_where_the_theming_app_gives_one() {
        let named = r#"{"version":{"major":35,"minor":0,"micro":4,"string":"35.0.4"},"capabilities":{"theming":{"name":"Acme Cloud","url":"https://acme.example"}}}"#;
        assert_eq!(serde_json::from_str::<CapabilitiesData>(named).unwrap().theming_name().as_deref(), Some("Acme Cloud"));
        let bare = r#"{"version":{"major":35,"minor":0,"micro":4,"string":"35.0.4"},"capabilities":{"theming":{"name":" "}}}"#;
        assert_eq!(serde_json::from_str::<CapabilitiesData>(bare).unwrap().theming_name(), None);
        let none = r#"{"version":{"major":35,"minor":0,"micro":4,"string":"35.0.4"},"capabilities":{}}"#;
        assert_eq!(serde_json::from_str::<CapabilitiesData>(none).unwrap().theming_name(), None);
    }

    #[test]
    fn reads_talks_features_and_config() {
        let body = r#"{"version":{"major":32,"minor":0,"micro":2,"string":"32.0.2","edition":"","extendedSupport":false},
            "capabilities":{"core":{"pollinterval":60,"reference-api":true},
            "spreed":{"features":["chat-v2","edit-messages","chat-reference-id"],
              "config":{"chat":{"max-length":32000,"read-privacy":1},"attachments":{"allowed":true,"folder":"/Talk"},
                "conversations":{"unarchive":"mention"}},
              "version":"22.0.4"}}}"#;
        let capabilities = Capabilities::from(serde_json::from_str::<CapabilitiesData>(body).unwrap());
        assert_eq!(capabilities.server.major, 32);
        assert!(capabilities.reference_api);
        let talk = capabilities.talk.unwrap();
        assert!(talk.has("edit-messages") && !talk.has("threads"));
        assert!(talk.chat.read_privacy_private);
        assert!(talk.attachments.allowed && !talk.attachments.conversation_subfolders);
        assert_eq!(talk.attachments.folder, "/Talk");
        assert_eq!(talk.unarchive(), Some(crate::settings::Unarchive::Mention));
        assert!(capabilities.push.is_none(), "no notify_push: poll");
    }

    #[test]
    fn client_push_comes_from_notify_push() {
        let body = r#"{"version":{"major":35,"minor":0,"micro":4,"string":"35.0.4"},"capabilities":{"core":{},
            "notify_push":{"type":["files","activities","notifications"],"endpoints":{"websocket":"ws://127.0.0.1:8282/ws",
              "anon_pre_auth":"http://127.0.0.1:8280/index.php/apps/notify_push/anon_pre_auth",
              "pre_auth":"http://127.0.0.1:8280/index.php/apps/notify_push/pre_auth"}}}}"#;
        let capabilities = Capabilities::from(serde_json::from_str::<CapabilitiesData>(body).unwrap());
        let push = capabilities.push.expect("Client Push");
        assert_eq!(push.websocket.as_str(), "ws://127.0.0.1:8282/ws");
        assert!(push.pre_auth.is_some());
    }

    #[test]
    fn talk_may_be_missing() {
        let body = r#"{"version":{"major":32,"minor":0,"micro":0,"string":"32.0.0"},"capabilities":{"core":{}}}"#;
        let capabilities = Capabilities::from(serde_json::from_str::<CapabilitiesData>(body).unwrap());
        assert!(capabilities.talk.is_none() && !capabilities.reference_api);
        assert!(capabilities.user_status.is_none(), "no user_status: the app is off");
        assert!(!capabilities.notifications, "no notifications app: calls ring from the list");
    }

    #[test]
    fn the_notifications_app_answers_where_it_names_its_endpoints() {
        let body = r#"{"version":{"major":35,"minor":0,"micro":4,"string":"35.0.4"},"capabilities":{"core":{},
            "notifications":{"ocs-endpoints":["list","get","delete","delete-all","icons","rich-strings","action-web","user-status","exists"],
              "push":["devices","object-data","delete"],"admin-notifications":["ocs","cli"]}}}"#;
        assert!(Capabilities::from(serde_json::from_str::<CapabilitiesData>(body).unwrap()).notifications);
    }

    #[test]
    fn user_status_says_what_it_takes() {
        let body = r#"{"version":{"major":35,"minor":0,"micro":4,"string":"35.0.4"},"capabilities":{"core":{},
            "user_status":{"enabled":true,"restore":true,"supports_emoji":true,"supports_busy":true}}}"#;
        let capabilities = Capabilities::from(serde_json::from_str::<CapabilitiesData>(body).unwrap());
        assert_eq!(capabilities.user_status, Some(UserStatusSupport { emoji: true, busy: true }));
        let off = r#"{"version":{"major":35,"minor":0,"micro":4,"string":"35.0.4"},"capabilities":{"user_status":{"enabled":false}}}"#;
        assert!(Capabilities::from(serde_json::from_str::<CapabilitiesData>(off).unwrap()).user_status.is_none());
    }
}
