//! The store: one state for each account, which both apps draw from (docs/store.md; ARCHITECTURE.md, "The store").
//! Built in stages; stages 0 (the groundwork) and 1 (the conversation list and archive state) are in:
//!
//! - [`keys`]: what entities are known by, every key carrying its account.
//! - [`clock`]: the account's request clock, which tells two answers about one thing apart.
//! - [`pending`]: a field changed here over the server's value, and when a fetch ends it; per conversation, its
//!   attendee fields.
//! - [`intents`]: every change as a typed intent, with who asked for it, and the queue the driver runs them from.
//! - [`disk`]: where the store keeps what it keeps, behind a trait.
//! - [`account_list`]: the conversation list, each row worked out from the server's snapshot and what was done here
//!   and not in a list yet, on the clock.
//! - [`refresh`]: the conversations marked stale, fetched alone, and what in a timeline marks one.
//! - [`views`]: the list's view (the filter, the order, the search, the selected row), its rows and their diffs.
//! - [`feed`]: a view delivered as a wake, then a take of what changed.
//!
//! The store is pure, like the rest of the core's rules: functions take the state and an input (a server answer, an
//! intent, an event) and return what changed; the account's driver does the requests. A server answer, a list, a
//! timeline or a notification never causes a write: only intents do (ARCHITECTURE.md, "The store").

pub mod account_list;
pub mod clock;
pub mod disk;
pub mod feed;
pub mod intents;
pub mod keys;
pub mod pending;
pub mod refresh;
pub mod views;

pub use clock::Clock;
pub use disk::{Disk, MemoryDisk};
pub use intents::{Action, Gesture, Intent, IntentId, IntentState, Origin};
pub use keys::{AccountKey, ConversationKey, MessageKey, RingKey, ThreadKey};
pub use pending::{Field, Pending};
