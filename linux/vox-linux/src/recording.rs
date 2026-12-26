//! A voice message recorded from the microphone through GStreamer (ARCHITECTURE.md, "Voice messages"): the
//! microphone chosen for calls (or the system's default), with GStreamer's `level` reporting how loud it is for the
//! meter, encoded into a file of a type Talk takes as a voice message (`vox_core::voice_recording::FileType`). The same
//! framework and devices as a call's, so nothing new is asked in a Flatpak (the sound server's socket, as for calls).
//!
//! - **MP3, mono, 44.1 kHz, 64 kbit/s constant** (`lamemp3enc`, in GStreamer's good plugins), named `.mp3`: about
//!   480 KB a minute, 4.8 MB at the longest. `xingmux` puts a Xing header first, with the frames' count and a table
//!   for seeking: GStreamer reads a bare MP3's length only as it plays, so without it Vox Nubis's own players would
//!   show none. A constant rate keeps the size known ahead, and a player that ignores the header (or reckons a length
//!   from the bitrate) still shows and seeks right; a voice at 64 kbit/s gains little from a variable one.
//! - **WAV, 16-bit PCM, mono, 24 kHz** (`wavenc`, 2.9 MB a minute), where GStreamer lacks `lamemp3enc` or `xingmux`:
//!   [`file_type`] asks GStreamer once and logs why. A WAV is a voice message in every Talk client too, so the person is
//!   not told; only the upload is larger.
//!
//! **Closing the file:** `wavenc` writes the header's sizes when the stream ends, and `lamemp3enc` its last frame, so
//! [`Recording::finish`] sends the end of stream and waits for it to reach the file, on a thread of its own (it can
//! block, as any state change can, `crate::playback`), before the pipeline goes to `Null`. A recording dropped without
//! finishing is stopped the same way, without the wait, and its file is the caller's to delete.

use crate::media::{error_text, init, pipeline, pipeline_with, DeviceKind, MediaError};
use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::Path;
use std::sync::OnceLock;
use std::time::Duration;
use vox_core::voice_recording::{FileType, TICK};

/// GStreamer's MP3 encoder (LAME) and the muxer that writes its Xing header, both in the good plugins.
const MP3_ENCODER: &str = "lamemp3enc";
const MP3_HEADER: &str = "xingmux";
/// The MP3's samples a second, and its bits a second.
const MP3_RATE: u32 = 44_100;
const MP3_KBITS: u32 = 64;
/// The WAV's samples a second, 16 bits each, one channel: a voice whole (to 12 kHz).
const WAV_RATE: u32 = 24_000;
/// The bytes before the samples in the file `wavenc` writes: RIFF's and the format's headers.
const WAV_HEADER: u64 = 44;

/// How long the end of the stream may take to reach the file.
const CLOSING: Duration = Duration::from_secs(3);

/// What this system records into: an MP3 where GStreamer has `lamemp3enc` and `xingmux`, else a WAV. Asked of
/// GStreamer once; a missing one is logged then, with why.
pub fn file_type() -> FileType {
    static PROBED: OnceLock<FileType> = OnceLock::new();
    *PROBED.get_or_init(|| {
        let missing: Vec<&str> = [MP3_ENCODER, MP3_HEADER].into_iter().filter(|name| init().is_err() || gst::ElementFactory::find(name).is_none()).collect();
        let file_type = file_type_with(missing.is_empty());
        if file_type == FileType::Wav {
            log::warn!("voice messages: GStreamer has no {} (its good plugins), so they record as WAV, six times the size", missing.join(" or "));
        }
        file_type
    })
}

/// The file type, with the MP3 encoder and its muxer `found` or not.
fn file_type_with(found: bool) -> FileType {
    if found {
        FileType::Mp3
    } else {
        FileType::Wav
    }
}

/// The pipeline after the source, for `file_type`.
fn encoding(file_type: FileType) -> String {
    let interval = TICK.as_nanos() as u64;
    let level = format!("level name=level interval={interval} post-messages=true");
    match file_type {
        FileType::Mp3 => format!("audioconvert ! audioresample ! audio/x-raw,format=S16LE,rate={MP3_RATE},channels=1 ! {level} ! {MP3_ENCODER} target=bitrate bitrate={MP3_KBITS} cbr=true ! {MP3_HEADER} ! filesink name=file sync=false"),
        FileType::Wav => format!("audioconvert ! audioresample ! audio/x-raw,format=S16LE,rate={WAV_RATE},channels=1 ! {level} ! wavenc ! filesink name=file sync=false"),
    }
}

/// A recording running into its file.
pub struct Recording {
    pipeline: Option<gst::Pipeline>,
    file_type: FileType,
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
    /// Starts recording into `path` (created, or replaced) as `file_type` ([`file_type`]). `source` stands in for the
    /// microphone (a GStreamer description: `VOX_NUBIS_MICROPHONE`, `audiotestsrc` in tests); `device` is the
    /// microphone chosen by name, else the system's default.
    pub fn start(path: &Path, file_type: FileType, source: Option<&str>, device: Option<&str>) -> Result<Self, MediaError> {
        let rest = encoding(file_type);
        let pipeline = match source {
            Some(source) => pipeline(&format!("{source} ! {rest}"))?,
            None => pipeline_with(DeviceKind::Microphone, device, "autoaudiosrc", &rest, true)?,
        };
        let file = pipeline.by_name("file").ok_or_else(|| MediaError::GStreamer("no file sink".into()))?;
        file.set_property("location", path.to_string_lossy().as_ref());
        let recording = Recording { pipeline: Some(pipeline.clone()), file_type };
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
        let file_type = self.file_type;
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
            done(closed.and_then(|()| length_of(&path, file_type)));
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

/// How long the recording at `path` plays: an MP3 by its Xing header's count of frames (else its size), a WAV by its
/// size.
fn length_of(path: &Path, file_type: FileType) -> Result<Duration, String> {
    let bytes = std::fs::read(path).map_err(|error| error.to_string())?;
    let size = bytes.len() as u64;
    Ok(match file_type {
        FileType::Mp3 => match xing_frames(&bytes) {
            Some(frames) => Duration::from_millis(u64::from(frames) * MP3_FRAME_SAMPLES * 1000 / u64::from(MP3_RATE)),
            None => Duration::from_millis(size * 8 / u64::from(MP3_KBITS)),
        },
        FileType::Wav => Duration::from_millis(size.saturating_sub(WAV_HEADER) * 1000 / (u64::from(WAV_RATE) * 2)),
    })
}

/// An MPEG-1 Layer III frame's samples.
const MP3_FRAME_SAMPLES: u64 = 1152;

/// The count of frames in an MP3's Xing (or Info) header, where its first frame has one with the count.
fn xing_frames(bytes: &[u8]) -> Option<u32> {
    let start = bytes[..bytes.len().min(64)].windows(4).position(|window| window == b"Xing" || window == b"Info")?;
    let field = |at: usize| bytes.get(at..at + 4).map(|word| u32::from_be_bytes(word.try_into().unwrap_or_default()));
    let flags = field(start + 4)?;
    (flags & 1 == 1).then(|| field(start + 8)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Records a half-scale 440 Hz tone as `file_type` for about four seconds, checking its level, and answers the
    /// file's bytes and the length counted.
    fn record_a_tone(file_type: FileType, name: &str) -> (Vec<u8>, Duration, Duration) {
        let _settle = crate::teardown::SettleAtEnd;
        let folder = std::env::temp_dir().join(format!("vox-recording-test-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        let recording = Recording::start(&path, file_type, Some("audiotestsrc is-live=true freq=440 volume=0.5"), None).unwrap();
        let mut level = None;
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(200));
            let heard = recording.heard();
            assert_eq!(heard.trouble, None);
            level = level.or(heard.level);
            if level.is_some() && std::time::Instant::now() + Duration::from_secs(1) > deadline {
                break;
            }
        }
        // A sine at half scale peaks near -6 dBFS.
        let level = level.expect("a level came");
        assert!((-8.0..=-4.0).contains(&level), "{level}");
        let (sender, receiver) = std::sync::mpsc::channel();
        recording.finish(&path, move |result| sender.send(result).unwrap());
        let length = receiver.recv_timeout(Duration::from_secs(10)).unwrap().unwrap();
        assert!(length >= Duration::from_millis(3500), "{length:?}");
        let bytes = std::fs::read(&path).unwrap();
        // It plays back.
        let played = crate::playback::Playback::duration_of(&path).expect("it plays");
        std::fs::remove_dir_all(&folder).unwrap();
        (bytes, length, played)
    }

    #[test]
    fn records_a_test_tone_into_an_mp3_of_64_kbits_with_its_level() {
        assert_eq!(file_type(), FileType::Mp3, "GStreamer's good plugins have lamemp3enc");
        let (bytes, length, played) = record_a_tone(FileType::Mp3, "Voice message.mp3");
        // A Xing header's frame first, then MPEG-1 Layer III frames of 64 kbit/s, 44.1 kHz, mono.
        assert_eq!(&bytes[0..2], &[0xFF, 0xFB], "an MPEG-1 Layer III frame first");
        let frames = xing_frames(&bytes).expect("a Xing header with the frames' count");
        let first = bytes.windows(4).skip(4).position(|window| window[..2] == [0xFF, 0xFB] && window[2] >> 4 == 5).expect("a 64 kbit/s frame") + 4;
        assert_eq!((bytes[first + 2] >> 2) & 3, 0, "44.1 kHz");
        assert_eq!(bytes[first + 3] >> 6, 3, "mono");
        // About 8000 bytes a second, its length from the header as GStreamer reads it, before it plays.
        assert_eq!(length.as_millis() as u64, u64::from(frames) * 1152 * 1000 / 44_100);
        assert!((length.as_millis() as i64 - bytes.len() as i64 / 8).abs() < 60, "{length:?} {}", bytes.len());
        assert!(played.abs_diff(length) < Duration::from_millis(30), "{played:?} {length:?}");
    }

    #[test]
    fn records_a_test_tone_into_a_closed_wav_where_there_is_no_mp3_encoder() {
        assert_eq!(file_type_with(false), FileType::Wav);
        assert_eq!(file_type_with(true), FileType::Mp3);
        let (bytes, length, played) = record_a_tone(FileType::Wav, "Voice message.wav");
        assert_eq!(&bytes[0..4], b"RIFF");
        assert_eq!(&bytes[8..12], b"WAVE");
        // The header's sizes were written as the stream ended.
        assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize, bytes.len() - 8);
        assert_eq!(u32::from_le_bytes(bytes[24..28].try_into().unwrap()), WAV_RATE);
        assert_eq!(u16::from_le_bytes(bytes[22..24].try_into().unwrap()), 1);
        assert!(played.abs_diff(length) < Duration::from_millis(100), "{played:?} {length:?}");
    }
}
