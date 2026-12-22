//! Sounds (SPEC.md, "Sounds"): a new message's, and the ring of an incoming call, from the desktop's sound theme
//! (`vox_linux::sounds`), played through GTK's media files. A ring repeats until the call is answered here, ends,
//! is answered or declined elsewhere (`Client::ringing`, asked every few seconds), is dismissed, or rings out. A call
//! rings silently where its sound is off, so that it ends the same way.

use crate::tasks;
use gtk::glib;
use gtk::prelude::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use vox_core::sounds::{RING_CHECK_SECONDS, RING_SECONDS};
use vox_core::talk_api::ringing::Ringing;
use vox_core::talk_api::Client;

thread_local! {
    /// Sounds still playing: a media file stops when it is dropped.
    static PLAYING: RefCell<Vec<gtk::MediaFile>> = const { RefCell::new(Vec::new()) };
    /// The calls ringing, by conversation.
    static RINGS: RefCell<HashMap<String, Ring>> = RefCell::new(HashMap::new());
}

/// The sound theme the desktop chose, where GNOME's settings say.
fn theme() -> Option<String> {
    const SCHEMA: &str = "org.gnome.desktop.sound";
    gtk::gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    Some(gtk::gio::Settings::new(SCHEMA).string("theme-name").to_string()).filter(|theme| !theme.is_empty())
}

fn media(name: &str) -> Option<gtk::MediaFile> {
    let path = vox_linux::sounds::find(name, theme().as_deref())?;
    Some(gtk::MediaFile::for_filename(path))
}

/// The new message sound, once.
pub fn play_message() {
    let Some(sound) = media(vox_linux::sounds::MESSAGE) else { return };
    sound.connect_ended_notify(|sound| {
        if sound.is_ended() {
            let sound = sound.clone();
            PLAYING.with(|playing| playing.borrow_mut().retain(|kept| *kept != sound));
        }
    });
    sound.play();
    PLAYING.with(|playing| playing.borrow_mut().push(sound));
}

/// A call ringing: its sound, if it plays, and what waits for it to stop (the window's incoming call dialog).
struct Ring {
    sound: Option<gtk::MediaFile>,
    stopped: Vec<Box<dyn FnOnce()>>,
}

/// Rings for the call in a conversation until it should stop; `client` asks the server whether it still should,
/// where it has `call-notification-state-api`. `missed` is called when the server says the call was missed.
/// `audible`: the sound plays (the person's choice and status allow it); a silent ring still ends as a sounding one
/// does, so whatever shows the call goes when it should.
pub fn ring(token: &str, client: Option<Client>, audible: bool, missed: impl Fn() + 'static) {
    if RINGS.with(|rings| rings.borrow().contains_key(token)) {
        return;
    }
    let sound = audible.then(|| media(vox_linux::sounds::INCOMING_CALL)).flatten();
    if let Some(sound) = &sound {
        sound.set_loop(true);
        sound.play();
    }
    RINGS.with(|rings| rings.borrow_mut().insert(token.to_string(), Ring { sound, stopped: Vec::new() }));
    let token = token.to_string();
    let started = Instant::now();
    let missed = std::rc::Rc::new(missed);
    glib::timeout_add_seconds_local(RING_CHECK_SECONDS as u32, move || {
        if !is_ringing(&token) {
            return glib::ControlFlow::Break;
        }
        if started.elapsed() >= Duration::from_secs(RING_SECONDS) {
            let _ = stop_ringing(&token);
            return glib::ControlFlow::Break;
        }
        if let Some(client) = client.clone() {
            let (asked, missed) = (token.clone(), missed.clone());
            let question = asked.clone();
            tasks::run(async move { client.ringing(&question).await }, move |answer| match answer {
                Ok(Ringing::Ring) | Err(_) => {}
                Ok(Ringing::Missed) => {
                    if stop_ringing(&asked) {
                        missed();
                    }
                }
                Ok(Ringing::Stop) => {
                    let _ = stop_ringing(&asked);
                }
            });
        }
        glib::ControlFlow::Continue
    });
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

/// Stops the ring of a conversation's call; whether it rang.
pub fn stop_ringing(token: &str) -> bool {
    let ring = RINGS.with(|rings| rings.borrow_mut().remove(token));
    let Some(ring) = ring else { return false };
    if let Some(sound) = &ring.sound {
        sound.pause();
    }
    for done in ring.stopped {
        done();
    }
    true
}
