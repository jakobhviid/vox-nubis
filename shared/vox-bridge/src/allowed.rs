//! What the person may do in a conversation (`vox_core::allowed::Here`; SPEC.md, "What may be done"), shaped for
//! Swift: each conversation's row carries it ([`crate::conversations::ConversationRow::here`]), so the open
//! conversation's composer, menus and call buttons follow the list as it changes, as Linux's follow the conversation's
//! update. The rule is the core's (DESIGN.md, "What cannot be done"): what can never be done here is not shown
//! ([`Offer::No`]); what is only for now is shown disabled, with why ([`Offer::NotNow`]).

use talk_api::capabilities::TalkCapabilities;
use talk_api::conversations::Conversation;
use vox_core::allowed;

/// Whether something is offered (`vox_core::allowed::Offer`).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum Offer {
    /// Shown, and it can be done.
    Yes,
    /// Shown but disabled: `reason` says why, as its tooltip and VoiceOver's hint.
    NotNow { reason: String },
    /// Not shown.
    No,
}

impl From<allowed::Offer> for Offer {
    fn from(offer: allowed::Offer) -> Self {
        match offer {
            allowed::Offer::Yes => Offer::Yes,
            allowed::Offer::NotNow(reason) => Offer::NotNow { reason: reason.to_string() },
            allowed::Offer::No => Offer::No,
        }
    }
}

/// What the person may do in a conversation now.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Here {
    /// Writing: the composer, Reply, files and polls.
    pub write: Offer,
    /// The line in the composer's place, while there is no composer ("This conversation is read-only.").
    pub silence: Option<String>,
    /// Reacting to messages: the reaction chips toggle only where this is true.
    pub react: bool,
    /// The call's buttons: hidden for `No` (a read-only conversation, a note to self, no join permission), disabled
    /// with why for `NotNow` (the lobby, a call one may join but not start).
    pub call: Offer,
    /// Changing the conversation itself.
    pub moderate: bool,
    /// Pinning messages for everyone.
    pub pin: bool,
    /// Sending files: Photos…, Files…, File > Attach Files…, a drop or a paste of files.
    pub attach: bool,
    /// Making polls.
    pub polls: bool,
    /// Waiting in the lobby: the messages do not load.
    pub in_lobby: bool,
    /// The conversation's threads: the toolbar's Threads, View > Threads, the thread pane.
    pub threads: bool,
    /// Starting a thread with a title (the + menu's New Thread…).
    pub start_thread: bool,
    /// Managing breakout rooms: Conversation > Breakout Rooms….
    pub breakout_rooms: bool,
}

impl Here {
    pub(crate) fn of(conversation: &Conversation, capabilities: &allowed::ConversationCapabilities) -> Self {
        Here::from(allowed::Here::of(conversation, capabilities))
    }

    /// What may be done in the conversation on the account's capabilities.
    #[cfg(test)]
    fn on(conversation: &Conversation, talk: &TalkCapabilities) -> Self {
        Here::of(conversation, &allowed::ConversationCapabilities::of(talk, conversation))
    }
}

impl From<allowed::Here> for Here {
    fn from(here: allowed::Here) -> Self {
        Here {
            write: here.write.into(),
            silence: here.silence.map(|silence| silence.line().to_string()),
            react: here.react,
            call: here.call.into(),
            moderate: here.moderate,
            pin: here.pin,
            attach: here.attach,
            polls: here.polls,
            in_lobby: here.in_lobby,
            threads: here.threads(),
            start_thread: here.start_thread(),
            breakout_rooms: here.breakout_rooms,
        }
    }
}

/// Talk's capabilities before the account has a session (the list from the cache): no features, nothing to attach, so
/// nothing is offered that the server may refuse; the rows follow once the session is there.
pub(crate) fn nothing_known() -> TalkCapabilities {
    TalkCapabilities {
        version: String::new(),
        features: Default::default(),
        chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
        attachments: talk_api::capabilities::AttachmentsConfig { allowed: false, folder: String::new(), conversation_subfolders: false },
        config: serde_json::Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn talk() -> TalkCapabilities {
        TalkCapabilities {
            features: ["reactions", "react-permission"].iter().map(|feature| feature.to_string()).collect(),
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            ..nothing_known()
        }
    }

    fn conversation(fields: serde_json::Value) -> Conversation {
        let mut base = serde_json::json!({
            "id": 1, "token": "t", "type": 2, "displayName": "C", "participantType": 3, "permissions": 502,
            "lastActivity": 1, "canStartCall": true
        });
        base.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
        serde_json::from_value(base).unwrap()
    }

    #[test]
    fn a_member_may_write_react_attach_and_call() {
        let here = Here::on(&conversation(serde_json::json!({})), &talk());
        assert_eq!((here.write, here.call, here.silence), (Offer::Yes, Offer::Yes, None));
        assert!(here.react && here.attach && here.polls && !here.moderate);
    }

    #[test]
    fn read_only_gives_the_line_and_hides_the_call() {
        let here = Here::on(&conversation(serde_json::json!({"readOnly": 1})), &talk());
        assert_eq!(here.write, Offer::No);
        assert_eq!(here.silence.as_deref(), Some("This conversation is read-only."));
        assert_eq!(here.call, Offer::No);
        assert!(!here.react && !here.attach);
    }

    #[test]
    fn the_lobby_disables_the_call_with_its_words() {
        let here = Here::on(&conversation(serde_json::json!({"lobbyState": 1, "canStartCall": false})), &talk());
        let lobby = vox_core::allowed::lobby().to_string();
        assert_eq!(here.call, Offer::NotNow { reason: lobby.clone() });
        assert_eq!(here.write, Offer::NotNow { reason: lobby.clone() });
        assert_eq!(here.silence, Some(lobby));
        assert!(here.in_lobby);
    }

    #[test]
    fn a_note_to_self_has_no_call() {
        let here = Here::on(&conversation(serde_json::json!({"type": 6, "participantType": 1})), &talk());
        assert_eq!(here.call, Offer::No);
        assert_eq!(here.write, Offer::Yes);
    }

    #[test]
    fn before_the_session_nothing_the_server_may_refuse_is_offered() {
        let here = Here::on(&conversation(serde_json::json!({})), &nothing_known());
        assert!(!here.react && !here.attach);
    }
}
