//! The store: one state for each account, which both apps draw from (docs/store.md; ARCHITECTURE.md, "The store").
//! Built in stages; this is stage 0's groundwork, with nothing a person sees changed:
//!
//! - [`keys`]: what entities are known by, every key carrying its account.
//! - [`clock`]: the account's request clock, which tells two answers about one thing apart.
//! - [`pending`]: a field changed here over the server's value, and when a fetch ends it.
//! - [`intents`]: every change as a typed intent, with who asked for it.
//! - [`disk`]: where the store keeps what it keeps, behind a trait.
//! - [`account_list`]: the conversation list with what was done here and not in a list yet, on the clock.
//!
//! The store is pure, like the rest of the core's rules: functions take the state and an input (a server answer, an
//! intent, an event) and return what changed; the account's driver does the requests. A server answer, a list, a
//! timeline or a notification never causes a write: only intents do (ARCHITECTURE.md, "The store").

pub mod account_list;
pub mod clock;
pub mod disk;
pub mod intents;
pub mod keys;
pub mod pending;

pub use clock::Clock;
pub use disk::{Disk, MemoryDisk};
pub use intents::{Action, Gesture, Intent, IntentId, IntentState, Origin};
pub use keys::{AccountKey, ConversationKey, MessageKey, RingKey, ThreadKey};
pub use pending::{Field, Pending};
