//! A palette's engine (docs/palette.md, section 5): folding, matching and ranking a few thousand entries, and learning
//! what is picked. Generic: it knows nothing of the app that uses it, no toolkit and no OS, and holds no catalog (the
//! app translates its texts before they come in).
//!
//! - [`fold`]: case, accents, width and second spellings ("Aarhus" and "Århus") folded, with a map back for the
//!   highlight.
//! - [`entry`]: places, commands and settings ([`Entry`]), folded once into [`Candidate`]s.
//! - [`matcher`]: what typed text matches, in coarse tiers ([`Tier`]), with the letters to mark.
//! - [`rank`]: one flat list, learned picks first, then tiers, frecency and a stable order; late results appended
//!   below ([`Results`]).
//! - [`registry`]: commands with their "applies when" over the app's context, and the alias rules.
//! - [`store`]: what is learned, kept on the device in one file ([`FileStore`]).

// Highlights are lists of ranges, and a list of one range is what they often are.
#![allow(clippy::single_range_in_vec_init)]

pub mod entry;
pub mod fold;
pub mod matcher;
pub mod rank;
pub mod registry;
pub mod store;

pub use entry::{Candidate, Entry, EntryId, Kind};
pub use fold::{byte_ranges, fold, utf16_ranges, Folded};
pub use matcher::{Match, Pattern, Tier, Why};
pub use rank::{Hit, Query, Ranker, Results};
pub use registry::{Command, Registry};
pub use store::{FileStore, Store};
