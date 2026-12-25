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
//!
//! **Renaming a thread** (Talk's `PUT .../threads/{id}`) is refused where writing is (the chat permission, a
//! read-only conversation, the lobby), to anyone who neither wrote the thread's first message nor is an owner or
//! moderator (403; a guest moderator counts as neither), and in a Matrix conversation (406).
//!
//! **Reply Privately** (capability `private-reply`) is refused (400) on one's own message, a message not written by a
//! user (a guest, a bot, a federated user), and from a guest's account; and (403) from a classified conversation. It
//! goes into the one-to-one with the author, which the server opens or makes for any user but oneself.

use crate::i18n::tr;
use talk_api::capabilities::TalkCapabilities;
use talk_api::chat::{ActorType, Message};
use talk_api::conversations::{permissions, Conversation, ConversationType, ParticipantType};

/// A conversation bridged to Matrix (`objectType`): Talk renames no thread there, as Matrix has no thread titles.
const MATRIX_OBJECT_TYPE: &str = "matrix";
/// The classified conversation's bit in `attributes`: nothing of it may leave, a private reply included.
const CLASSIFIED: u32 = 4;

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

/// The capabilities that apply in one conversation (docs/store.md, 9): the account's, narrowed for a federated
/// conversation to what its host allows once `talk_api` reads `remoteServer`. [`Here`] is worked out from these and
/// never from the session's alone: the store makes them from the conversation (`AccountDriver::capabilities_for`,
/// `AccountDriver::here` by its key), so a second account or a federated conversation cannot be judged by another
/// server's capabilities.
#[derive(Clone, Debug)]
pub struct ConversationCapabilities(TalkCapabilities);

impl ConversationCapabilities {
    /// The capabilities in `conversation` on an account whose server has `account`'s. One account, no federation
    /// read yet: the account's as they are.
    pub fn of(account: &TalkCapabilities, _conversation: &Conversation) -> Self {
        Self(account.clone())
    }
}

impl std::ops::Deref for ConversationCapabilities {
    type Target = TalkCapabilities;

    fn deref(&self) -> &TalkCapabilities {
        &self.0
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
    /// Renaming any thread, not only one's own: owners and moderators (not guest moderators), where they may write.
    rename_any_thread: bool,
    /// Renaming one's own threads: where the person may write and the server has threads, but in Matrix rooms.
    rename_threads: bool,
    /// Reply Privately from here: a group conversation, not classified, a user's account, `private-reply`.
    private_reply: bool,
}

impl Here {
    /// The answer for `conversation`, with the capabilities that apply in it.
    pub fn of(conversation: &Conversation, talk: &ConversationCapabilities) -> Self {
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
        let guest = matches!(conversation.participant_type, ParticipantType::Guest | ParticipantType::GuestModerator);
        let rename_threads = talk.has("threads") && write.usable() && conversation.object_type != MATRIX_OBJECT_TYPE;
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
            rename_any_thread: rename_threads && matches!(conversation.participant_type, ParticipantType::Owner | ParticipantType::Moderator),
            rename_threads,
            private_reply: group && !guest && conversation.attributes & CLASSIFIED == 0 && talk.has("private-reply"),
        }
    }

    /// Renaming a thread whose first message the account wrote (`own_first`), or any thread for an owner or a
    /// moderator; `own_first` is false where the first message is gone.
    pub fn rename_thread(&self, own_first: bool) -> bool {
        self.rename_any_thread || (self.rename_threads && own_first)
    }

    /// The conversation's threads: the list of them and a thread's view, where the server has threads.
    pub fn threads(&self) -> bool {
        self.threads
    }

    /// Starting a thread: a message sent with a title, where the person may write.
    pub fn start_thread(&self) -> bool {
        self.threads && self.write.usable()
    }

    /// Reply Privately on a message here, written by a user (`by_user`: not a guest, a bot or a federated user) and
    /// not the account (`own`): the server opens the one-to-one with them and keeps the quote there. The message
    /// menu's and Go To's.
    pub fn reply_privately_to(&self, by_user: bool, own: bool) -> bool {
        self.private_reply && by_user && !own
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
            reply_privately: open && message.is_replyable && self.reply_privately_to(message.actor_type == ActorType::Users, own),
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
    /// Reply Privately: in the one-to-one with the author (`crate::private_reply`).
    pub reply_privately: bool,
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

    fn talk(features: &[&str]) -> ConversationCapabilities {
        ConversationCapabilities(TalkCapabilities {
            version: "25.0.10".into(),
            features: features.iter().map(|feature| feature.to_string()).collect(),
            chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::Value::Null,
        })
    }

    fn server() -> ConversationCapabilities {
        talk(&["reactions", "react-permission", "edit-messages", "edit-messages-note-to-self", "delete-messages-unlimited", "pinned-messages", "threads", "private-reply"])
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
        assert_eq!(own, MessageActions { react: true, reply: true, reply_in_thread: false, edit: true, delete: true, pin: false, forward: true, remind: true, reply_privately: false });
        let theirs = here.message(&message("bob", 60), false, NOW);
        assert!(theirs.react && theirs.reply && !theirs.edit && !theirs.delete && theirs.reply_privately);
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
        with_rooms.0.features.insert("breakout-rooms-v1".into());
        with_rooms.0.config = serde_json::json!({"call": {"breakout-rooms": true}});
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
    fn reply_privately_is_for_another_users_message_in_a_group() {
        let group = Here::of(&user_in_group(DEFAULT), &server());
        assert!(group.message(&message("bob", 60), false, NOW).reply_privately);
        assert!(!group.message(&message("me", 60), true, NOW).reply_privately, "not on one's own message");
        for actor in ["guests", "bots", "federated_users"] {
            let mut theirs = message("bob", 60);
            theirs.actor_type = serde_json::from_value(serde_json::json!(actor)).unwrap();
            assert!(!group.message(&theirs, false, NOW).reply_privately, "not on a message from {actor}");
        }
        let one_to_one = Here::of(&conversation(1, 1, ALL), &server());
        assert!(!one_to_one.message(&message("bob", 60), false, NOW).reply_privately, "not in a one-to-one");
        assert!(Here::of(&conversation(3, 3, DEFAULT), &server()).message(&message("bob", 60), false, NOW).reply_privately, "a public conversation too");
        assert!(!Here::of(&conversation(2, 4, DEFAULT), &server()).message(&message("bob", 60), false, NOW).reply_privately, "not for a guest");
        let mut classified = user_in_group(DEFAULT);
        classified.attributes = CLASSIFIED;
        assert!(!Here::of(&classified, &server()).message(&message("bob", 60), false, NOW).reply_privately, "not from a classified conversation");
        let older = talk(&["reactions", "threads"]);
        assert!(!Here::of(&user_in_group(DEFAULT), &older).message(&message("bob", 60), false, NOW).reply_privately, "a server without private-reply");
        // Writing in the group is not needed: the reply is written in the one-to-one.
        let mut read_only = user_in_group(DEFAULT);
        read_only.read_only = 1;
        assert!(Here::of(&read_only, &server()).message(&message("bob", 60), false, NOW).reply_privately);
    }

    #[test]
    fn a_thread_is_renamed_by_its_author_or_a_moderator_where_they_may_write() {
        let member = Here::of(&user_in_group(DEFAULT), &server());
        assert!(member.rename_thread(true) && !member.rename_thread(false), "a member renames their own thread");
        let moderator = Here::of(&conversation(2, 2, ALL), &server());
        assert!(moderator.rename_thread(false), "a moderator renames any thread");
        assert!(!Here::of(&conversation(2, 6, ALL), &server()).rename_thread(false), "a guest moderator only their own");
        let mut read_only = conversation(2, 2, ALL);
        read_only.read_only = 1;
        assert!(!Here::of(&read_only, &server()).rename_thread(true), "nobody in a read-only conversation");
        let custom = permissions::CUSTOM | permissions::JOIN_CALL;
        assert!(!Here::of(&user_in_group(custom), &server()).rename_thread(true), "nobody without the chat permission");
        let mut matrix = conversation(2, 1, ALL);
        matrix.object_type = MATRIX_OBJECT_TYPE.into();
        assert!(!Here::of(&matrix, &server()).rename_thread(true), "nobody in a Matrix room");
        assert!(!Here::of(&conversation(2, 1, ALL), &talk(&["reactions"])).rename_thread(true), "a server without threads");
    }

    #[test]
    fn the_lines_in_the_composers_place_say_why() {
        assert_eq!(Silence::ReadOnly.line(), "This conversation is read-only.");
        assert_eq!(Silence::NoChat.line(), "You cannot write in this conversation.");
        assert!(Silence::Lobby.line().contains("lobby"));
    }
}
