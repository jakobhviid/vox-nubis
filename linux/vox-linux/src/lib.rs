//! Vox Nubis on Linux, without a toolkit (ARCHITECTURE.md, "Linux"): where the credential is kept (the keyring, or a
//! file for sessions without one), and the files the app keeps (the account, drafts, the outbox, settings), under the
//! XDG folders; and the call's microphone, speakers and camera through GStreamer (`media`); voice messages played (`playback`); videos and sound files played, streamed from the server (`player`); the desktop's sounds by name (`sounds`); starting at login and running in the background (`autostart`); the app's name to the desktop's portals (`portal`); the app icon chosen, in the launcher entry (`app_icon`); the top bar icon (`tray`), a call's global mute key (`shortcuts`) and the unread count on the launcher icon (`launcher`); pipelines stopped on threads of their own, waited for as the program ends (`teardown`). The window (`vox-nubis`) is GTK over this; nothing here loads a toolkit.

pub mod app_icon;
pub mod autostart;
pub mod encoder;
pub mod i18n;
pub mod keyring;
pub mod launcher;
pub mod media;
pub mod playback;
pub mod player;
pub mod portal;
pub mod probe;
pub mod recording;
pub mod shortcuts;
pub mod sounds;
pub mod store;
pub mod teardown;
pub mod tray;
pub mod video;
