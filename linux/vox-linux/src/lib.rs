//! Vox Nubis on Linux, without a toolkit (ARCHITECTURE.md, "Linux"): where the credential is kept (the keyring, or a
//! file for sessions without one), and the files the app keeps (the account, drafts, the outbox, settings), under the
//! XDG folders; and the call's microphone, speakers and camera through GStreamer (`media`); the desktop's sounds by name (`sounds`); starting at login (`autostart`). The window (`vox-nubis`) is GTK over this; nothing here loads a toolkit.

pub mod autostart;
pub mod encoder;
pub mod keyring;
pub mod media;
pub mod probe;
pub mod sounds;
pub mod store;
pub mod video;
