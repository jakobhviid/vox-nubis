//! The store: one state for each account, which both apps draw from (docs/store.md; ARCHITECTURE.md, "The store").
//! Built in stages; stages 0 (the groundwork), 1 (the conversation list and archive state), 2 (one persistence layer)
//! and 3 (read state and threads) are in, and stages 4a (the apps' derived state) and 4b (rings, notifications and
//! the call manager) as far as ROADMAP.md says:
//!
//! - [`keys`]: what entities are known by, every key carrying its account.
//! - [`clock`]: the account's request clock, which tells two answers about one thing apart.
//! - [`pending`]: a field changed here over the server's value, and when a fetch ends it; per conversation, its
//!   attendee fields.
//! - [`intents`]: every change as a typed intent, with who asked for it, and the queue the driver runs them from.
//! - [`disk`]: where the store keeps what it keeps, behind a trait.
//! - [`account_list`]: the conversation list, each row worked out from the server's snapshot and what was done here
//!   and not in a list yet, on the clock.
//! - [`read`]: what the person has seen of each conversation and its threads, one state whatever the number of views,
//!   and the unread counts worked out from it.
//! - [`refresh`]: the conversations marked stale, fetched alone, and what in a timeline marks one.
//! - [`open`]: the open conversation as its views draw it (stage 4a): the conversation, what may be done there, its
//!   pin, its participants.
//! - [`participants`]: the participants of the conversations open in a view, fetched while one wants them.
//! - [`threads`]: each conversation's threads, a thread's messages for the pane, and renames and levels set here.
//! - [`notifications`]: the account's notifications, which alert, which are withdrawn and which a read settles.
//! - [`calls`]: each conversation's ring for its current call, from noticed to over, the missed calls, and the call
//!   manager: this client's call and its leaves, call waiting and Hold.
//! - [`app`]: the app's store above the accounts: every account's driver by its key, the call manager, whose messages
//!   are one's own, the merged list and summary, and the intents for all accounts.
//! - [`identities`]: whose message is one's own, from one's actors on every account signed in.
//! - [`pairs`]: one conversation seen from two of one's accounts (federation), and which copy shows.
//! - [`summary`]: the account's summary (stage 4a): the Dock's and the top bar's count, the menu bar item's badge.
//! - [`views`]: the list's view (the filter, the order, the search, the selected row), its rows and their diffs.
//! - [`feed`]: a view delivered as a wake, then a take of what changed.
//!
//! The store is pure, like the rest of the core's rules: functions take the state and an input (a server answer, an
//! intent, an event) and return what changed; the account's driver does the requests. A server answer, a list, a
//! timeline or a notification never causes a write: only intents do (ARCHITECTURE.md, "The store").

pub mod account_list;
pub mod app;
pub mod calls;
pub mod clock;
pub mod disk;
pub mod feed;
pub mod identities;
pub mod in_call;
pub mod intents;
#[cfg(test)]
mod interleaving;
pub mod keys;
pub mod notifications;
pub mod open;
pub mod pairs;
pub mod participants;
pub mod pending;
pub mod read;
pub mod refresh;
pub mod summary;
pub mod threads;
pub mod views;

pub use clock::Clock;
pub use disk::{Disk, MemoryDisk};
pub use intents::{Action, Gesture, Intent, IntentId, IntentOutcome, IntentState, MessageChange, NewMessage, Origin};
pub use keys::{AccountKey, ConversationKey, MessageKey, RingKey, ThreadKey};
pub use pending::{Field, Pending};
