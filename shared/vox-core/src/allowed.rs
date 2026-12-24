//! What the person may do here (SPEC.md, "What may be done"): one answer per conversation ([`Here`]) and per message
//! ([`MessageActions`]), so the apps never offer what the server refuses, and both apps offer the same.
//!
//! **Read from** the conversation as the server last gave it (`permissions`, `readOnly`, the lobby, the account's
//! role), the server's capabilities, and the message (its kind, its author, its age). The conversation's update
//! changes the answer while it is open; the apps ask again with it.
//!
//! **The rule the apps follow** (DESIGN.md, "What cannot be done"): what the person can never do here and cannot
//! change is not shown ([`Offer::No`]); what is only for now is shown disabled, with why ([`Offer::NotNow`]).
//!
//! **What Talk refuses,** as the lab's server answered (Talk 25): in a read-only conversation, writing, reacting,
//! editing, deleting and joining the call (403), though `canStartCall` stays true and moderators may still pin; without
//! the chat permission, writing, editing and deleting (403), and reacting where the server has no separate react
//! permission; in the lobby, everything in the chat and the call for those who wait (412); pinning, for anyone but a
//! moderator (403); reacting to a system message (400). Reminders and read marks are refused only in the lobby.

use crate::i18n::tr;
use talk_api::capabilities::TalkCapabilities;
use talk_api::chat::Message;
use talk_api::conversations::{permissions, Conversation, ConversationType};

/// How long Talk lets one's own message be edited (but in a note to self, where the server allows it).
pub const EDIT_FOR: i64 = 24 * 3600;
/// How long Talk lets a message be deleted, where the server has no `delete-messages-unlimited`.
pub const DELETE_FOR: i64 = 6 * 3600;

/// Whether something is offered.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Offer {
    /// Shown, and it can be done.
    Yes,
    /// Shown but disabled: it cannot be done for now, and this says why (a tooltip, the line in its place).
    NotNow(&'static str),
    /// Not shown: it can never be done here, and nothing the person does changes that.
    #[default]
    No,
}

impl Offer {
    pub fn shown(self) -> bool {
        self != Offer::No
    }

    pub fn usable(self) -> bool {
        self == Offer::Yes
    }

    /// Why it is disabled, while it is.
    pub fn reason(self) -> Option<&'static str> {
        match self {
            Offer::NotNow(reason) => Some(reason),
            _ => None,
        }
    }
}

/// Why the person cannot write here, in the composer's place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Silence {
    ReadOnly,
    NoChat,
    Lobby,
}

impl Silence {
    /// The line in the composer's place.
    pub fn line(self) -> &'static str {
        match self {
            // Translators: in the composer's place, in a conversation nobody can write in.
            Silence::ReadOnly => tr("This conversation is read-only."),
            // Translators: in the composer's place, where a moderator took the person's permission to write.
            Silence::NoChat => tr("You cannot write in this conversation."),
            Silence::Lobby => lobby(),
        }
    }
}

/// The lobby's words, wherever it holds something back.
pub fn lobby() -> &'static str {
    // Translators: why the chat and the call are held back: the conversation's lobby is on, and only moderators are
    // in until one turns it off.
    tr("You are waiting in the lobby until a moderator opens the conversation.")
}

/// Whether the person is held in the conversation's lobby.
fn held_in_lobby(conversation: &Conversation) -> bool {
    conversation.lobby_on() && !conversation.participant_type.is_moderator() && !conversation.can(permissions::IGNORE_LOBBY)
}

/// The call, started or joined: [`Here::call`], for a conversation that is not open (Go To's rows).
pub fn call(conversation: &Conversation) -> Offer {
    let no_calls = matches!(conversation.kind, ConversationType::Changelog | ConversationType::NoteToSelf | ConversationType::FormerOneToOne);
    if no_calls || conversation.read_only != 0 || !conversation.can(permissions::JOIN_CALL) {
        Offer::No
    } else if held_in_lobby(conversation) {
        Offer::NotNow(lobby())
    } else if conversation.has_call || conversation.can_start_call {
        Offer::Yes
    } else {
        // Translators: the tooltip of the disabled call button, where the person may join a call but not start one.
        Offer::NotNow(tr("You can join a call here once someone starts one."))
    }
}

/// What the person may do in a conversation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Here {
    /// Writing: the composer, and with it Reply, files and polls. `NotNow` in the lobby.
    pub write: Offer,
    /// Why there is no composer, while there is none.
    pub silence: Option<Silence>,
    /// Reacting to messages.
    pub react: bool,
    /// The call: started, or joined while one is on. `NotNow` in the lobby, and where the person may join a call
    /// but not start one, until one is on.
    pub call: Offer,
    /// Changing the conversation itself (its name, description, settings, the participants' roles and permissions).
    pub moderate: bool,
    /// Pinning messages for everyone.
    pub pin: bool,
    /// Sending files.
    pub attach: bool,
    /// Making polls.
    pub polls: bool,
    /// Waiting in the lobby: the messages do not load.
    pub in_lobby: bool,
    /// Managing breakout rooms (making, opening and closing them, placing people): a moderator of a group or public
    /// conversation that is not a breakout room itself, on a server that has them on.
    pub breakout_rooms: bool,
    /// How long one's own messages may be edited, in seconds; `None` for no limit; edits not at all where `edits`
    /// is false.
    edits: bool,
    edit_for: Option<i64>,
    delete_for: Option<i64>,
    delete_others: bool,
    threads: bool,
}

impl Here {
    /// The answer for `conversation`, on a server with `talk`'s capabilities.
    pub fn of(conversation: &Conversation, talk: &TalkCapabilities) -> Self {
        let moderator = conversation.participant_type.is_moderator();
        let read_only = conversation.read_only != 0;
        let in_lobby = held_in_lobby(conversation);
        let chat = conversation.can(permissions::CHAT);
        let silence = if read_only {
            Some(Silence::ReadOnly)
        } else if in_lobby {
            Some(Silence::Lobby)
        } else if !chat {
            Some(Silence::NoChat)
        } else {
            None
        };
        let write = match silence {
            None => Offer::Yes,
            Some(Silence::Lobby) => Offer::NotNow(lobby()),
            Some(_) => Offer::No,
        };
        // Before the server had a react permission of its own, reacting needed the chat permission.
        let may_react = if talk.has("react-permission") { conversation.can(permissions::REACT) } else { chat };
        let react = talk.has("reactions") && !read_only && !in_lobby && may_react;
        let call = call(conversation);
        let group = matches!(conversation.kind, ConversationType::Group | ConversationType::Public);
        let one_to_one = matches!(conversation.kind, ConversationType::OneToOne | ConversationType::FormerOneToOne);
        let note_to_self = conversation.kind == ConversationType::NoteToSelf;
        Here {
            write,
            silence,
            react,
            call,
            moderate: moderator && group,
            pin: moderator && talk.has("pinned-messages"),
            attach: write.usable() && talk.attachments.allowed,
            polls: write.usable() && group,
            in_lobby,
            breakout_rooms: moderator && group && conversation.breakout_parent().is_none() && talk.breakout_rooms(),
            edits: talk.has("edit-messages"),
            edit_for: (!(note_to_self && talk.has("edit-messages-note-to-self"))).then_some(EDIT_FOR),
            delete_for: (!talk.has("delete-messages-unlimited")).then_some(DELETE_FOR),
            delete_others: moderator && !one_to_one,
            threads: talk.has("threads"),
        }
    }

    /// The conversation's threads: the list of them and a thread's view, where the server has threads.
    pub fn threads(&self) -> bool {
        self.threads
    }

    /// Starting a thread: a message sent with a title, where the person may write.
    pub fn start_thread(&self) -> bool {
        self.threads && self.write.usable()
    }

    /// What the person may do to `message`, at `now` (seconds since the epoch); `own` when it is the account's.
    pub fn message(&self, message: &Message, own: bool, now: i64) -> MessageActions {
        let open = !message.is_deleted() && !message.is_system();
        let write = self.write.usable();
        let age = now - message.timestamp;
        let within = |limit: Option<i64>| limit.is_none_or(|limit| age < limit);
        MessageActions {
            react: self.react && open,
            reply: write && open && message.is_replyable,
            reply_in_thread: write && open && self.threads && message.thread().is_some(),
            // Not a file's or a poll's: its text is the object's name, and saved as an edit it would lose the object.
            edit: write && open && own && self.edits && within(self.edit_for) && message.files().is_empty() && message.poll_id().is_none(),
            delete: write && open && (own || self.delete_others) && within(self.delete_for),
            pin: self.pin && open,
            forward: open,
            remind: open && !self.in_lobby,
        }
    }
}

/// What the person may do to one message. Copying, opening in the browser and saving its files are always there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MessageActions {
    pub react: bool,
    pub reply: bool,
    pub reply_in_thread: bool,
    pub edit: bool,
    pub delete: bool,
    pub pin: bool,
    pub forward: bool,
    pub remind: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use talk_api::conversations::ParticipantType;

    const ALL: u32 = permissions::CUSTOM
        | permissions::START_CALL
        | permissions::JOIN_CALL
        | permissions::IGNORE_LOBBY
        | permissions::PUBLISH_AUDIO
        | permissions::PUBLISH_VIDEO
        | permissions::PUBLISH_SCREEN
        | permissions::CHAT
        | permissions::REACT;
    /// What a participant has by default (Talk 25 gives 502 when nothing is set: everything but the lobby).
    const DEFAULT: u32 = ALL & !permissions::CUSTOM & !permissions::IGNORE_LOBBY;
    const NOW: i64 = 1_800_000_000;

    fn talk(features: &[&str]) -> TalkCapabilities {
        TalkCapabilities {
            version: "25.0.10".into(),
            features: features.iter().map(|feature| feature.to_string()).collect(),
            chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::Value::Null,
        }
    }

    fn server() -> TalkCapabilities {
        talk(&["reactions", "react-permission", "edit-messages", "edit-messages-note-to-self", "delete-messages-unlimited", "pinned-messages", "threads"])
    }

    fn conversation(kind: u8, participant: u8, permissions: u32) -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": "t", "type": kind, "displayName": "C", "participantType": participant, "permissions": permissions,
            "lastActivity": 1, "canStartCall": true
        }))
        .unwrap()
    }

    fn message(actor: &str, age: i64) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": 7, "token": "t", "actorType": "users", "actorId": actor, "actorDisplayName": actor, "timestamp": NOW - age,
            "message": "Hello", "messageParameters": {}, "systemMessage": "", "messageType": "comment", "isReplyable": true
        }))
        .unwrap()
    }

    fn user_in_group(permissions: u32) -> Conversation {
        conversation(2, 3, permissions)
    }

    #[test]
    fn a_member_with_every_permission_may_do_everything_but_moderate() {
        let here = Here::of(&user_in_group(DEFAULT), &server());
        assert_eq!(here.write, Offer::Yes);
        assert_eq!(here.silence, None);
        assert!(here.react && here.attach && here.polls);
        assert_eq!(here.call, Offer::Yes);
        assert!(!here.moderate && !here.pin);
        let own = here.message(&message("me", 60), true, NOW);
        assert_eq!(own, MessageActions { react: true, reply: true, reply_in_thread: false, edit: true, delete: true, pin: false, forward: true, remind: true });
        let theirs = here.message(&message("bob", 60), false, NOW);
        assert!(theirs.react && theirs.reply && !theirs.edit && !theirs.delete);
    }

    #[test]
    fn a_read_only_conversation_hides_writing_reacting_and_the_call() {
        let mut read_only = user_in_group(DEFAULT);
        read_only.read_only = 1;
        let here = Here::of(&read_only, &server());
        assert_eq!(here.write, Offer::No);
        assert_eq!(here.silence, Some(Silence::ReadOnly));
        assert!(!here.react && !here.attach && !here.polls);
        assert_eq!(here.call, Offer::No, "Talk refuses joining with 403, though canStartCall says yes");
        let own = here.message(&message("me", 60), true, NOW);
        assert_eq!(own, MessageActions { forward: true, remind: true, ..MessageActions::default() });
        // A moderator may still pin there, and nothing else.
        let mut moderated = read_only.clone();
        moderated.participant_type = ParticipantType::Moderator;
        let here = Here::of(&moderated, &server());
        let theirs = here.message(&message("bob", 60), false, NOW);
        assert!(theirs.pin && !theirs.delete && !theirs.react && !theirs.reply);
    }

    #[test]
    fn talk_updates_offer_reading_alone() {
        let mut changelog = conversation(4, 3, DEFAULT);
        changelog.read_only = 1;
        let here = Here::of(&changelog, &server());
        assert_eq!((here.write, here.call, here.react), (Offer::No, Offer::No, false));
    }

    #[test]
    fn without_the_chat_permission_only_reacting_stays_where_it_is_separate() {
        let custom = permissions::CUSTOM | permissions::START_CALL | permissions::JOIN_CALL | permissions::REACT;
        let here = Here::of(&user_in_group(custom), &server());
        assert_eq!(here.write, Offer::No);
        assert_eq!(here.silence, Some(Silence::NoChat));
        assert!(here.react);
        assert_eq!(here.call, Offer::Yes);
        let own = here.message(&message("me", 60), true, NOW);
        assert!(own.react && !own.reply && !own.edit && !own.delete);
        // Before the react permission, reacting went with the chat permission.
        let older = talk(&["reactions", "edit-messages", "delete-messages-unlimited"]);
        assert!(!Here::of(&user_in_group(custom), &older).react);
        assert!(!Here::of(&user_in_group(custom & !permissions::REACT), &server()).react);
    }

    #[test]
    fn the_lobby_holds_back_the_chat_and_the_call_for_now() {
        let mut lobby = user_in_group(DEFAULT);
        lobby.lobby_state = 1;
        lobby.can_start_call = false;
        let here = Here::of(&lobby, &server());
        assert!(here.in_lobby);
        assert!(matches!(here.write, Offer::NotNow(_)));
        assert_eq!(here.silence, Some(Silence::Lobby));
        assert!(matches!(here.call, Offer::NotNow(_)), "shown disabled, with why");
        assert!(!here.react);
        // Moderators, and those who may skip the lobby, are not held.
        let mut moderator = lobby.clone();
        moderator.participant_type = ParticipantType::Moderator;
        assert_eq!(Here::of(&moderator, &server()).write, Offer::Yes);
        let skipping = Conversation { permissions: DEFAULT | permissions::IGNORE_LOBBY, ..lobby };
        assert_eq!(Here::of(&skipping, &server()).write, Offer::Yes);
    }

    #[test]
    fn a_call_one_may_join_but_not_start_waits_for_someone_to_start_it() {
        let mut join_only = user_in_group(permissions::CUSTOM | permissions::JOIN_CALL | permissions::CHAT);
        join_only.can_start_call = false;
        assert!(matches!(Here::of(&join_only, &server()).call, Offer::NotNow(_)));
        join_only.has_call = true;
        assert_eq!(Here::of(&join_only, &server()).call, Offer::Yes);
        let no_join = user_in_group(permissions::CUSTOM | permissions::START_CALL | permissions::CHAT);
        assert_eq!(Here::of(&no_join, &server()).call, Offer::No);
        assert_eq!(Here::of(&conversation(6, 1, ALL), &server()).call, Offer::No, "a note to self has no calls");
    }

    #[test]
    fn moderators_moderate_pin_and_delete_others_messages_but_not_in_a_one_to_one() {
        let moderator = Here::of(&conversation(2, 2, ALL), &server());
        assert!(moderator.moderate && moderator.pin);
        let theirs = moderator.message(&message("bob", 60), false, NOW);
        assert!(theirs.delete && theirs.pin && !theirs.edit);
        let one_to_one = Here::of(&conversation(1, 1, ALL), &server());
        assert!(!one_to_one.moderate && one_to_one.pin, "both people in a one-to-one own it, and may pin");
        assert!(!one_to_one.message(&message("bob", 60), false, NOW).delete);
        assert!(!Here::of(&conversation(2, 2, ALL), &talk(&["reactions"])).pin, "a server without pins");
    }

    #[test]
    fn threads_and_breakout_rooms_follow_the_server_and_the_role() {
        let member = Here::of(&user_in_group(DEFAULT), &server());
        assert!(member.threads() && member.start_thread() && !member.breakout_rooms);
        let mut read_only = user_in_group(DEFAULT);
        read_only.read_only = 1;
        let reading = Here::of(&read_only, &server());
        assert!(reading.threads() && !reading.start_thread(), "a read-only conversation's threads are read, not started");
        assert!(!Here::of(&user_in_group(DEFAULT), &talk(&["reactions"])).threads(), "a server without threads");
        let mut with_rooms = server();
        with_rooms.features.insert("breakout-rooms-v1".into());
        with_rooms.config = serde_json::json!({"call": {"breakout-rooms": true}});
        assert!(Here::of(&conversation(2, 2, ALL), &with_rooms).breakout_rooms);
        assert!(!Here::of(&conversation(2, 2, ALL), &server()).breakout_rooms, "the server has them off");
        assert!(!Here::of(&conversation(1, 1, ALL), &with_rooms).breakout_rooms, "not in a one-to-one");
        assert!(!Here::of(&user_in_group(DEFAULT), &with_rooms).breakout_rooms, "not for a member");
        let mut room = conversation(2, 2, ALL);
        room.object_type = talk_api::breakout::PARENT_OBJECT_TYPE.into();
        room.object_id = "parent".into();
        assert!(!Here::of(&room, &with_rooms).breakout_rooms, "not in a breakout room");
    }

    #[test]
    fn edits_and_deletions_end_where_talk_ends_them() {
        let here = Here::of(&user_in_group(DEFAULT), &server());
        let old = message("me", EDIT_FOR + 1);
        assert!(!here.message(&old, true, NOW).edit, "a day old");
        assert!(here.message(&old, true, NOW).delete, "deleting has no limit on this server");
        let limited = Here::of(&user_in_group(DEFAULT), &talk(&["reactions", "edit-messages"]));
        assert!(!limited.message(&message("me", DELETE_FOR + 1), true, NOW).delete);
        assert!(limited.message(&message("me", DELETE_FOR - 1), true, NOW).delete);
        let note = Here::of(&conversation(6, 1, ALL), &server());
        assert!(note.message(&old, true, NOW).edit, "a note to self is edited for good");
        assert!(!Here::of(&user_in_group(DEFAULT), &talk(&["reactions"])).message(&message("me", 1), true, NOW).edit, "no edits on the server");
    }

    #[test]
    fn deleted_and_system_messages_offer_nothing_to_change() {
        let here = Here::of(&conversation(2, 2, ALL), &server());
        let mut system = message("bob", 60);
        system.message_type = talk_api::chat::MessageType::System;
        system.is_replyable = false;
        assert_eq!(here.message(&system, false, NOW), MessageActions::default());
        let mut deleted = message("me", 60);
        deleted.message_type = talk_api::chat::MessageType::CommentDeleted;
        assert_eq!(here.message(&deleted, true, NOW), MessageActions::default());
    }

    #[test]
    fn the_lines_in_the_composers_place_say_why() {
        assert_eq!(Silence::ReadOnly.line(), "This conversation is read-only.");
        assert_eq!(Silence::NoChat.line(), "You cannot write in this conversation.");
        assert!(Silence::Lobby.line().contains("lobby"));
    }
}
