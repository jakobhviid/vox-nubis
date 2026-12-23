//! Sent video on Linux (ARCHITECTURE.md, "Video efficiency", "Encoder ladder"): VP9, AV1 and H.264 encoded through
//! GStreamer, on the GPU where the probe (`probe`) found an encoder that works, as a call's encoders
//! ([`encoder_factory`]). VP8, and VP9 in software, are libvpx's, in `vox-call`.
//!
//! Each encoder is a small pipeline of its own: the camera's I420 frames in through an `appsrc`, converted to what
//! the encoder takes, encoded for calls (constant bit rate, no frames held back or reordered, a keyframe at least
//! every two seconds) and taken out of an `appsink`, one frame at a time, so a failure is known at once.
//!
//! `VOX_NUBIS_FAIL_HARDWARE_ENCODER=<seconds>` makes every hardware encoder fail that long after the first frame
//! one encoded, and no new one start: the fallbacks can be checked mid-call on a machine whose encoders work.

use crate::media::MediaError;
use crate::probe::{Codec, Direction, Probe};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::ffi::CString;
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use vox_call::codecs::{Rung, VideoCodec};
use vox_call::video::{EncodedFrame, EncoderFactory, EncoderSettings, I420Frame, VideoEncode, VideoError};

impl Codec {
    /// The same codec as `vox-call` names it.
    pub fn video_codec(self) -> VideoCodec {
        match self {
            Codec::Vp8 => VideoCodec::Vp8,
            Codec::Vp9 => VideoCodec::Vp9,
            Codec::Av1 => VideoCodec::Av1,
            Codec::H264 => VideoCodec::H264,
        }
    }

    pub fn from_video_codec(codec: VideoCodec) -> Self {
        match codec {
            VideoCodec::Vp8 => Codec::Vp8,
            VideoCodec::Vp9 => Codec::Vp9,
            VideoCodec::Av1 => Codec::Av1,
            VideoCodec::H264 => Codec::H264,
        }
    }
}

/// How long the first frame may take: it starts the encoder (the GPU's context, the software encoder's threads).
const FIRST_FRAME_WAIT: Duration = Duration::from_secs(3);
/// How long a later frame is waited for: an encoder for calls hands each frame over as it is done, in a few
/// milliseconds; one that keeps it a frame longer hands it over with the next.
const FRAME_WAIT: Duration = Duration::from_millis(40);
/// Frames in a row that gave nothing before the encoder counts as failed.
const SILENT_FRAMES: u32 = 30;
/// Encoders that cannot be asked for a keyframe while running, so are made anew for one: vavp9enc (GStreamer 1.28,
/// Intel's iHD driver) fails every frame from the eighth after a keyframe asked for mid-stream on, as its list of
/// reference frames fills and is not emptied.
const KEYFRAME_BY_RESTART: &[&str] = &["vavp9enc"];

/// A GStreamer encoder, as a call's encoder.
pub struct GstEncoder {
    codec: VideoCodec,
    element: String,
    hardware: bool,
    pipeline: gst::Pipeline,
    source: gst_app::AppSrc,
    sink: gst_app::AppSink,
    encoder: gst::Element,
    /// The bit rate's property, and how many of its units make a kbit/s, where it changes while running.
    live_bitrate: Option<(&'static str, u32)>,
    width: u32,
    height: u32,
    /// The bit rate now and the frame rate, for an encoder made anew in this one's place.
    kbps: u32,
    fps: u32,
    frames: u64,
    silent: u32,
    /// `VOX_NUBIS_FAIL_HARDWARE_ENCODER`, for an encoder of the factory's.
    fail_after: Option<Duration>,
}

impl Drop for GstEncoder {
    fn drop(&mut self) {
        // The end of the stream first, so the encoder lets go of what it holds; an encoder stuck on a frame would
        // hang the stop too, so then the pipeline is stopped on a thread of its own, and the call goes on.
        let ended = self.source.end_of_stream().is_ok()
            && self.pipeline.bus().and_then(|bus| bus.timed_pop_filtered(gst::ClockTime::from_seconds(1), &[gst::MessageType::Eos, gst::MessageType::Error])).is_some();
        if ended {
            let _ = self.pipeline.set_state(gst::State::Null);
        } else {
            let pipeline = self.pipeline.clone();
            crate::teardown::spawn(move || {
                let _ = pipeline.set_state(gst::State::Null);
            });
        }
    }
}

/// Sets a property from its text form where the element has it, as `gst-launch` does; an unknown property is left
/// out (elements differ between GStreamer versions), and a value it cannot take only warns.
fn set(element: &gst::Element, name: &str, value: &str) {
    if element.find_property(name).is_none() {
        return;
    }
    let (Ok(name), Ok(value)) = (CString::new(name), CString::new(value)) else { return };
    // SAFETY: a live object, and two NUL-terminated strings that outlive the call.
    unsafe { gst::ffi::gst_util_set_object_arg(element.as_ptr() as *mut gst::glib::gobject_ffi::GObject, name.as_ptr(), value.as_ptr()) }
}

/// The bit rate's property of an element, and how many of its units make a kbit/s.
fn bitrate_property(element: &str) -> (&'static str, u32) {
    match element {
        "openh264enc" | "rav1enc" => ("bitrate", 1000),
        "av1enc" | "vp9enc" => ("target-bitrate", if element == "vp9enc" { 1000 } else { 1 }),
        _ => ("bitrate", 1),
    }
}

/// Tunes an encoder for calls: constant bit rate at `kbps`, a keyframe at least every two seconds, nothing held
/// back for later frames (no B-frames, no lookahead, one reference), the fastest settings.
fn tune(encoder: &gst::Element, element: &str, kbps: u32, fps: u32) {
    let (bitrate, units) = bitrate_property(element);
    set(encoder, bitrate, &(kbps * units).to_string());
    let gop = (fps * 2).to_string();
    if element.starts_with("va") {
        // Intel's and AMD's through VA-API.
        for (name, value) in [("rate-control", "cbr"), ("key-int-max", gop.as_str()), ("target-usage", "7"), ("ref-frames", "1"), ("b-frames", "0"), ("hierarchical-level", "1"), ("cpb-size", &(kbps / 2).to_string())] {
            set(encoder, name, value);
        }
        // Golden frame groups of one: vavp9enc (GStreamer 1.28, Intel's iHD driver) fails every frame after a few
        // seconds with them on a live stream, and needs none to hand each frame over at once.
        if element != "vavp9enc" {
            set(encoder, "gf-group-size", "1");
        }
    } else if element.starts_with("nv") {
        // NVIDIA's (untested here: no NVIDIA card in the lab).
        for (name, value) in [("rc-mode", "cbr"), ("gop-size", gop.as_str()), ("bframes", "0"), ("b-frames", "0"), ("zerolatency", "true"), ("preset", "p1"), ("tune", "ultra-low-latency")] {
            set(encoder, name, value);
        }
    } else {
        match element {
            "openh264enc" => {
                for (name, value) in [("rate-control", "bitrate"), ("gop-size", gop.as_str()), ("complexity", "low"), ("usage-type", "camera"), ("enable-frame-skip", "false")] {
                    set(encoder, name, value);
                }
            }
            "rav1enc" => {
                for (name, value) in [("low-latency", "true"), ("speed-preset", "10"), ("max-key-frame-interval", gop.as_str())] {
                    set(encoder, name, value);
                }
            }
            "av1enc" => {
                for (name, value) in [("end-usage", "cbr"), ("usage-profile", "realtime"), ("cpu-used", "10"), ("lag-in-frames", "0"), ("keyframe-max-dist", gop.as_str()), ("row-mt", "true")] {
                    set(encoder, name, value);
                }
            }
            "vp9enc" => {
                for (name, value) in [("end-usage", "cbr"), ("deadline", "1"), ("cpu-used", "7"), ("lag-in-frames", "0"), ("keyframe-max-dist", gop.as_str()), ("row-mt", "true")] {
                    set(encoder, name, value);
                }
            }
            _ => {}
        }
    }
}

/// What comes out of the encoder, as the RTP payloaders take it: AV1 as OBUs with their sizes, a temporal unit at a
/// time; H.264 in Annex B, an access unit at a time, in constrained baseline (what every receiver decodes, and what
/// is offered).
fn encoded_caps(codec: VideoCodec) -> gst::Caps {
    match codec {
        VideoCodec::Vp8 => gst::Caps::builder("video/x-vp8").build(),
        VideoCodec::Vp9 => gst::Caps::builder("video/x-vp9").build(),
        VideoCodec::Av1 => gst::Caps::builder("video/x-av1").field("stream-format", "obu-stream").field("alignment", "tu").build(),
        VideoCodec::H264 => gst::Caps::builder("video/x-h264").field("stream-format", "byte-stream").field("alignment", "au").field("profile", "constrained-baseline").build(),
    }
}

/// The parser that turns an encoder's output into [`encoded_caps`], where one is needed and installed.
fn parser(codec: VideoCodec) -> Option<&'static str> {
    let name = match codec {
        VideoCodec::Av1 => "av1parse",
        VideoCodec::H264 => "h264parse",
        _ => return None,
    };
    gst::ElementFactory::find(name).is_some().then_some(name)
}

impl GstEncoder {
    /// An encoder through `element` (`vaav1enc`), for frames of `settings`' size.
    pub fn new(codec: VideoCodec, element: &str, hardware: bool, settings: &EncoderSettings) -> Result<Self, MediaError> {
        crate::media::init()?;
        let error = |error: &dyn std::fmt::Display| MediaError::GStreamer(format!("{element}: {error}"));
        let raw = gst::Caps::builder("video/x-raw")
            .field("format", "I420")
            .field("width", settings.width as i32)
            .field("height", settings.height as i32)
            .field("framerate", gst::Fraction::new(settings.fps as i32, 1))
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
            .field("colorimetry", "bt601")
            .build();
        let pipeline = gst::Pipeline::new();
        let source = gst_app::AppSrc::builder().caps(&raw).format(gst::Format::Time).is_live(true).build();
        let convert = gst::ElementFactory::make("videoconvert").build().map_err(|e| error(&e))?;
        let encoder = gst::ElementFactory::make(element).build().map_err(|e| error(&e))?;
        tune(&encoder, element, settings.bitrate_kbps, settings.fps);
        let filter = gst::ElementFactory::make("capsfilter").property("caps", encoded_caps(codec)).build().map_err(|e| error(&e))?;
        let sink = gst_app::AppSink::builder().sync(false).build();
        let mut chain: Vec<gst::Element> = vec![source.clone().upcast(), convert, encoder.clone()];
        if let Some(parser) = parser(codec) {
            chain.push(gst::ElementFactory::make(parser).build().map_err(|e| error(&e))?);
        }
        chain.push(filter);
        chain.push(sink.clone().upcast());
        pipeline.add_many(&chain).map_err(|e| error(&e))?;
        gst::Element::link_many(&chain).map_err(|e| error(&e))?;
        pipeline.set_state(gst::State::Playing).map_err(|e| error(&bus_error(&pipeline).unwrap_or_else(|| e.to_string())))?;
        let (property, units) = bitrate_property(element);
        let live = encoder.find_property(property).is_some_and(|spec| spec.flags().contains(gst::PARAM_FLAG_MUTABLE_PLAYING));
        Ok(Self {
            codec,
            element: element.to_string(),
            hardware,
            pipeline,
            source,
            sink,
            encoder,
            live_bitrate: live.then_some((property, units)),
            width: settings.width,
            height: settings.height,
            kbps: settings.bitrate_kbps,
            fps: settings.fps,
            frames: 0,
            silent: 0,
            fail_after: None,
        })
    }

    /// Whether this encoder changes its bit rate while running.
    pub fn live_bitrate(&self) -> bool {
        self.live_bitrate.is_some()
    }

    fn failing(&self) -> bool {
        let Some(after) = self.fail_after else { return false };
        FIRST_HARDWARE_FRAME.get_or_init(Instant::now).elapsed() >= after
    }
}

/// When the first frame went into a hardware encoder of the factory's: `VOX_NUBIS_FAIL_HARDWARE_ENCODER` counts from
/// there.
static FIRST_HARDWARE_FRAME: OnceLock<Instant> = OnceLock::new();

/// `VOX_NUBIS_FAIL_HARDWARE_ENCODER`, if set to a number of seconds.
fn fail_after() -> Option<Duration> {
    std::env::var("VOX_NUBIS_FAIL_HARDWARE_ENCODER").ok()?.trim().parse::<f64>().ok().map(Duration::from_secs_f64)
}

fn bus_error(pipeline: &gst::Pipeline) -> Option<String> {
    let message = pipeline.bus()?.pop_filtered(&[gst::MessageType::Error])?;
    match message.view() {
        gst::MessageView::Error(error) => Some(error.error().to_string()),
        _ => None,
    }
}

impl VideoEncode for GstEncoder {
    fn codec(&self) -> VideoCodec {
        self.codec
    }

    fn name(&self) -> &str {
        &self.element
    }

    fn hardware(&self) -> bool {
        self.hardware
    }

    fn encode(&mut self, frame: &I420Frame, keyframe: bool) -> Result<Vec<EncodedFrame>, VideoError> {
        let element = self.element.clone();
        let failure = |why: String| VideoError::Codec(format!("{element}: {why}"));
        if self.failing() {
            return Err(failure("failed on purpose (VOX_NUBIS_FAIL_HARDWARE_ENCODER)".into()));
        }
        if (frame.width, frame.height) != (self.width, self.height) {
            return Err(failure(format!("made for {}x{}, given {}x{}", self.width, self.height, frame.width, frame.height)));
        }
        if keyframe && self.frames > 0 && KEYFRAME_BY_RESTART.contains(&self.element.as_str()) {
            let settings = EncoderSettings { width: self.width, height: self.height, bitrate_kbps: self.kbps, fps: self.fps };
            let mut fresh = Self::new(self.codec, &self.element, self.hardware, &settings).map_err(|error| failure(error.to_string()))?;
            fresh.fail_after = self.fail_after;
            *self = fresh;
        } else if keyframe {
            let _ = self.source.send_event(gstreamer_video::DownstreamForceKeyUnitEvent::builder().all_headers(true).build());
        }
        let mut buffer = gst::Buffer::from_slice(frame.data.clone());
        if let Some(buffer) = buffer.get_mut() {
            let duration = gst::ClockTime::from_nseconds(1_000_000_000 / 30);
            buffer.set_pts(duration * self.frames);
            buffer.set_duration(duration);
        }
        let first = self.frames == 0;
        self.frames += 1;
        self.source.push_buffer(buffer).map_err(|error| failure(error.to_string()))?;
        let mut frames = Vec::new();
        let mut wait = if first { FIRST_FRAME_WAIT } else { FRAME_WAIT };
        while let Some(sample) = self.sink.try_pull_sample(gst::ClockTime::from_nseconds(wait.as_nanos() as u64)) {
            wait = Duration::ZERO;
            let Some(buffer) = sample.buffer() else { continue };
            let Ok(map) = buffer.map_readable() else { continue };
            frames.push(EncodedFrame { data: map.as_slice().to_vec(), keyframe: !buffer.flags().contains(gst::BufferFlags::DELTA_UNIT) });
        }
        if let Some(error) = bus_error(&self.pipeline) {
            return Err(failure(error));
        }
        if frames.is_empty() {
            self.silent += 1;
            if self.silent >= SILENT_FRAMES {
                return Err(failure(format!("gave nothing for {SILENT_FRAMES} frames")));
            }
        } else {
            self.silent = 0;
        }
        Ok(frames)
    }

    fn set_bitrate(&mut self, kbps: u32) -> bool {
        let Some((property, units)) = self.live_bitrate else { return false };
        set(&self.encoder, property, &(kbps * units).to_string());
        if self.element.starts_with("va") {
            // The buffer (half a second) follows the bit rate.
            set(&self.encoder, "cpb-size", &(kbps / 2).to_string());
        }
        self.kbps = kbps;
        true
    }
}

/// The call's encoders from the probe: for each codec, its hardware encoder where one works, and the software
/// encoder of AV1 and H.264 (VP8 and VP9 in software are libvpx's). `software_only` (`VOX_NUBIS_VIDEO=software`)
/// leaves the hardware out.
pub fn encoder_factory(probe: &'static Probe) -> EncoderFactory {
    let mut codecs = Vec::new();
    for codec in [Codec::Av1, Codec::Vp9, Codec::H264, Codec::Vp8] {
        let Some(row) = probe.row(codec, Direction::Encode) else { continue };
        if row.best.as_ref().is_some_and(|path| path.backend.is_hardware()) {
            codecs.push((codec.video_codec(), Rung::Hardware));
        } else if row.software.is_some() && matches!(codec, Codec::Av1 | Codec::H264) {
            codecs.push((codec.video_codec(), Rung::Software));
        }
    }
    let fail = fail_after();
    EncoderFactory::new(codecs, move |codec, rung, settings| {
        let row = probe.row(Codec::from_video_codec(codec), Direction::Encode)?;
        let path = match rung {
            Rung::Hardware => row.best.as_ref().filter(|path| path.backend.is_hardware())?,
            Rung::Software => row.software.as_ref()?,
        };
        let hardware = path.backend.is_hardware();
        if hardware && fail.is_some_and(|after| FIRST_HARDWARE_FRAME.get().is_some_and(|first| first.elapsed() >= after)) {
            // The pretend failure lasts: no hardware encoder starts again.
            return None;
        }
        if path.encoder.as_ref().is_some_and(|info| settings.width > info.max_width || settings.height > info.max_height) {
            return None;
        }
        let mut encoder = GstEncoder::new(codec, &path.element, hardware, settings).ok()?;
        if hardware {
            encoder.fail_after = fail;
        }
        Some(Box::new(encoder) as Box<dyn VideoEncode>)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each encoder the probe found encodes frames that libvpx (VP9) or the bitstream (the others) reads back, starts
    /// with a keyframe, and makes one when asked.
    #[test]
    fn the_encoders_found_make_keyframes_when_asked() {
        let _settled = crate::teardown::SettleAtEnd;
        let probe = crate::probe::probe();
        let factory = encoder_factory(probe);
        let settings = EncoderSettings { width: 320, height: 240, bitrate_kbps: 600, fps: 30 };
        for (codec, rung) in factory.codecs().to_vec() {
            let mut encoder = factory.make(codec, rung, &settings).unwrap_or_else(|| panic!("{codec} on {rung:?}"));
            let mut keyframes = Vec::new();
            let mut index = 0;
            // Two keyframes asked for, each with more than eight frames after it (where vavp9enc went wrong).
            for frame in 0..24 {
                for encoded in encoder.encode(&I420Frame::colour_bars(320, 240, frame), frame == 4 || frame == 13).unwrap() {
                    assert_eq!(codec.is_keyframe(&encoded.data), encoded.keyframe, "{codec}: frame {index}");
                    if encoded.keyframe {
                        keyframes.push(index);
                    }
                    index += 1;
                }
            }
            assert_eq!(keyframes.first(), Some(&0), "{codec} ({}) starts with a keyframe", encoder.name());
            for asked in [4, 13] {
                assert!(keyframes.iter().any(|at| (asked..=asked + 1).contains(at)), "{codec} ({}): a keyframe when asked at {asked}, at {keyframes:?}", encoder.name());
            }
        }
    }
}
