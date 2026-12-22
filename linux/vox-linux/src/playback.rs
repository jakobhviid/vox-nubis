//! A recording played on the speakers: a voice message in the timeline, through GStreamer's `playbin` (any format
//! the system's GStreamer plays: Talk's voice messages are WAV or MP3). The speakers are the system's default, or
//! `sink` in their place (`VOX_NUBIS_SPEAKER` in the lab), as for a call.
//!
//! Nothing here runs on its own: the app asks where it is ([`Playback::progress`]) while it shows a playing one.

use crate::media::{init, MediaError};
use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::Path;
use std::time::Duration;

fn gst_error(error: impl std::fmt::Display) -> MediaError {
    MediaError::GStreamer(error.to_string())
}

/// Where a playback is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    pub position: Duration,
    /// `None` until GStreamer knows it.
    pub duration: Option<Duration>,
    /// It played to its end (or stopped on an error), and is back at the start, paused.
    pub ended: bool,
}

/// One recording, ready to play from the start, paused.
pub struct Playback {
    playbin: gst::Element,
}

impl Playback {
    /// Opens the file at `path`, paused at its start. `sink` replaces the system's speakers (a GStreamer description).
    pub fn open(path: &Path, sink: Option<&str>) -> Result<Self, MediaError> {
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
        playbin.set_state(gst::State::Paused).map_err(gst_error)?;
        Ok(Self { playbin })
    }

    /// How long the recording at `path` is, without playing it (it blocks while GStreamer reads its start: call it
    /// off the main thread).
    pub fn duration_of(path: &Path) -> Option<Duration> {
        let playback = Self::open(path, Some("fakesink")).ok()?;
        let _ = playback.playbin.state(gst::ClockTime::from_seconds(5));
        playback.playbin.query_duration::<gst::ClockTime>().map(|time| Duration::from_nanos(time.nseconds()))
    }

    pub fn play(&self) -> Result<(), MediaError> {
        self.playbin.set_state(gst::State::Playing).map(|_| ()).map_err(gst_error)
    }

    pub fn pause(&self) -> Result<(), MediaError> {
        self.playbin.set_state(gst::State::Paused).map(|_| ()).map_err(gst_error)
    }

    /// Goes to `position` (a click on the progress bar), playing on if it was playing.
    pub fn seek(&self, position: Duration) -> Result<(), MediaError> {
        let to = gst::ClockTime::from_nseconds(u64::try_from(position.as_nanos()).unwrap_or(u64::MAX));
        self.playbin.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, to).map_err(gst_error)
    }

    /// Where it is, and whether it ended since last asked: then it is back at the start, paused, to play again.
    pub fn progress(&self) -> Progress {
        let mut ended = false;
        if let Some(bus) = self.playbin.bus() {
            while let Some(message) = bus.pop_filtered(&[gst::MessageType::Eos, gst::MessageType::Error]) {
                ended = true;
                if let gst::MessageView::Error(error) = message.view() {
                    eprintln!("voice message: {}", error.error());
                }
            }
        }
        if ended {
            let _ = self.playbin.set_state(gst::State::Paused);
            let _ = self.seek(Duration::ZERO);
        }
        let position = if ended { None } else { self.playbin.query_position::<gst::ClockTime>() };
        let duration = self.playbin.query_duration::<gst::ClockTime>();
        Progress {
            position: position.map_or(Duration::ZERO, |time| Duration::from_nanos(time.nseconds())),
            duration: duration.map(|time| Duration::from_nanos(time.nseconds())),
            ended,
        }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        let _ = self.playbin.set_state(gst::State::Null);
    }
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

    #[test]
    fn a_wav_plays_to_its_end_and_is_ready_again() {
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
}
