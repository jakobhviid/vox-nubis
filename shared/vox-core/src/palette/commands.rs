//! Go To's commands (docs/palette.md, section 3, "Commands"): the table both apps read, each command's id, title,
//! aliases, keys per platform, whether it asks first, and when it applies, as a predicate over [`Context`], so "applies
//! when" is decided here for both apps. Linux's accelerators and its shortcuts dialog read their keys from it.
//!
//! Titles and aliases are translated where the registry is built ([`registry`]): the aliases of a command are one
//! text, its words separated by commas, so each language has its own words; in the "keywords" context, as the
//! settings catalog's keywords (`settings_rows`), which follow the same rules. The English title is matched too, in a
//! translated app (the maintainer's decision), never the English aliases.

use crate::i18n::{fill, to_translate, tr};
use quickpick::{Command, Entry, Kind, Registry};
use crate::allowed::{Here, Offer};
use talk_api::conversations::{Conversation, ConversationType};

/// Which app the registry is for: titles, keys and a few commands differ. The settings catalog's, so both tables
/// are read for one platform alike.
pub use crate::settings_rows::Platform;

/// What the commands' "applies when" is decided over: the app fills it in when Go To opens.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    pub signed_in: bool,
    /// The server lists open conversations to join (`listable-rooms`).
    pub open_conversations_listed: bool,
    /// The conversation open in the window, if any.
    pub conversation: Option<ConversationContext>,
    /// The account's call, if it is in one.
    pub call: Option<CallContext>,
    /// The account's status (`online`, `away`, `dnd`, `invisible`, `busy`), where it has one.
    pub status: Option<String>,
}

/// What the open conversation allows (`allowed::Here`, so Go To offers what the conversation's buttons and menus
/// offer), and its state.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ConversationContext {
    /// Its name, as the list shows it: a one-to-one's is the other person's ("Conversations with Anna Berg").
    pub name: String,
    pub one_to_one: bool,
    pub group: bool,
    pub favorite: bool,
    pub archived: bool,
    pub unread: bool,
    /// Talk's notification level: 1 always, 2 mentions, 3 never; 0 the default.
    pub notifications: u8,
    /// Moderating the conversation: its name, its people.
    pub moderate: bool,
    /// Writing: the message field.
    pub write: Offer,
    /// Sending files.
    pub attach: Offer,
    /// Making polls.
    pub polls: Offer,
    /// Starting a thread (a first message with a title), where the server has threads.
    pub start_thread: Offer,
    /// The call, started or joined.
    pub call: Offer,
    /// Waiting in the lobby: what reads the chat (read marks, threads, scheduled messages) waits with it.
    pub in_lobby: bool,
    pub can_leave: bool,
    pub can_delete: bool,
    pub can_archive: bool,
    pub has_call: bool,
    pub has_threads: bool,
    pub has_scheduled: bool,
    pub has_breakout_rooms: bool,
}

impl ConversationContext {
    /// What the conversation and the server say; the app adds what it knows besides (scheduled messages, breakout
    /// rooms).
    pub fn of(conversation: &Conversation, talk: &crate::allowed::ConversationCapabilities) -> Self {
        let here = Here::of(conversation, talk);
        let group = matches!(conversation.kind, ConversationType::Group | ConversationType::Public);
        // Files and polls are written, and wait with writing; where they can never be, they are not offered.
        let like_writing = |possible: bool| if possible { here.write } else { Offer::No };
        ConversationContext {
            name: conversation.display_name.clone(),
            one_to_one: conversation.kind == ConversationType::OneToOne,
            group,
            favorite: conversation.is_favorite,
            archived: conversation.is_archived,
            unread: conversation.unread_messages > 0,
            notifications: conversation.notification_level,
            moderate: here.moderate,
            write: here.write,
            attach: like_writing(talk.attachments.allowed),
            polls: like_writing(group),
            start_thread: like_writing(talk.has("threads")),
            call: here.call,
            in_lobby: here.in_lobby,
            can_leave: conversation.can_leave_conversation,
            can_delete: conversation.can_delete_conversation,
            can_archive: talk.has("archived-conversations-v2"),
            has_call: conversation.has_call,
            has_threads: talk.has("threads"),
            has_scheduled: false,
            has_breakout_rooms: false,
        }
    }
}

/// The account's call, as the commands need it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CallContext {
    pub muted: bool,
    pub camera_on: bool,
    pub hand_raised: bool,
    pub can_share_screen: bool,
    pub speaker_view: bool,
    pub moderator: bool,
    /// The call window's chat panel shows.
    pub chat_shown: bool,
}

/// A command as the table has it.
pub struct Definition {
    /// The id's name: `cmd:<name>`.
    pub name: &'static str,
    pub title: &'static str,
    /// The Mac's title where it differs.
    pub mac_title: Option<&'static str>,
    /// Its aliases, one text of words separated by commas, translated; empty for none.
    pub aliases: &'static str,
    /// The Mac's aliases where they differ.
    pub mac_aliases: Option<&'static str>,
    /// The key on Linux, as a GTK accelerator.
    pub linux: Option<&'static str>,
    /// The key on the Mac, as its menus draw it.
    pub mac: Option<&'static str>,
    /// Asks first: "…" on its title, the app's own confirmation, never shown before anything is typed.
    pub destructive: bool,
    /// Where it exists.
    pub only: Option<Platform>,
    pub applies: fn(&Context) -> bool,
    /// Why it cannot be done for now, where it applies but waits (the lobby): shown with this under its title, and
    /// choosing it says this rather than doing it (DESIGN.md, "What cannot be done").
    pub held: fn(&Context) -> Option<&'static str>,
    /// Commands of which one applies at a time (the one that differs from now).
    pub exclusive: Option<&'static str>,
    /// The line under the title, where the title says little alone: what the statuses set ("Away" sets the status).
    pub detail: Option<&'static str>,
    /// Enter opens a list in Go To itself, in place (message mode, Conversations with Anna): "›" at the row's end.
    pub opens_list: bool,
}

fn open(context: &Context) -> Option<&ConversationContext> {
    context.conversation.as_ref()
}

fn with(context: &Context, test: impl Fn(&ConversationContext) -> bool) -> bool {
    open(context).is_some_and(test)
}

fn in_call(context: &Context, test: impl Fn(&CallContext) -> bool) -> bool {
    context.call.as_ref().is_some_and(test)
}

/// Where it can be done, or waits: shown.
fn shown(context: &Context, offer: impl Fn(&ConversationContext) -> Offer) -> bool {
    with(context, |conversation| offer(conversation).shown())
}

/// Why it waits.
fn waiting(context: &Context, offer: impl Fn(&ConversationContext) -> Offer) -> Option<&'static str> {
    open(context).and_then(|conversation| offer(conversation).reason())
}

/// What reads the chat waits with the lobby.
fn reading(context: &Context) -> Option<&'static str> {
    with(context, |conversation| conversation.in_lobby).then(crate::allowed::lobby)
}

fn never(_: &Context) -> Option<&'static str> {
    None
}

/// No call of the account's yet, and the conversation's call shown.
fn callable(context: &Context, on: bool) -> bool {
    context.call.is_none() && with(context, |conversation| conversation.call.shown() && conversation.has_call == on)
}

fn status_is_not(context: &Context, status: &str) -> bool {
    context.signed_in && context.status.as_deref() != Some(status)
}

const fn command(name: &'static str, title: &'static str, applies: fn(&Context) -> bool) -> Definition {
    Definition { name, title, mac_title: None, aliases: "", mac_aliases: None, linux: None, mac: None, destructive: false, only: None, applies, held: never, exclusive: None, detail: None, opens_list: false }
}

// Translators: the line under the statuses in Go To (Online, Away, Busy…): what they set.
const STATUS: &str = to_translate("Status");

/// Every command, in the order `>` lists them by when none is used yet (they are sorted by title there).
// Translators: Go To's commands. A text of aliases is a few words, separated by commas, that people type for the
// command; each word three letters or more, at most three, none the same as another command's name.
pub const COMMANDS: &[Definition] = &[
    Definition { aliases: crate::to_translate_in!("keywords", "chat, message, group"), linux: Some("<Control>n"), mac: Some("⌘N"), ..command("new-conversation", to_translate("New Conversation…"), |context| context.signed_in) },
    Definition { mac: Some("⇧⌘N"), only: Some(Platform::Mac), ..command("new-group", to_translate("New Group…"), |context| context.signed_in) },
    command("join-open-conversation", to_translate("Join Open Conversation…"), |context| context.signed_in && context.open_conversations_listed),
    Definition { linux: Some("<Control><Shift>k"), mac: Some("⇧⌘K"), opens_list: true, ..command("search-messages", to_translate("Search Messages"), |context| context.signed_in) },
    // The open conversation's ways into message mode and its people (docs/palette.md, decision 10): each opens a list
    // in Go To, its name filled in by `offered`.
    // Translators: a Go To command: searches the messages of the conversation open.
    Definition { opens_list: true, ..command("search-here", to_translate("Search Messages Here"), |context| open(context).is_some()) },
    // Translators: a Go To command on an open one-to-one: the conversations both are in. {name} is the other person's.
    Definition { opens_list: true, ..command("conversations-with", to_translate("Conversations with {name}"), |context| with(context, |conversation| conversation.one_to_one)) },
    // Translators: a Go To command on an open one-to-one: searches the messages they wrote. {name} is the other
    // person's.
    Definition { opens_list: true, ..command("messages-from", to_translate("Messages from {name}"), |context| with(context, |conversation| conversation.one_to_one)) },
    // The Mac's Find… opens a bar that asks for the term first, hence its ellipsis (Edit > Find, as Notes' and Mail's).
    Definition { mac_title: Some(to_translate("Find in Conversation…")), linux: Some("<Control>f"), mac: Some("⌘F"), ..command("find-in-conversation", to_translate("Find in Conversation"), |context| open(context).is_some()) },
    // The Mac's inspector key and words, as Messages' Show Details (View > Show Details).
    Definition { mac_title: Some(to_translate("Show Details")), aliases: crate::to_translate_in!("keywords", "info"), linux: Some("F9"), mac: Some("⌥⌘I"), ..command("conversation-details", to_translate("Conversation Details"), |context| open(context).is_some()) },
    Definition { held: reading, ..command("threads", to_translate("Threads"), |context| with(context, |conversation| conversation.has_threads)) },
    Definition { held: reading, ..command("scheduled-messages", to_translate("Scheduled Messages"), |context| with(context, |conversation| conversation.has_scheduled && conversation.write.shown())) },
    command("breakout-rooms", to_translate("Breakout Rooms…"), |context| with(context, |conversation| conversation.moderate || (conversation.group && conversation.has_breakout_rooms))),
    Definition { aliases: crate::to_translate_in!("keywords", "invite"), ..command("add-people", to_translate("Add People…"), |context| with(context, |conversation| conversation.moderate)) },
    command("rename-conversation", to_translate("Rename Conversation…"), |context| with(context, |conversation| conversation.moderate)),
    Definition { mac: Some("⇧⌘U"), held: reading, exclusive: Some("read"), ..command("mark-read", to_translate("Mark as Read"), |context| with(context, |conversation| conversation.unread)) },
    Definition { mac: Some("⇧⌘U"), held: reading, exclusive: Some("read"), ..command("mark-unread", to_translate("Mark as Unread"), |context| with(context, |conversation| !conversation.unread)) },
    Definition { aliases: crate::to_translate_in!("keywords", "pin, star"), exclusive: Some("favorite"), ..command("add-favorite", to_translate("Add to Favorites"), |context| with(context, |conversation| !conversation.favorite)) },
    Definition { aliases: crate::to_translate_in!("keywords", "unpin, unstar"), exclusive: Some("favorite"), ..command("remove-favorite", to_translate("Remove from Favorites"), |context| with(context, |conversation| conversation.favorite)) },
    Definition { aliases: crate::to_translate_in!("keywords", "unmute conversation"), exclusive: Some("notifications"), ..command("notify-all", to_translate("Notifications: All Messages"), |context| with(context, |conversation| conversation.notifications != 1)) },
    Definition { exclusive: Some("notifications"), ..command("notify-mentions", to_translate("Notifications: Mentions Only"), |context| with(context, |conversation| conversation.notifications != 2)) },
    Definition { aliases: crate::to_translate_in!("keywords", "mute conversation, silence"), exclusive: Some("notifications"), ..command("notify-off", to_translate("Notifications: Off"), |context| with(context, |conversation| conversation.notifications != 3)) },
    Definition { mac: Some("⌃⌘A"), exclusive: Some("archive"), ..command("archive", crate::to_translate_in!("verb", "Archive"), |context| with(context, |conversation| conversation.can_archive && !conversation.archived)) },
    Definition { mac: Some("⌃⌘A"), exclusive: Some("archive"), ..command("unarchive", to_translate("Unarchive"), |context| with(context, |conversation| conversation.can_archive && conversation.archived)) },
    command("copy-link", to_translate("Copy Link"), |context| open(context).is_some()),
    command("open-in-browser", to_translate("Open in Browser"), |context| open(context).is_some()),
    Definition { only: Some(Platform::Mac), ..command("open-in-new-window", to_translate("Open in New Window"), |context| open(context).is_some()) },
    Definition { mac_title: Some(to_translate("Attach Files…")), linux: Some("<Control>o"), mac: Some("⇧⌘A"), held: |context| waiting(context, |conversation| conversation.attach), ..command("attach-file", to_translate("Attach File…"), |context| shown(context, |conversation| conversation.attach)) },
    Definition { held: |context| waiting(context, |conversation| conversation.polls), ..command("new-poll", to_translate("New Poll…"), |context| shown(context, |conversation| conversation.polls)) },
    Definition { held: |context| waiting(context, |conversation| conversation.start_thread), ..command("new-thread", to_translate("New Thread…"), |context| shown(context, |conversation| conversation.start_thread)) },
    Definition { destructive: true, ..command("leave-conversation", to_translate("Leave Conversation…"), |context| with(context, |conversation| conversation.can_leave)) },
    Definition { aliases: crate::to_translate_in!("keywords", "trash, remove"), destructive: true, ..command("delete-conversation", to_translate("Delete Conversation…"), |context| with(context, |conversation| conversation.can_delete)) },
    Definition { aliases: crate::to_translate_in!("keywords", "phone, dial"), held: |context| waiting(context, |conversation| conversation.call), exclusive: Some("call"), ..command("start-call", to_translate("Start Call"), |context| callable(context, false)) },
    Definition { aliases: crate::to_translate_in!("keywords", "phone, dial"), held: |context| waiting(context, |conversation| conversation.call), exclusive: Some("call"), ..command("join-call", to_translate("Join Call"), |context| callable(context, true)) },
    Definition { held: |context| waiting(context, |conversation| conversation.call), exclusive: Some("video"), ..command("start-video-call", to_translate("Start Video Call"), |context| callable(context, false)) },
    Definition { held: |context| waiting(context, |conversation| conversation.call), exclusive: Some("video"), ..command("join-with-video", to_translate("Join with Video"), |context| callable(context, true)) },
    Definition { linux: Some("m"), mac: Some("⇧⌘M"), exclusive: Some("mute"), ..command("mute", to_translate("Mute"), |context| in_call(context, |call| !call.muted)) },
    Definition { linux: Some("m"), mac: Some("⇧⌘M"), exclusive: Some("mute"), ..command("unmute", to_translate("Unmute"), |context| in_call(context, |call| call.muted)) },
    Definition { linux: Some("v"), mac: Some("⇧⌘O"), exclusive: Some("camera"), ..command("camera-on", to_translate("Turn Camera On"), |context| in_call(context, |call| !call.camera_on)) },
    Definition { linux: Some("v"), mac: Some("⇧⌘O"), exclusive: Some("camera"), ..command("camera-off", to_translate("Turn Camera Off"), |context| in_call(context, |call| call.camera_on)) },
    Definition { mac: Some("⇧⌘E"), ..command("share-screen", to_translate("Share Screen…"), |context| in_call(context, |call| call.can_share_screen)) },
    Definition { linux: Some("r"), mac: Some("⇧⌘Y"), exclusive: Some("hand"), ..command("raise-hand", to_translate("Raise Hand"), |context| in_call(context, |call| !call.hand_raised)) },
    Definition { linux: Some("r"), mac: Some("⇧⌘Y"), exclusive: Some("hand"), ..command("lower-hand", to_translate("Lower Hand"), |context| in_call(context, |call| call.hand_raised)) },
    Definition { linux: Some("l"), mac: Some("⌥⌘1"), exclusive: Some("view"), ..command("grid-view", to_translate("Grid View"), |context| in_call(context, |call| call.speaker_view)) },
    Definition { linux: Some("l"), mac: Some("⌥⌘2"), exclusive: Some("view"), ..command("speaker-view", to_translate("Speaker View"), |context| in_call(context, |call| !call.speaker_view)) },
    Definition { mac: Some("⇧⌘0"), ..command("show-call", to_translate("Show Call"), |context| context.call.is_some()) },
    // The call window's chat: Linux's panel (F9, as GNOME's side panes), the Mac's Chat inspector (⇧⌘C, among the
    // call's ⇧⌘ keys).
    Definition { linux: Some("F9"), mac: Some("⇧⌘C"), exclusive: Some("chat"), ..command("show-chat", to_translate("Show Chat"), |context| in_call(context, |call| !call.chat_shown)) },
    Definition { linux: Some("F9"), mac: Some("⇧⌘C"), exclusive: Some("chat"), ..command("hide-chat", to_translate("Hide Chat"), |context| in_call(context, |call| call.chat_shown)) },
    Definition { aliases: crate::to_translate_in!("keywords", "hang up"), mac: Some("⇧⌘H"), ..command("leave-call", to_translate("Leave Call"), |context| context.call.is_some()) },
    Definition { destructive: true, ..command("end-call-for-everyone", to_translate("End Call for Everyone…"), |context| in_call(context, |call| call.moderator)) },
    Definition { exclusive: Some("status"), detail: Some(STATUS), ..command("status-online", to_translate("Online"), |context| status_is_not(context, "online")) },
    Definition { exclusive: Some("status"), detail: Some(STATUS), ..command("status-away", to_translate("Away"), |context| status_is_not(context, "away")) },
    Definition { exclusive: Some("status"), detail: Some(STATUS), ..command("status-busy", to_translate("Busy"), |context| status_is_not(context, "busy")) },
    Definition { aliases: crate::to_translate_in!("keywords", "dnd"), exclusive: Some("status"), detail: Some(STATUS), ..command("status-dnd", to_translate("Do Not Disturb"), |context| status_is_not(context, "dnd")) },
    Definition { exclusive: Some("status"), detail: Some(STATUS), ..command("status-invisible", to_translate("Invisible"), |context| status_is_not(context, "invisible")) },
    command("status-message", to_translate("Set Status Message…"), |context| context.signed_in),
    // Linux's Preferences and the Mac's Settings… are each other's alias.
    Definition { mac_title: Some(to_translate("Settings…")), aliases: crate::to_translate_in!("keywords", "settings, options"), mac_aliases: Some(crate::to_translate_in!("keywords", "preferences, options")), linux: Some("<Control>comma"), mac: Some("⌘,"), ..command("preferences", to_translate("Preferences"), |_| true) },
    Definition { linux: Some("<Control>question"), only: Some(Platform::Linux), ..command("keyboard-shortcuts", to_translate("Keyboard Shortcuts"), |_| true) },
    // The window's areas (Linux's `areas.rs`): Alt+1 to Alt+4, F6 being a laptop's media key. On the Mac ⌃1 to ⌃4,
    // as ⌘1 to ⌘9 are the favourites there (docs/palette.md, section 7).
    Definition { aliases: crate::to_translate_in!("keywords", "list"), linux: Some("<Alt>1"), mac: Some("⌃1"), ..command("go-to-sidebar", to_translate("Go to Sidebar"), |context| context.signed_in) },
    Definition { aliases: crate::to_translate_in!("keywords", "timeline"), linux: Some("<Alt>2"), mac: Some("⌃2"), ..command("go-to-messages", to_translate("Go to Messages"), |context| open(context).is_some()) },
    Definition { aliases: crate::to_translate_in!("keywords", "composer, write"), linux: Some("<Alt>3"), mac: Some("⌃3"), held: |context| waiting(context, |conversation| conversation.write), ..command("go-to-message-field", to_translate("Go to Message Field"), |context| shown(context, |conversation| conversation.write)) },
    Definition { aliases: crate::to_translate_in!("keywords", "pane"), linux: Some("<Alt>4"), mac: Some("⌃4"), ..command("go-to-details", to_translate("Go to Details"), |context| open(context).is_some()) },
];

/// A command's entry id.
pub fn id(name: &str) -> String {
    format!("cmd:{name}")
}

/// The definition of the command named `name`.
pub fn definition(name: &str) -> Option<&'static Definition> {
    COMMANDS.iter().find(|definition| definition.name == name)
}

impl Definition {
    /// Whether the command exists on `platform`.
    pub fn on(&self, platform: Platform) -> bool {
        self.only.is_none_or(|only| only == platform)
    }

    /// The title's text on `platform`, as the catalogs know it (with its context, where it has one).
    fn title_text(&self, platform: Platform) -> &'static str {
        match (platform, self.mac_title) {
            (Platform::Mac, Some(title)) => title,
            _ => self.title,
        }
    }

    /// The English title on `platform`.
    pub fn english_title(&self, platform: Platform) -> &'static str {
        let text = self.title_text(platform);
        text.split_once('\u{4}').map_or(text, |(_, english)| english)
    }

    /// The key on `platform`.
    pub fn key(&self, platform: Platform) -> Option<&'static str> {
        match platform {
            Platform::Linux => self.linux,
            Platform::Mac => self.mac,
        }
    }

    /// The command's entry on `platform`, its texts translated.
    pub fn entry(&self, platform: Platform) -> Entry {
        let english = self.english_title(platform);
        let title = tr(self.title_text(platform));
        let aliases = match (platform, self.mac_aliases) {
            (Platform::Mac, Some(aliases)) => aliases,
            _ => self.aliases,
        };
        let aliases: Vec<String> = if aliases.is_empty() { Vec::new() } else { tr(aliases).split(',').map(|alias| alias.trim().to_string()).filter(|alias| !alias.is_empty()).collect() };
        let entry = Entry::new(id(self.name), Kind::Command, title).other_title(english).aliases(aliases).shortcut(self.key(platform)).destructive(self.destructive).opens_list(self.opens_list);
        match self.detail {
            Some(detail) => entry.detail(tr(detail)),
            None => entry,
        }
    }
}

/// The registry of `platform`'s commands, translated now.
pub fn registry(platform: Platform) -> Registry<Context> {
    Registry::new(
        COMMANDS
            .iter()
            .filter(|definition| definition.on(platform))
            .map(|definition| Command { entry: definition.entry(platform), applies: definition.applies, exclusive: definition.exclusive })
            .collect(),
    )
}

/// Why the command named `name` waits in `context`, where it does: Go To shows it, and choosing it says this.
pub fn held(name: &str, context: &Context) -> Option<&'static str> {
    definition(name).and_then(|definition| (definition.held)(context))
}

/// The commands Go To offers in `context`, from `registry`: those that apply, each that waits with why as its line,
/// and the open conversation's name in the titles that name it ("Conversations with Anna Berg").
pub fn offered(registry: &Registry<Context>, context: &Context) -> Vec<Entry> {
    let named = |title: &str| match &context.conversation {
        Some(conversation) if title.contains("{name}") => fill(title, &[("name", &conversation.name)]),
        _ => title.to_string(),
    };
    registry
        .applicable(context)
        .map(|entry| {
            let name = entry.id.strip_prefix("cmd:").unwrap_or(&entry.id);
            let mut entry = entry.clone();
            entry.title = named(&entry.title);
            entry.other_title = entry.other_title.as_deref().map(named);
            match held(name, context) {
                Some(why) => entry.detail(why),
                None => entry,
            }
        })
        .collect()
}

/// Linux's accelerators from the table, for the commands that have a key and an action of the window's: the action's
/// name for each command is the app's to give (`action`), `None` where the key is the call window's own.
pub fn linux_accelerators(action: impl Fn(&str) -> Option<&'static str>) -> Vec<(&'static str, &'static str)> {
    COMMANDS.iter().filter(|definition| definition.on(Platform::Linux)).filter_map(|definition| Some((action(definition.name)?, definition.linux?))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(registry: &Registry<Context>, context: &Context) -> Vec<String> {
        registry.applicable(context).map(|entry| entry.title.clone()).collect()
    }

    #[test]
    fn the_alias_rules_hold_on_both_platforms() {
        for platform in [Platform::Linux, Platform::Mac] {
            // With the settings Go To finds there: a command's alias is never a setting's title or keyword.
            let settings = super::super::sources::settings(crate::settings_rows::rows_on(platform), false, |_| true);
            let broken = registry(platform).check(&settings);
            assert!(broken.is_empty(), "{platform:?}: {broken:#?}");
        }
    }

    #[test]
    fn destructive_commands_end_in_an_ellipsis() {
        for definition in COMMANDS.iter().filter(|definition| definition.destructive) {
            assert!(definition.title.ends_with('…'), "{}", definition.name);
        }
        let names: std::collections::HashSet<&str> = COMMANDS.iter().map(|definition| definition.name).collect();
        assert_eq!(names.len(), COMMANDS.len(), "each name once");
    }

    #[test]
    fn only_what_applies_now() {
        let registry = registry(Platform::Linux);
        let signed_out = Context::default();
        assert_eq!(titles(&registry, &signed_out), ["Preferences", "Keyboard Shortcuts"]);
        let home = Context { signed_in: true, status: Some("online".into()), ..Context::default() };
        let shown = titles(&registry, &home);
        assert!(shown.contains(&"New Conversation…".to_string()) && shown.contains(&"Do Not Disturb".to_string()));
        assert!(!shown.contains(&"Online".to_string()), "the status that differs from now");
        assert!(!shown.iter().any(|title| title == "Mute" || title == "Archive"), "no call, no conversation");
        let conversation = ConversationContext { group: true, moderate: true, unread: true, write: Offer::Yes, call: Offer::Yes, can_delete: true, can_archive: true, ..ConversationContext::default() };
        let open = Context { conversation: Some(conversation), ..home.clone() };
        let shown = titles(&registry, &open);
        for title in ["Mark as Read", "Add to Favorites", "Archive", "Start Call", "Delete Conversation…", "Add People…", "Breakout Rooms…"] {
            assert!(shown.contains(&title.to_string()), "{title}");
        }
        for title in ["Mark as Unread", "Join Call", "Mute", "Leave Conversation…", "Open in New Window"] {
            assert!(!shown.contains(&title.to_string()), "{title}");
        }
        let calling = Context { call: Some(CallContext { muted: true, ..CallContext::default() }), ..open };
        let shown = titles(&registry, &calling);
        assert!(shown.contains(&"Unmute".to_string()) && shown.contains(&"Leave Call".to_string()) && !shown.contains(&"Mute".to_string()));
        assert!(!shown.contains(&"Start Call".to_string()), "already in a call");
    }

    #[test]
    fn the_open_conversations_commands_name_it_and_open_a_list() {
        for platform in [Platform::Linux, Platform::Mac] {
            let registry = registry(platform);
            let one_to_one = ConversationContext { name: "Anna Berg".into(), one_to_one: true, ..ConversationContext::default() };
            let context = Context { signed_in: true, conversation: Some(one_to_one), ..Context::default() };
            let offered = offered(&registry, &context);
            let shown = |name: &str| offered.iter().find(|entry| entry.id == id(name)).map(|entry| (entry.title.clone(), entry.opens_list));
            assert_eq!(shown("conversations-with"), Some(("Conversations with Anna Berg".to_string(), true)));
            assert_eq!(shown("messages-from"), Some(("Messages from Anna Berg".to_string(), true)));
            assert_eq!(shown("search-here"), Some(("Search Messages Here".to_string(), true)));
            assert_eq!(shown("search-messages").map(|(_, list)| list), Some(true));
            assert_eq!(shown("conversation-details").map(|(_, list)| list), Some(false), "it shows the details beside");
            assert_eq!(shown("open-in-new-window").is_some(), platform == Platform::Mac);
            let group = Context { conversation: Some(ConversationContext { name: "Design review".into(), group: true, ..ConversationContext::default() }), ..context.clone() };
            let offered = super::offered(&registry, &group);
            assert!(offered.iter().any(|entry| entry.id == id("search-here")));
            assert!(!offered.iter().any(|entry| entry.id == id("conversations-with") || entry.id == id("messages-from")), "a group's people are many");
            assert!(!super::offered(&registry, &Context { conversation: None, ..context }).iter().any(|entry| entry.id == id("search-here")));
        }
    }

    fn talk() -> crate::allowed::ConversationCapabilities {
        let talk = talk_api::capabilities::TalkCapabilities {
            version: "25.0.10".into(),
            features: ["reactions", "react-permission", "threads", "archived-conversations-v2"].iter().map(|feature| feature.to_string()).collect(),
            chat: talk_api::capabilities::ChatConfig { max_length: 32000, read_privacy_private: false, typing_privacy_private: false },
            attachments: talk_api::capabilities::AttachmentsConfig { allowed: true, folder: "/Talk".into(), conversation_subfolders: false },
            config: serde_json::Value::Null,
        };
        let conversation = serde_json::from_value(serde_json::json!({ "id": 1, "token": "t", "type": 2, "displayName": "C", "participantType": 3, "lastActivity": 1 })).unwrap();
        crate::allowed::ConversationCapabilities::of(&talk, &conversation)
    }

    /// A member's group conversation, as the server gives it (Talk 25's default permissions).
    fn member_in_group() -> Conversation {
        serde_json::from_value(serde_json::json!({
            "id": 1, "token": "t", "type": 2, "displayName": "C", "participantType": 3, "permissions": 502,
            "lastActivity": 1, "canStartCall": true, "canLeaveConversation": true
        }))
        .unwrap()
    }

    /// What Go To offers in the conversation, each title with why it waits, where it does.
    fn offers(conversation: &Conversation) -> Vec<(String, Option<String>)> {
        let context = Context { signed_in: true, conversation: Some(ConversationContext::of(conversation, &talk())), ..Context::default() };
        offered(&registry(Platform::Linux), &context).into_iter().map(|entry| (entry.title, entry.detail)).collect()
    }

    fn has(offers: &[(String, Option<String>)], title: &str) -> Option<Option<String>> {
        offers.iter().find(|(shown, _)| shown == title).map(|(_, why)| why.clone())
    }

    #[test]
    fn go_to_offers_what_the_conversation_allows() {
        let member = offers(&member_in_group());
        for title in ["Start Call", "Start Video Call", "Attach File…", "New Poll…", "New Thread…", "Go to Message Field", "Leave Conversation…", "Threads"] {
            assert_eq!(has(&member, title), Some(None), "{title} is offered and can be done");
        }
        for title in ["Add People…", "Rename Conversation…", "Breakout Rooms…"] {
            assert_eq!(has(&member, title), None, "{title} is for moderators");
        }
    }

    #[test]
    fn a_read_only_conversation_offers_no_writing_and_no_call() {
        let mut read_only = member_in_group();
        read_only.read_only = 1;
        let offers = offers(&read_only);
        for title in ["Start Call", "Join Call", "Start Video Call", "Attach File…", "New Poll…", "New Thread…", "Go to Message Field", "Scheduled Messages"] {
            assert_eq!(has(&offers, title), None, "{title} can never be done there");
        }
        for title in ["Leave Conversation…", "Mark as Unread", "Conversation Details", "Copy Link"] {
            assert_eq!(has(&offers, title), Some(None), "{title} still can");
        }
    }

    #[test]
    fn the_lobby_shows_what_waits_with_why_and_choosing_it_says_so() {
        let mut lobby = member_in_group();
        lobby.lobby_state = 1;
        lobby.can_start_call = false;
        let offers = offers(&lobby);
        let why = Some(Some(crate::allowed::lobby().to_string()));
        for title in ["Start Call", "Start Video Call", "Attach File…", "New Poll…", "New Thread…", "Go to Message Field", "Mark as Unread", "Threads"] {
            assert_eq!(has(&offers, title), why, "{title} waits for the lobby");
        }
        assert_eq!(has(&offers, "Leave Conversation…"), Some(None));
        let context = Context { signed_in: true, conversation: Some(ConversationContext::of(&lobby, &talk())), ..Context::default() };
        assert_eq!(held("start-call", &context), Some(crate::allowed::lobby()));
        assert_eq!(held("leave-conversation", &context), None);
        assert_eq!(held("copy-link", &context), None);
    }

    #[test]
    fn a_call_one_may_only_join_waits_for_someone_to_start_it() {
        let mut join_only = member_in_group();
        join_only.permissions = talk_api::conversations::permissions::CUSTOM | talk_api::conversations::permissions::JOIN_CALL | talk_api::conversations::permissions::CHAT;
        join_only.can_start_call = false;
        assert!(matches!(has(&offers(&join_only), "Start Call"), Some(Some(_))), "shown, with why");
        join_only.has_call = true;
        let offers = offers(&join_only);
        assert_eq!(has(&offers, "Join Call"), Some(None));
        assert_eq!(has(&offers, "Start Call"), None);
        let mut note = member_in_group();
        note.kind = ConversationType::NoteToSelf;
        assert_eq!(has(&self::offers(&note), "Start Call"), None, "a note to self has no calls");
    }

    #[test]
    fn titles_and_keys_per_platform() {
        let linux = definition("preferences").unwrap().entry(Platform::Linux);
        let mac = definition("preferences").unwrap().entry(Platform::Mac);
        assert_eq!((linux.title.as_str(), linux.shortcut.as_deref()), ("Preferences", Some("<Control>comma")));
        assert_eq!((mac.title.as_str(), mac.shortcut.as_deref()), ("Settings…", Some("⌘,")));
        assert_eq!(linux.aliases, ["settings", "options"]);
        assert_eq!(mac.aliases, ["preferences", "options"]);
        assert_eq!(definition("archive").unwrap().entry(Platform::Linux).title, "Archive", "its context is not shown");
        assert_eq!(definition("status-away").unwrap().entry(Platform::Mac).detail.as_deref(), Some("Status"), "a status says what it sets");
        assert_eq!(definition("archive").unwrap().entry(Platform::Linux).detail, None);
        assert!(registry(Platform::Linux).get("cmd:open-in-new-window").is_none());
        assert!(registry(Platform::Mac).get("cmd:keyboard-shortcuts").is_none());
        let accelerators = linux_accelerators(|name| (name == "new-conversation").then_some("app.new-conversation"));
        assert_eq!(accelerators, [("app.new-conversation", "<Control>n")]);
    }
}
