//! Vox Nubis's portable core. No GTK, D-Bus or OS-specific code here (AGENTS.md, "Hard rules"): platform specifics
//! come in through traits, and each platform's app is a thin layer over this.

pub use talk_api;

pub mod product;
