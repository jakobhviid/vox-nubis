//! Recordings and sounds played on the speakers, through GStreamer's `playbin` (any format the system's GStreamer
//! plays: Talk's voice messages are WAV, MP3, or AAC in MPEG-4 named `.mp3` from the Mac and Talk's mobile apps, which
//! takes `qtdemux` and an AAC decoder; the desktop's sounds Ogg). A voice message in the timeline is a
//! [`Playback`]; a new message's sound and a call's ring are a [`Sound`]. The speakers are the system's default, or
//! `sink` in their place (`VOX_NUBIS_SPEAKER` in the lab), as for a call.
//!
//! **No state change on the caller's thread.** Each pipeline has a thread of its own that makes its state changes and
//! seeks, and sets it to `Null` at the end: these can block (a sink waiting on a sound server that does not answer, as
//! PipeWire's `auto_null` once did), and the main thread must never wait on them. The caller only sends commands, and
//! reads where a playback is. The thread waits on its commands, so it costs nothing while idle, and ends with the
//! pipeline.
//!
//! Nothing here runs on its own: the app asks where a playback is ([`Playback::progress`]) while it shows one.

use crate::media::{init, MediaError};
use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::Path;
use std::sync::mpsc;
use std::time::Duration;

fn gst_error(error: impl std::fmt::Display) -> MediaError {
    MediaError::GStreamer(error.to_string())
}

/// What a pipeline's thread is told.
enum Command {
    State(gst::State),
    Seek(gst::ClockTime),
    /// Plays another file from its start in place of this one (a ring's fallback).
    Replace(String),
    /// The end: to `Null`, counted until it is there (`crate::teardown`), and the thread ends.
    Finish(crate::teardown::Stopping),
}

/// A `playbin` for the file at `path`, audio only. `sink` replaces the system's speakers (a GStreamer description).
fn playbin(path: &Path, sink: Option<&str>) -> Result<gst::Element, MediaError> {
    init()?;
    let uri = gst::glib::filename_to_uri(path, None).map_err(gst_error)?;
    let playbin = gst::ElementFactory::make("playbin").property("uri", uri.as_str()).build().map_err(gst_error)?;
    // Audio only: a file with a picture in it shows nothing.
    let video = gst::ElementFactory::make("fakesink").build().map_err(gst_error)?;
    playbin.set_property("video-sink", &video);
    if let Some(sink) = sink {
        let audio = gst::parse::bin_from_description(sink, true).map_err(gst_error)?;
        playbin.set_property("audio-sink", &audio);
    }
    Ok(playbin)
}

/// Starts the pipeline's own thread: it runs the commands in order until [`Command::Finish`] (or until nothing can
/// send any more), then sets the pipeline to `Null`. Nobody waits for it where it is dropped (the handle is for the
/// tests); the program waits for its stop as it ends (`crate::teardown`).
fn spawn(playbin: gst::Element) -> Result<(mpsc::Sender<Command>, std::thread::JoinHandle<()>), MediaError> {
    let (sender, receiver) = mpsc::channel();
    let thread = std::thread::Builder::new()
        .name("vox-playback".into())
        .spawn(move || {
            for command in receiver {
                match command {
                    Command::State(state) => {
                        if let Err(error) = playbin.set_state(state) {
                            log::warn!("playback: to {state:?}: {error}");
                        }
                    }
                    Command::Seek(to) => {
                        let _ = playbin.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, to);
                    }
                    Command::Replace(uri) => {
                        let _ = playbin.set_state(gst::State::Null);
                        playbin.set_property("uri", uri.as_str());
                        if let Err(error) = playbin.set_state(gst::State::Playing) {
                            log::warn!("playback: the fallback: {error}");
                        }
                    }
                    Command::Finish(stopping) => {
                        stop(&playbin);
                        // Its last reference too, before the stop counts as done (`crate::player` says why).
                        drop(playbin);
                        drop(stopping);
                        return;
                    }
                }
            }
            stop(&playbin);
        })
        .map_err(gst_error)?;
    Ok((sender, thread))
}

fn stop(playbin: &gst::Element) {
    let _ = playbin.set_state(gst::State::Null);
    if let Some(bus) = playbin.bus() {
        bus.unset_sync_handler();
    }
}

fn clock_time(duration: Duration) -> gst::ClockTime {
    gst::ClockTime::from_nseconds(u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX))
}

/// Where a playback is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub position: Duration,
    /// `None` until GStreamer knows it.
    pub duration: Option<Duration>,
    /// It played to its end (or stopped on an error), and is back at the start, paused.
    pub ended: bool,
    /// Why it stopped, when GStreamer could not play it (the recording cannot be read, or the speakers opened).
    pub error: Option<String>,
}

/// One recording, ready to play from the start, paused.
pub struct Playback {
    /// For reading where it is; its state changes are its thread's.
    playbin: gst::Element,
    commands: mpsc::Sender<Command>,
}

impl Playback {
    /// Opens the file at `path`, pausing at its start. `sink` replaces the system's speakers (a GStreamer description).
    pub fn open(path: &Path, sink: Option<&str>) -> Result<Self, MediaError> {
        let playbin = playbin(path, sink)?;
        let (commands, _) = spawn(playbin.clone())?;
        let playback = Self { playbin, commands };
        playback.send(Command::State(gst::State::Paused))?;
        Ok(playback)
    }

    /// How long the recording at `path` is, without playing it (it blocks while GStreamer reads its start, on the
    /// caller's thread: call it off the main thread).
    pub fn duration_of(path: &Path) -> Option<Duration> {
        let playbin = playbin(path, Some("fakesink")).ok()?;
        let duration = playbin.set_state(gst::State::Paused).ok().and_then(|_| {
            let _ = playbin.state(gst::ClockTime::from_seconds(5));
            playbin.query_duration::<gst::ClockTime>()
        });
        let _ = playbin.set_state(gst::State::Null);
        duration.map(|time| Duration::from_nanos(time.nseconds()))
    }

    /// How long the sound in the file at `path` plays, without playing it; `None` where it has no sound GStreamer can
    /// play (a picture, a text, a damaged file). It blocks, as [`Playback::duration_of`] does.
    pub fn sound_duration_of(path: &Path) -> Option<Duration> {
        let playbin = playbin(path, Some("fakesink")).ok()?;
        let duration = playbin.set_state(gst::State::Paused).ok().and_then(|_| {
            let (changed, _, _) = playbin.state(gst::ClockTime::from_seconds(5));
            changed.ok()?;
            (playbin.property::<i32>("n-audio") > 0).then(|| playbin.query_duration::<gst::ClockTime>()).flatten()
        });
        let _ = playbin.set_state(gst::State::Null);
        duration.map(|time| Duration::from_nanos(time.nseconds()))
    }

    fn send(&self, command: Command) -> Result<(), MediaError> {
        self.commands.send(command).map_err(|_| MediaError::GStreamer("the playback stopped".into()))
    }

    pub fn play(&self) -> Result<(), MediaError> {
        self.send(Command::State(gst::State::Playing))
    }

    pub fn pause(&self) -> Result<(), MediaError> {
        self.send(Command::State(gst::State::Paused))
    }

    /// Goes to `position` (a click on the progress bar), playing on if it was playing.
    pub fn seek(&self, position: Duration) -> Result<(), MediaError> {
        self.send(Command::Seek(clock_time(position)))
    }

    /// Where it is, and whether it ended since last asked: then it is back at the start, paused, to play again.
    pub fn progress(&self) -> Progress {
        let mut ended = false;
        let mut failed = None;
        if let Some(bus) = self.playbin.bus() {
            while let Some(message) = bus.pop_filtered(&[gst::MessageType::Eos, gst::MessageType::Error]) {
                ended = true;
                if let gst::MessageView::Error(error) = message.view() {
                    failed = Some(error.error().to_string());
                }
            }
        }
        if ended {
            let _ = self.pause();
            let _ = self.seek(Duration::ZERO);
        }
        let position = if ended { None } else { self.playbin.query_position::<gst::ClockTime>() };
        let duration = self.playbin.query_duration::<gst::ClockTime>();
        Progress {
            position: position.map_or(Duration::ZERO, |time| Duration::from_nanos(time.nseconds())),
            duration: duration.map(|time| Duration::from_nanos(time.nseconds())),
            ended,
            error: failed,
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.send(Command::Finish(crate::teardown::Stopping::new()));
    }
}

/// A sound playing over and over until it is dropped: a call's ring.
pub struct Sound {
    commands: mpsc::Sender<Command>,
}

impl Sound {
    /// Plays the file at `path` over and over, from now until the sound is dropped.
    pub fn looping(path: &Path, sink: Option<&str>) -> Result<Self, MediaError> {
        Ok(Self { commands: start(path, sink, true, None)?.0 })
    }

    /// Plays the file at `path` over and over, as [`Sound::looping`]; where GStreamer cannot play it (a damaged file),
    /// the file at `fallback` in its place, so a ring is never silent by accident.
    pub fn looping_or(path: &Path, fallback: Option<&Path>, sink: Option<&str>) -> Result<Self, MediaError> {
        let fallback = fallback.filter(|fallback| *fallback != path).map(|fallback| gst::glib::filename_to_uri(fallback, None).map_err(gst_error)).transpose()?;
        Ok(Self { commands: start(path, sink, true, fallback.map(String::from))?.0 })
    }

    /// Plays the file at `path` once (a new message's sound); its thread ends with it.
    pub fn once(path: &Path, sink: Option<&str>) -> Result<(), MediaError> {
        start(path, sink, false, None).map(|_| ())
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Finish(crate::teardown::Stopping::new()));
    }
}

/// Starts a sound: at its end it starts again (`looping`) or finishes, as it does on an error, unless a `fallback`
/// (a URI) is given: the first error plays that in its place. Its bus's messages are read as they are posted (nothing
/// polls it) and none is kept.
fn start(path: &Path, sink: Option<&str>, looping: bool, fallback: Option<String>) -> Result<(mpsc::Sender<Command>, std::thread::JoinHandle<()>), MediaError> {
    let playbin = playbin(path, sink)?;
    let bus = playbin.bus().ok_or_else(|| MediaError::GStreamer("no bus".into()))?;
    let (commands, thread) = spawn(playbin)?;
    let at_end = commands.clone();
    let fallback = std::sync::Mutex::new(fallback);
    // Between the switch to the fallback and its stream's start, the errors are the first file's still on their way
    // (one failure posts more than one): they are not the fallback's.
    let switching = std::sync::atomic::AtomicBool::new(false);
    bus.set_sync_handler(move |_, message| {
        use std::sync::atomic::Ordering;
        let command = match message.view() {
            gst::MessageView::Eos(_) if looping => Some(Command::Seek(gst::ClockTime::ZERO)),
            gst::MessageView::Eos(_) => Some(Command::Finish(crate::teardown::Stopping::new())),
            gst::MessageView::StreamStart(_) => {
                switching.store(false, Ordering::Relaxed);
                None
            }
            gst::MessageView::Error(_) if switching.load(Ordering::Relaxed) => None,
            gst::MessageView::Error(error) => {
                log::warn!("sound: {}", error.error());
                match fallback.lock().ok().and_then(|mut fallback| fallback.take()) {
                    Some(uri) => {
                        log::info!("sound: playing {uri} in its place");
                        switching.store(true, Ordering::Relaxed);
                        Some(Command::Replace(uri))
                    }
                    None => Some(Command::Finish(crate::teardown::Stopping::new())),
                }
            }
            _ => None,
        };
        if let Some(command) = command {
            let _ = at_end.send(command);
        }
        gst::BusSyncReply::Drop
    });
    commands.send(Command::State(gst::State::Playing)).map_err(|_| MediaError::GStreamer("the sound stopped".into()))?;
    Ok((commands, thread))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A second of silence as a WAV file, 8 kHz mono, 16 bits.
    fn silent_wav(path: &Path) {
        let samples = 8_000u32;
        let data = samples * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8_000u32.to_le_bytes());
        bytes.extend_from_slice(&16_000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data.to_le_bytes());
        bytes.resize(bytes.len() + data as usize, 0);
        std::fs::write(path, bytes).unwrap();
    }

    /// Waits up to `limit` for the thread to end; whether it did.
    fn ends_within(thread: &std::thread::JoinHandle<()>, limit: Duration) -> bool {
        let started = std::time::Instant::now();
        while !thread.is_finished() && started.elapsed() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
        thread.is_finished()
    }

    #[test]
    fn a_sound_plays_once_and_its_thread_ends() {
        let _settled = crate::teardown::SettleAtEnd;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("message.wav");
        silent_wav(&path);
        if init().is_err() {
            eprintln!("no GStreamer here: skipped");
            return;
        }
        let (_commands, thread) = start(&path, Some("fakesink sync=false"), false, None).unwrap();
        assert!(ends_within(&thread, Duration::from_secs(5)), "finished at its end");
    }

    #[test]
    fn a_ring_goes_on_past_its_end_until_dropped_and_dropping_waits_for_nothing() {
        let _settled = crate::teardown::SettleAtEnd;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("ring.wav");
        silent_wav(&path);
        if init().is_err() {
            eprintln!("no GStreamer here: skipped");
            return;
        }
        // In time: a second of silence takes a second, so three seconds pass its end twice.
        let (commands, thread) = start(&path, Some("fakesink sync=true"), true, None).unwrap();
        let sound = Sound { commands };
        std::thread::sleep(Duration::from_secs(3));
        assert!(!thread.is_finished(), "its end does not finish it");
        let dropped = std::time::Instant::now();
        drop(sound);
        assert!(dropped.elapsed() < Duration::from_millis(50), "the caller does not wait for the state change");
        assert!(ends_within(&thread, Duration::from_secs(5)), "it ends once dropped");
    }

    #[test]
    fn a_ring_that_will_not_play_plays_its_fallback_and_goes_on() {
        let _settled = crate::teardown::SettleAtEnd;
        let folder = tempfile::tempdir().unwrap();
        let (damaged, fallback) = (folder.path().join("damaged.ogg"), folder.path().join("theme.wav"));
        std::fs::write(&damaged, b"OggS but nothing more").unwrap();
        silent_wav(&fallback);
        if init().is_err() {
            eprintln!("no GStreamer here: skipped");
            return;
        }
        let uri = gst::glib::filename_to_uri(&fallback, None).unwrap().to_string();
        let (commands, thread) = start(&damaged, Some("fakesink sync=true"), true, Some(uri)).unwrap();
        std::thread::sleep(Duration::from_secs(2));
        assert!(!thread.is_finished(), "the error played the fallback rather than finishing");
        drop(Sound { commands });
        assert!(ends_within(&thread, Duration::from_secs(5)));

        // Without a fallback, the error finishes it.
        let (_commands, thread) = start(&damaged, Some("fakesink sync=true"), true, None).unwrap();
        assert!(ends_within(&thread, Duration::from_secs(5)), "finished on the error");
    }

    #[test]
    fn only_a_file_with_sound_has_a_sound_duration() {
        let folder = tempfile::tempdir().unwrap();
        let (wav, text) = (folder.path().join("tone.wav"), folder.path().join("notes.mp3"));
        silent_wav(&wav);
        std::fs::write(&text, "not a sound at all").unwrap();
        if init().is_err() {
            eprintln!("no GStreamer here: skipped");
            return;
        }
        assert_eq!(Playback::sound_duration_of(&wav).map(|duration| duration.as_millis()), Some(1_000));
        assert_eq!(Playback::sound_duration_of(&text), None);
        assert_eq!(Playback::sound_duration_of(&folder.path().join("missing.wav")), None);
    }

    #[test]
    fn a_wav_plays_to_its_end_and_is_ready_again() {
        let _settled = crate::teardown::SettleAtEnd;
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Voice message.wav");
        silent_wav(&path);
        let Ok(playback) = Playback::open(&path, Some("fakesink sync=false")) else {
            eprintln!("no GStreamer here: skipped");
            return;
        };
        let started = std::time::Instant::now();
        let mut duration = None;
        while duration.is_none() && started.elapsed() < Duration::from_secs(5) {
            duration = playback.progress().duration;
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(duration.map(|duration| duration.as_millis()), Some(1_000), "known once it is open");
        assert_eq!(Playback::duration_of(&path).map(|duration| duration.as_millis()), Some(1_000));
        playback.play().unwrap();
        let mut ended = false;
        while !ended && started.elapsed() < Duration::from_secs(10) {
            ended = playback.progress().ended;
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(ended, "played to its end");
        assert_eq!(playback.progress().position, Duration::ZERO, "back at the start");
    }

    #[test]
    fn an_aac_named_mp3_plays_where_gstreamer_has_an_aac_decoder() {
        // What the Mac and Talk's iOS and Android apps send as a voice message: AAC in an MPEG-4 container, named
        // .mp3, here a second of a tone.
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/aac-in-mpeg4.mp3");
        if init().is_err() {
            eprintln!("no GStreamer here: skipped");
            return;
        }
        let decoder = ["avdec_aac", "fdkaacdec", "faad"].into_iter().find(|name| gst::ElementFactory::find(name).is_some());
        let duration = Playback::sound_duration_of(&path);
        match decoder {
            Some(_) => assert!(duration.is_some_and(|duration| duration.abs_diff(Duration::from_secs(1)) < Duration::from_millis(100)), "{duration:?}"),
            // The voice message's toast then says it cannot play.
            None => assert_eq!(duration, None),
        }
    }
}
