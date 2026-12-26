//! Vox Nubis's portable core. No GTK, D-Bus or OS-specific code here (AGENTS.md, "Hard rules"): platform specifics
//! come in through traits, and each platform's app is a thin layer over this.
//!
//! - [`account`]: signing in through the browser, and where the credential is kept ([`account::CredentialStore`]).
//! - [`conversations`]: the conversation list, its order and incremental updates.
//! - [`timeline`]: one conversation's messages as a pure state machine: pages, new messages, edits, reactions,
//!   deletions and the outgoing queue merged into what the app shows.
//! - [`session`]: drives a timeline against the server: loading, waiting for new messages, pins, previews.
//! - [`conversation`]: the open conversation while it shows, on [`session`]: its commands one at a time, waiting for
//!   new messages, the outbox as the store gives it, previews, and the chat's signaling session for typing: what every platform's timeline
//!   renders from.
//! - [`rows`]: the timeline as a list's rows (days, the "New Messages" line, groups, runs, threads), each keyed, and
//!   the changes from one layout to the next.
//! - [`typing`]: who is typing, and when this client says it types.
//! - [`labels`]: what a screen reader says for the timeline's rows, and system messages' words.
//! - [`arrivals`]: new messages said by a screen reader as they arrive in the open conversation, a burst as one.
//! - [`reading_place`]: where a conversation was left, kept for the session, and where it opens again.
//! - [`composer`]: the composer's rules: a reply or an edit and its bar, Return and Escape, the draft, the mention
//!   list's word, a message's text to edit, Up in an empty field, and what spell checking leaves alone.
//! - [`drafts`]: what is typed and not sent, kept through a crash ([`drafts::DraftStore`]).
//! - [`files`]: the account's files (the account, drafts, the outbox, the cache) in the folders the platform gives,
//!   through its database where the platform gives one.
//! - [`migration`]: today's files moved into the account's database once, carefully.
//! - [`links`]: finding links in a message, and their previews.
//! - [`text`]: a message's text without its Markdown, where only plain text fits (a reply's quote).
//! - [`participants`]: a conversation's participants in order, and what the account may do to each.
//! - [`people`]: choosing people to start a conversation with or to add to one, and starting it.
//! - [`breakout`]: a conversation's breakout rooms: who is where, the moderator's draft, and calls that follow the
//!   rooms opening and closing.
//! - [`calls`]: the account's own call as the controls show it: joining, in the call, hung up, and leaves the server
//!   has not confirmed.
//! - [`call_layout`]: how a call's tiles are laid out: the stage, the grid's order and pages, the strip, what is
//!   hidden, and the video layer each tile asks for.
//! - [`call_basics`]: the call basics from Teams: the sheet before joining, "You are muted", the order of raised
//!   hands, push to talk, and what the call says while sharing.
//! - [`mini_call`]: the call kept in reach while out of sight: when the Mac's mini window shows, the active speaker on
//!   a stage of one (it and Linux's Compact View), their line and badges, and where the Mac's panel goes.
//! - [`pictures`]: large pictures made smaller before they are sent.
//! - [`playing`]: videos and sound files played: which play, streamed or fetched whole, their container, and what the
//!   player says when it cannot play.
//! - [`shared_items`]: a conversation's shared items in sections by kind: pictures, files, links, polls and the rest.
//! - [`pins`], [`threads`], [`polls`]: pinned messages and the banner, a conversation's threads, and a poll's state.
//! - [`notifications`]: which notifications alert, which are withdrawn, and which to dismiss when read.
//! - [`user_status`]: statuses as shown: cleared messages dropped, predefined ones filled in, their clear times.
//! - [`sounds`]: when a message sound or a call's ring plays: always, never, or unless do not disturb.
//! - [`updates`]: when to fetch the conversation list and the notifications: on Client Push's events, or on a timer.
//! - [`update_restart`]: restarting as the newer version once an update is installed: at once, or after the call.
//! - [`driver`]: the account while it runs, on all of the above: what every platform's app renders from.
//! - [`store`]: one state for each account (3.0.0, built in stages): keys with the account in them, the request clock,
//!   pending fields, intents, the disk's trait, and the list as this client keeps it (`store::account_list`).
//! - [`sidebar`]: the list in the sidebar's sections, the search by name, Go to Conversation's matches, and rows that
//!   hold still under the pointer.
//! - [`palette`]: Go To, Vox's palette: its sources over the engine (`quickpick`), the ids, and the rows' words.
//! - [`connection`]: the connection's banner, and connecting again after a failed start.
//! - [`ringing`]: which calls ring, and how a ring ends.
//! - [`sending`]: a message's requests, for the account's driver as it runs a conversation's outbox (the store's
//!   messages lane): posting, attaching, and what each failure means for the message.
//! - [`presence`]: the status heartbeat.
//! - [`i18n`]: the texts a person sees, marked for translation and looked up in the platform's catalogs.
//! - [`background`]: what the Mac's menu bar item and Dock badge show while it runs in the background.
//! - [`settings_rows`]: the settings Go To finds by name, with their pages, titles, keywords and platforms.
//! - [`mcp`]: Vox Nubis for AI agents: the Model Context Protocol and its tools, what each agent did, and what of the
//!   app an agent may see (never a sensitive conversation).

pub use talk_api;

pub mod account;
pub mod accounts;
pub mod allowed;
pub mod arrivals;
pub mod attention;
pub mod background;
pub mod breakout;
pub mod call_basics;
pub mod call_layout;
pub mod calls;
pub mod composer;
pub mod connection;
pub mod conversation;
pub mod conversations;
pub mod details;
pub mod driver;
pub mod drafts;
pub mod failure;
pub mod files;
pub mod migration;
pub mod forward;
pub mod i18n;
pub mod labels;
pub mod links;
pub mod list_filter;
pub mod mcp;
pub mod mini_call;
pub mod notifications;
pub mod palette;
pub mod participants;
pub mod people;
pub mod pictures;
pub mod pins;
pub mod playing;
pub mod polls;
pub mod private_reply;
pub mod presence;
pub mod product;
pub mod reactions;
pub mod reading_place;
pub mod sending;
pub mod ringing;
pub mod ringtones;
pub mod rows;
pub mod send_later;
pub mod sidebar;
pub mod session;
pub mod settings;
pub mod settings_rows;
pub mod unified;
pub mod shared_items;
pub mod sounds;
pub mod statuses;
pub mod store;
pub mod text;
pub mod threads;
pub mod timeline;
pub mod typing;
pub mod update_restart;
pub mod updates;
mod views;
pub mod user_status;
pub mod voice_recording;

/// A random reference id for an outgoing message: 64 hex characters, as Talk suggests (a sha256's length).
pub fn new_reference_id() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("the system's random source");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Now, in seconds since the epoch, for the timestamps Talk uses.
pub fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn reference_ids_are_random_hex() {
        let first = super::new_reference_id();
        assert_eq!(first.len(), 64);
        assert!(first.chars().all(|character| character.is_ascii_hexdigit()));
        assert_ne!(first, super::new_reference_id());
    }
}
