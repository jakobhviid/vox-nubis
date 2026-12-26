//! Sounds (SPEC.md, "Sounds"): a new message's, and the ring of an incoming call, from the desktop's sound theme
//! (`vox_linux::sounds`), played through the app's own GStreamer (`vox_linux::playback::Sound`), whose state changes
//! happen off the main thread, so a sound device that does not answer cannot stop the window. A ring repeats until
//! the call is answered here, ends, is answered or declined elsewhere, is dismissed, or rings out, as the core's
//! account driver says (`vox_core::ringing`). A call rings silently where its sound is off, so that it ends the same
//! way.
//!
//! **The ringtone** is the person's choice (Preferences, Ringtone; `vox_core::ringtones`): the sound theme's ring by
//! default, one of Vox Nubis's own tones, or the sound file they imported. One that is gone rings with the sound
//! theme's, and one GStreamer cannot play switches to it as it fails, so a call never rings silently by accident.

use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use vox_core::ringtones::Ringtone;
use vox_core::settings_rows::Platform;
use vox_linux::playback::{Playback, Sound};
use vox_linux::store::Store;

thread_local! {
    /// The calls ringing, by conversation.
    static RINGS: RefCell<HashMap<String, Ring>> = RefCell::new(HashMap::new());
}

/// The sound theme the desktop chose, where GNOME's settings say.
fn theme() -> Option<String> {
    const SCHEMA: &str = "org.gnome.desktop.sound";
    gtk::gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    Some(gtk::gio::Settings::new(SCHEMA).string("theme-name").to_string()).filter(|theme| !theme.is_empty())
}

fn sound_file(name: &str) -> Option<PathBuf> {
    vox_linux::sounds::find(name, theme().as_deref())
}

/// The file a ringtone plays from, where it is there: the sound theme's ring, an own tone (written to the cache from
/// the program), or the imported file. The system's tones are the Mac's: none here.
pub fn ringtone_file(tone: &Ringtone, store: &Store) -> Option<PathBuf> {
    match tone {
        Ringtone::Default | Ringtone::SoundTheme => sound_file(vox_linux::sounds::INCOMING_CALL),
        Ringtone::Own(own) => vox_linux::sounds::own_tone(*own, &store.cache_folder("ringtones")),
        Ringtone::Imported => vox_core::ringtones::imported(&store.data_folder()),
        Ringtone::System(_) => None,
    }
}

/// The file the chosen ringtone (its settings key) rings with, or the sound theme's where it is gone; logged.
fn ring_file(key: &str, store: &Store) -> Option<PathBuf> {
    let resolved = vox_core::ringtones::resolve(&Ringtone::parse(key), Platform::Linux, |tone| ringtone_file(tone, store).is_some());
    if resolved.fell_back {
        log::warn!("the ring: the ringtone {key:?} is not there, ringing with the sound theme's");
    }
    ringtone_file(&resolved.tone, store)
}

/// The new message sound, once.
pub fn play_message() {
    let Some(path) = sound_file(vox_linux::sounds::MESSAGE) else { return };
    if let Err(error) = Sound::once(&path, None) {
        log::warn!("the message sound: {error}");
    }
}

/// A call ringing: its sound, if it plays (dropped, it stops), and what waits for it to stop (the window's incoming
/// call dialog).
struct Ring {
    sound: Option<Sound>,
    stopped: Vec<Box<dyn FnOnce()>>,
}

/// Rings for the call in a conversation until it is stopped ([`stop_ringing`]). Whether it rings is the store's
/// (`vox_core::store::calls`); these are the rings the window drew from its takes, so they start and stop with them. `audible`: the sound plays (the person's choice and status allow it); a
/// silent ring still ends as a sounding one does, so whatever shows the call goes when it should. It rings with the
/// chosen ringtone (`store`'s settings), the sound theme's in its place where that will not play.
///
/// `waiting`: this client is in another call, so the call rings softly, as call waiting: the message sound once
/// rather than the ringtone over the call.
pub fn ring(token: &str, audible: bool, waiting: bool, store: &Store) {
    if RINGS.with(|rings| rings.borrow().contains_key(token)) {
        return;
    }
    if waiting {
        if audible {
            play_message();
        }
        RINGS.with(|rings| rings.borrow_mut().insert(token.to_string(), Ring { sound: None, stopped: Vec::new() }));
        return;
    }
    let path = audible.then(|| ring_file(&store.settings().ringtone, store)).flatten();
    let theme = sound_file(vox_linux::sounds::INCOMING_CALL);
    if let Some(path) = &path {
        log::info!("the ring: {}", path.display());
    }
    let sound = path.and_then(|path| Sound::looping_or(&path, theme.as_deref(), None).map_err(|error| log::warn!("the ring: {error}")).ok());
    RINGS.with(|rings| rings.borrow_mut().insert(token.to_string(), Ring { sound, stopped: Vec::new() }));
}

/// Whether a conversation's call is ringing, aloud or not.
pub fn is_ringing(token: &str) -> bool {
    RINGS.with(|rings| rings.borrow().contains_key(token))
}

/// The conversations whose calls are ringing.
pub fn ringing() -> Vec<String> {
    RINGS.with(|rings| rings.borrow().keys().cloned().collect())
}

/// Runs `done` once the conversation's call stops ringing (however it stops). False, and `done` dropped, when it
/// is not ringing.
pub fn when_stopped(token: &str, done: impl FnOnce() + 'static) -> bool {
    RINGS.with(|rings| match rings.borrow_mut().get_mut(token) {
        Some(ring) => {
            ring.stopped.push(Box::new(done));
            true
        }
        None => false,
    })
}

/// Stops the ring of a conversation's call; whether it rang. Its sound stops on its own thread: nothing here waits.
pub fn stop_ringing(token: &str) -> bool {
    let ring = RINGS.with(|rings| rings.borrow_mut().remove(token));
    let Some(ring) = ring else { return false };
    drop(ring.sound);
    for done in ring.stopped {
        done();
    }
    true
}

/// A ringtone played once from Preferences (its Play button), until it ends or is stopped (dropped).
pub struct Preview(Playback);

impl Preview {
    /// Plays the ringtone's file once; `None` where it is not there or cannot be opened.
    pub fn start(tone: &Ringtone, store: &Store) -> Option<Self> {
        let path = ringtone_file(tone, store)?;
        let playback = Playback::open(&path, std::env::var("VOX_NUBIS_SPEAKER").ok().as_deref()).map_err(|error| log::warn!("the ringtone's preview: {error}")).ok()?;
        playback.play().ok()?;
        log::info!("the ringtone's preview: {}", path.display());
        Some(Self(playback))
    }

    /// Whether it played to its end (or stopped on an error): then the Play button shows again.
    pub fn ended(&self) -> bool {
        let progress = self.0.progress();
        if let Some(error) = &progress.error {
            log::warn!("the ringtone's preview: {error}");
        }
        progress.ended
    }
}
