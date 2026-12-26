//! A voice message recorded from the microphone through GStreamer (ARCHITECTURE.md, "Voice messages"): the
//! microphone chosen for calls (or the system's default), resampled into the core's format
//! (`vox_core::voice_recording`: WAV, 16-bit, mono, 24 kHz) and written by `wavenc` into a file, with GStreamer's
//! `level` reporting how loud it is for the meter. The same framework and devices as a call's, so nothing new is asked
//! in a Flatpak (the sound server's socket, as for calls).
//!
//! **Closing the file:** `wavenc` writes the header's sizes when the stream ends, so [`Recording::finish`] sends the
//! end of stream and waits for it to reach the file, on a thread of its own (it can block, as any state change can,
//! `crate::playback`), before the pipeline goes to `Null`. A recording dropped without finishing is stopped the same
//! way, without the wait, and its file is the caller's to delete.

use crate::media::{error_text, pipeline, pipeline_with, DeviceKind, MediaError};
use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::Path;
use std::time::Duration;
use vox_core::voice_recording::{BITS, CHANNELS, SAMPLE_RATE, TICK};


/// The bytes before the samples in the file `wavenc` writes: RIFF's and the format's headers.
const WAV_HEADER: u64 = 44;

/// How long the end of the stream may take to reach the file.
const CLOSING: Duration = Duration::from_secs(3);

/// A recording running into its file.
pub struct Recording {
    pipeline: Option<gst::Pipeline>,
}

/// What a recording told since it was last asked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Heard {
    /// The loudest peak, in dBFS, where a level came.
    pub level: Option<f32>,
    /// It stopped: the microphone went away, or could not be read.
    pub trouble: Option<String>,
}

impl Recording {
    /// Starts recording into `path` (created, or replaced). `source` stands in for the microphone (a GStreamer
    /// description: `VOX_NUBIS_MICROPHONE`, `audiotestsrc` in tests); `device` is the microphone chosen by name,
    /// else the system's default.
    pub fn start(path: &Path, source: Option<&str>, device: Option<&str>) -> Result<Self, MediaError> {
        let interval = TICK.as_nanos() as u64;
        let rest = format!(
            "audioconvert ! audioresample ! audio/x-raw,format=S{BITS}LE,rate={SAMPLE_RATE},channels={CHANNELS} ! level name=level interval={interval} post-messages=true ! wavenc ! filesink name=file sync=false"
        );
        let pipeline = match source {
            Some(source) => pipeline(&format!("{source} ! {rest}"))?,
            None => pipeline_with(DeviceKind::Microphone, device, "autoaudiosrc", &rest, true)?,
        };
        let file = pipeline.by_name("file").ok_or_else(|| MediaError::GStreamer("no file sink".into()))?;
        file.set_property("location", path.to_string_lossy().as_ref());
        let recording = Recording { pipeline: Some(pipeline.clone()) };
        if let Err(error) = pipeline.set_state(gst::State::Playing) {
            let why = pipeline.bus().and_then(|bus| bus.pop_filtered(&[gst::MessageType::Error])).map(|message| error_text(&message));
            return Err(MediaError::GStreamer(why.unwrap_or_else(|| error.to_string())));
        }
        Ok(recording)
    }

    /// The level and any trouble since last asked, from the pipeline's messages, without waiting.
    pub fn heard(&self) -> Heard {
        let mut heard = Heard::default();
        let Some(bus) = self.pipeline.as_ref().and_then(|pipeline| pipeline.bus()) else { return heard };
        while let Some(message) = bus.pop_filtered(&[gst::MessageType::Element, gst::MessageType::Error, gst::MessageType::Eos]) {
            match message.view() {
                gst::MessageView::Element(element) => {
                    if let Some(peak) = element.structure().filter(|structure| structure.name() == "level").and_then(loudest_peak) {
                        heard.level = Some(heard.level.map_or(peak, |level: f32| level.max(peak)));
                    }
                }
                gst::MessageView::Error(_) => heard.trouble = Some(error_text(&message)),
                gst::MessageView::Eos(_) => heard.trouble = Some("the microphone's stream ended".into()),
                _ => {}
            }
        }
        heard
    }

    /// Stops and closes the file, on a thread of its own; `done` is called there with the length recorded, or the
    /// reason it could not be closed.
    pub fn finish(mut self, path: &Path, done: impl FnOnce(Result<Duration, String>) + Send + 'static) {
        let Some(pipeline) = self.pipeline.take() else {
            done(Err("not recording".into()));
            return;
        };
        let path = path.to_path_buf();
        crate::teardown::spawn(move || {
            pipeline.send_event(gst::event::Eos::new());
            let closed = pipeline
                .bus()
                .and_then(|bus| bus.timed_pop_filtered(gst::ClockTime::from_nseconds(CLOSING.as_nanos() as u64), &[gst::MessageType::Eos, gst::MessageType::Error]))
                .map(|message| match message.view() {
                    gst::MessageView::Eos(_) => Ok(()),
                    _ => Err(error_text(&message)),
                })
                .unwrap_or_else(|| Err("the file did not close in time".into()));
            let _ = pipeline.set_state(gst::State::Null);
            drop(pipeline);
            done(closed.and_then(|()| length_of(&path)));
        });
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        if let Some(pipeline) = self.pipeline.take() {
            crate::teardown::spawn(move || {
                let _ = pipeline.set_state(gst::State::Null);
            });
        }
    }
}

/// The loudest channel's peak in a `level` message, in dBFS.
fn loudest_peak(structure: &gst::StructureRef) -> Option<f32> {
    #[allow(deprecated)]
    let peaks = structure.get::<gst::glib::ValueArray>("peak").ok()?;
    peaks.iter().filter_map(|value| value.get::<f64>().ok()).map(|peak| peak as f32).reduce(f32::max)
}

/// How long the WAV at `path` plays, from its size.
fn length_of(path: &Path) -> Result<Duration, String> {
    let size = std::fs::metadata(path).map_err(|error| error.to_string())?.len();
    let per_second = u64::from(SAMPLE_RATE) * u64::from(CHANNELS) * u64::from(BITS) / 8;
    Ok(Duration::from_millis(size.saturating_sub(WAV_HEADER) * 1000 / per_second))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_a_test_tone_into_a_closed_wav_with_its_level() {
        let _settle = crate::teardown::SettleAtEnd;
        let folder = std::env::temp_dir().join(format!("vox-recording-test-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Voice message.wav");
        let recording = Recording::start(&path, Some("audiotestsrc is-live=true freq=440 volume=0.5"), None).unwrap();
        let mut level = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
            let heard = recording.heard();
            assert_eq!(heard.trouble, None);
            level = level.or(heard.level);
            if level.is_some() && std::time::Instant::now() + Duration::from_secs(3) > deadline {
                break;
            }
        }
        // A sine at half scale peaks near -6 dBFS.
        let level = level.expect("a level came");
        assert!((-8.0..=-4.0).contains(&level), "{level}");
        let (sender, receiver) = std::sync::mpsc::channel();
        recording.finish(&path, move |result| sender.send(result).unwrap());
        let length = receiver.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        assert!(length >= Duration::from_millis(1500), "{length:?}");
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        // The header's sizes were written as the stream ended.
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize, bytes.len() - 8);
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), SAMPLE_RATE);
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), CHANNELS);
        // It plays back, as long as it was counted.
        let played = crate::playback::Playback::duration_of(&path).expect("it plays");
        assert!(played.abs_diff(length) < Duration::from_millis(100), "{played:?} {length:?}");
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
