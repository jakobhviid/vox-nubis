//! Sounds (SPEC.md, "Sounds"): a new message's, and the ring of an incoming call, from the desktop's sound theme
//! (`vox_linux::sounds`), played through GTK's media files. A ring repeats until the call is answered here, ends,
//! is answered or declined elsewhere (`Client::ringing`, asked every few seconds), or rings out.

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
    static RINGS: RefCell<HashMap<String, gtk::MediaFile>> = RefCell::new(HashMap::new());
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

/// Rings for the call in a conversation until it should stop; `client` asks the server whether it still should,
/// where it has `call-notification-state-api`. `missed` is called when the server says the call was missed.
pub fn ring(token: &str, client: Option<Client>, missed: impl Fn() + 'static) {
    if RINGS.with(|rings| rings.borrow().contains_key(token)) {
        return;
    }
    let Some(sound) = media(vox_linux::sounds::INCOMING_CALL) else { return };
    sound.set_loop(true);
    sound.play();
    RINGS.with(|rings| rings.borrow_mut().insert(token.to_string(), sound));
    let token = token.to_string();
    let started = Instant::now();
    let missed = std::rc::Rc::new(missed);
    glib::timeout_add_seconds_local(RING_CHECK_SECONDS as u32, move || {
        if !RINGS.with(|rings| rings.borrow().contains_key(&token)) {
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

/// Stops the ring of a conversation's call; whether it rang.
pub fn stop_ringing(token: &str) -> bool {
    let sound = RINGS.with(|rings| rings.borrow_mut().remove(token));
    if let Some(sound) = &sound {
        sound.pause();
    }
    sound.is_some()
}
