//! Video on the Mac (ROADMAP.md, M3, step 12, its second half; ARCHITECTURE.md, "Video on the Mac"): the platform's
//! encoders and decoders, VideoToolbox's, behind `vox-call`'s factories, chosen by a probe as Linux's are.
//!
//! **What is whose.** Swift makes VideoToolbox's sessions and runs them ([`PlatformVideo`], [`PlatformEncoder`],
//! [`PlatformDecoder`]); everything else is here or in `vox-call`: which codecs to try, the probe's checks
//! (`vox_call::video::probe`, the same twenty test pictures and test keyframes as Linux's), H.264's framing between
//! RTP's Annex B and VideoToolbox's AVCC (`vox_call::codecs::h264`), the codec plan, the fallbacks and libvpx's VP8
//! and VP9, which every machine has. Pictures cross as I420 in memory both ways, as libvpx's do.
//!
//! **The probe** runs once per process, on a thread of its own, as soon as Swift hands the platform over at launch
//! ([`set_platform_video`]): each codec the platform offers is made in hardware, then in software, and tried; the
//! first that works is the codec's rung (hardware or software), as Linux's `vox_linux::probe` decides. Its table goes
//! to the log, one line a codec and direction. A call waits for it ([`factories`]), which takes well under a second.

use std::sync::{Arc, Condvar, Mutex, OnceLock};

use vox_call::codecs::{h264, Rung, VideoCodec};
use vox_call::video::{probe, DecoderFactory, EncodedFrame, EncoderFactory, EncoderSettings, I420Frame, Picture, VideoDecode, VideoEncode, VideoError};

/// A video codec, as Swift names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, uniffi::Enum)]
pub enum VideoKind {
    Av1,
    Vp9,
    H264,
    Vp8,
}

impl From<VideoKind> for VideoCodec {
    fn from(kind: VideoKind) -> Self {
        match kind {
            VideoKind::Av1 => VideoCodec::Av1,
            VideoKind::Vp9 => VideoCodec::Vp9,
            VideoKind::H264 => VideoCodec::H264,
            VideoKind::Vp8 => VideoCodec::Vp8,
        }
    }
}

impl From<VideoCodec> for VideoKind {
    fn from(codec: VideoCodec) -> Self {
        match codec {
            VideoCodec::Av1 => VideoKind::Av1,
            VideoCodec::Vp9 => VideoKind::Vp9,
            VideoCodec::H264 => VideoKind::H264,
            VideoCodec::Vp8 => VideoKind::Vp8,
        }
    }
}

/// A picture in I420 (planar YUV 4:2:0, BT.601 limited range): the Y plane, then U and V at half the width and height,
/// rows packed. Even sizes.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct VideoPicture {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// One encoded frame from the platform's encoder: for H.264, AVCC (each NAL unit after its length in four bytes), with
/// the stream's parameter sets (SPS, PPS) on a keyframe; for another codec, the frame as RTP carries it.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct EncodedSample {
    pub data: Vec<u8>,
    pub keyframe: bool,
    pub parameter_sets: Vec<Vec<u8>>,
}

/// A platform encoder or decoder failed; the reason is for the log.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum VideoFailure {
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for VideoFailure {
    fn from(error: uniffi::UnexpectedUniFFICallbackError) -> Self {
        VideoFailure::Failed { reason: error.reason }
    }
}

/// One of the platform's encoders, made for one size, bit rate and rate ([`PlatformVideo::make_encoder`]): real time,
/// constant bit rate, no frames held back or reordered, a keyframe at least every two seconds (for H.264, the
/// constrained baseline profile). Called from one thread at a time.
#[uniffi::export(with_foreign)]
pub trait PlatformEncoder: Send + Sync {
    /// What encodes, for the log: `VideoToolbox`.
    fn name(&self) -> String;
    /// Whether it encodes on the media engine (VideoToolbox's `UsingHardwareAcceleratedVideoEncoder`).
    fn hardware(&self) -> bool;
    /// Encodes one picture of its size, a keyframe where `keyframe` asks, and gives what came out (usually one frame).
    fn encode(&self, picture: VideoPicture, keyframe: bool) -> Result<Vec<EncodedSample>, VideoFailure>;
    /// Changes the bit rate while it runs; false where it cannot.
    fn set_bitrate(&self, kbps: u32) -> bool;
}

/// One of the platform's decoders ([`PlatformVideo::make_decoder`]). Called from one thread at a time.
#[uniffi::export(with_foreign)]
pub trait PlatformDecoder: Send + Sync {
    fn name(&self) -> String;
    fn hardware(&self) -> bool;
    /// Decodes one frame, synchronously, into the pictures it holds (usually one), as I420. For H.264 the frame is
    /// AVCC, with the parameter sets it carried (a keyframe's; empty otherwise, the last ones still holding).
    fn decode(&self, sample: Vec<u8>, parameter_sets: Vec<Vec<u8>>) -> Result<Vec<VideoPicture>, VideoFailure>;
}

/// The platform's video: which codecs it may encode and decode, and its encoders and decoders, in hardware or in
/// software, each `None` where it cannot make one.
#[uniffi::export(with_foreign)]
pub trait PlatformVideo: Send + Sync {
    fn encoders(&self) -> Vec<VideoKind>;
    fn decoders(&self) -> Vec<VideoKind>;
    fn make_encoder(&self, codec: VideoKind, width: u32, height: u32, bitrate_kbps: u32, fps: u32, hardware: bool) -> Option<Arc<dyn PlatformEncoder>>;
    fn make_decoder(&self, codec: VideoKind, hardware: bool) -> Option<Arc<dyn PlatformDecoder>>;
}

/// A platform encoder as `vox-call` runs it.
struct Encoder {
    codec: VideoCodec,
    inner: Arc<dyn PlatformEncoder>,
    name: String,
    hardware: bool,
}

impl VideoEncode for Encoder {
    fn codec(&self) -> VideoCodec {
        self.codec
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn hardware(&self) -> bool {
        self.hardware
    }

    fn encode(&mut self, frame: &I420Frame, keyframe: bool) -> Result<Vec<EncodedFrame>, VideoError> {
        let picture = VideoPicture { width: frame.width, height: frame.height, data: frame.data.clone() };
        let samples = self.inner.encode(picture, keyframe).map_err(|error| VideoError::Codec(format!("{}: {error}", self.name)))?;
        samples.into_iter().map(|sample| Ok(EncodedFrame { keyframe: sample.keyframe, data: annex_b(self.codec, sample)? })).collect()
    }

    fn set_bitrate(&mut self, kbps: u32) -> bool {
        self.inner.set_bitrate(kbps)
    }
}

/// An encoded sample as RTP carries it: H.264 from AVCC to Annex B, its parameter sets first on a keyframe.
fn annex_b(codec: VideoCodec, sample: EncodedSample) -> Result<Vec<u8>, VideoError> {
    match codec {
        VideoCodec::H264 => {
            let sets: &[Vec<u8>] = if sample.keyframe { &sample.parameter_sets } else { &[] };
            h264::to_annex_b(&sample.data, 4, sets).ok_or_else(|| VideoError::Codec("an H.264 sample's lengths run past it".to_string()))
        }
        _ => Ok(sample.data),
    }
}

/// A platform decoder as `vox-call` runs it.
struct Decoder {
    codec: VideoCodec,
    inner: Arc<dyn PlatformDecoder>,
    name: String,
    hardware: bool,
}

impl VideoDecode for Decoder {
    fn codec(&self) -> VideoCodec {
        self.codec
    }

    fn name(&self) -> &str {
        &self.name
    }

    fn hardware(&self) -> bool {
        self.hardware
    }

    fn decode(&mut self, data: &[u8]) -> Result<Vec<Picture>, VideoError> {
        let (parameter_sets, sample) = match self.codec {
            VideoCodec::H264 => h264::to_avcc(data),
            _ => (Vec::new(), data.to_vec()),
        };
        if sample.is_empty() {
            return Ok(Vec::new());
        }
        let pictures = self.inner.decode(sample, parameter_sets).map_err(|error| VideoError::Codec(format!("{}: {error}", self.name)))?;
        pictures.into_iter().map(|picture| I420Frame::new(picture.width, picture.height, picture.data).map(Picture::I420)).collect()
    }
}

fn encoder(platform: &dyn PlatformVideo, codec: VideoCodec, settings: &EncoderSettings, hardware: bool) -> Option<Box<dyn VideoEncode>> {
    let inner = platform.make_encoder(codec.into(), settings.width, settings.height, settings.bitrate_kbps, settings.fps, hardware)?;
    // A session asked for in hardware that the system made in software is not the hardware rung.
    if hardware && !inner.hardware() {
        return None;
    }
    let (name, hardware) = (inner.name(), inner.hardware());
    Some(Box::new(Encoder { codec, inner, name, hardware }))
}

fn decoder(platform: &dyn PlatformVideo, codec: VideoCodec, hardware: bool) -> Option<Box<dyn VideoDecode>> {
    let inner = platform.make_decoder(codec.into(), hardware)?;
    if hardware && !inner.hardware() {
        return None;
    }
    let (name, hardware) = (inner.name(), inner.hardware());
    Some(Box::new(Decoder { codec, inner, name, hardware }))
}

/// What the probe found: each codec's best rung each way, and its lines for the log.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Probed {
    pub encoders: Vec<(VideoCodec, Rung)>,
    pub decoders: Vec<(VideoCodec, Rung)>,
    pub lines: Vec<String>,
}

/// Tries each codec the platform offers, in hardware then in software, with the probe's checks; the first rung that
/// works is the codec's. VP8 and VP9 in libvpx are `vox-call`'s own and need no probe.
pub fn run_probe(platform: &dyn PlatformVideo) -> Probed {
    let mut probed = Probed::default();
    let settings = EncoderSettings { width: probe::TEST_WIDTH, height: probe::TEST_HEIGHT, bitrate_kbps: 600, fps: 30 };
    for kind in platform.encoders() {
        let codec = VideoCodec::from(kind);
        let mut tried = Vec::new();
        for rung in [Rung::Hardware, Rung::Software] {
            let outcome = match encoder(platform, codec, &settings, rung == Rung::Hardware) {
                Some(mut made) => probe::check_encoder(made.as_mut()).map(|works| format!("{} ({}): {works}", made.name(), rung_word(rung))),
                None => Err("cannot be made".to_string()),
            };
            match outcome {
                Ok(works) => {
                    probed.encoders.push((codec, rung));
                    tried.push(works);
                    break;
                }
                Err(fails) => tried.push(format!("{}: {fails}", rung_word(rung))),
            }
        }
        probed.lines.push(format!("video: probe: encoding {codec}: {}", tried.join("; ")));
    }
    for kind in platform.decoders() {
        let codec = VideoCodec::from(kind);
        let mut tried = Vec::new();
        for rung in [Rung::Hardware, Rung::Software] {
            let outcome = match decoder(platform, codec, rung == Rung::Hardware) {
                Some(mut made) => probe::check_decoder(made.as_mut()).map(|works| format!("{} ({}): {works}", made.name(), rung_word(rung))),
                None => Err("cannot be made".to_string()),
            };
            match outcome {
                Ok(works) => {
                    probed.decoders.push((codec, rung));
                    tried.push(works);
                    break;
                }
                Err(fails) => tried.push(format!("{}: {fails}", rung_word(rung))),
            }
        }
        probed.lines.push(format!("video: probe: decoding {codec}: {}", tried.join("; ")));
    }
    probed
}

fn rung_word(rung: Rung) -> &'static str {
    match rung {
        Rung::Hardware => "hardware",
        Rung::Software => "software",
    }
}

/// The platform and its probe, once per process.
struct Platform {
    video: Arc<dyn PlatformVideo>,
    probed: Mutex<Option<Probed>>,
    done: Condvar,
}

static PLATFORM: OnceLock<Platform> = OnceLock::new();

/// Swift hands the platform's video over at launch; the probe starts on a thread of its own. Later calls are ignored.
#[uniffi::export]
pub fn set_platform_video(video: Arc<dyn PlatformVideo>) {
    if PLATFORM.set(Platform { video, probed: Mutex::new(None), done: Condvar::new() }).is_err() {
        return;
    }
    std::thread::spawn(|| {
        let Some(platform) = PLATFORM.get() else { return };
        let started = std::time::Instant::now();
        let probed = run_probe(platform.video.as_ref());
        for line in &probed.lines {
            log::info!("{line}");
        }
        log::info!("video: probe done in {} ms", started.elapsed().as_millis());
        *platform.probed.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(probed);
        platform.done.notify_all();
    });
}

/// The probe's lines, for the About window's debugging information; empty until it is done.
#[uniffi::export]
pub fn video_probe_lines() -> Vec<String> {
    PLATFORM.get().and_then(|platform| platform.probed.lock().ok().and_then(|probed| probed.as_ref().map(|probed| probed.lines.clone()))).unwrap_or_default()
}

/// The platform's factories for a call, once the probe is done (waited for); none without a platform, so libvpx alone.
pub(crate) fn factories() -> Option<(EncoderFactory, DecoderFactory)> {
    let platform = PLATFORM.get()?;
    let probed = {
        let mut probed = platform.probed.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        while probed.is_none() {
            probed = platform.done.wait(probed).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        probed.clone().unwrap_or_default()
    };
    let (encoding, decoding) = (platform.video.clone(), platform.video.clone());
    let encoders = EncoderFactory::new(probed.encoders, move |codec, rung, settings| encoder(encoding.as_ref(), codec, settings, rung == Rung::Hardware));
    let decoders = DecoderFactory::new(probed.decoders, move |codec, rung| decoder(decoding.as_ref(), codec, rung == Rung::Hardware));
    Some((encoders, decoders))
}

/// A test picture for the test VM, which has no camera (a Dev build's `-testCamera`): eight colour bars with a band
/// that moves with `index`, so the other side sees it move and can check its colours.
#[uniffi::export]
pub fn test_picture(width: u32, height: u32, index: u32) -> VideoPicture {
    let frame = I420Frame::colour_bars(width & !1, height & !1, index);
    VideoPicture { width: frame.width, height: frame.height, data: frame.data }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vox_call::video::{VpxDecoder, VpxEncoder};

    /// libvpx standing in for VideoToolbox: VP8 "in hardware", VP9 in software alone, H.264 refused.
    struct Fake;

    struct FakeEncoder(Mutex<VpxEncoder>, bool);
    struct FakeDecoder(Mutex<VpxDecoder>);

    impl PlatformEncoder for FakeEncoder {
        fn name(&self) -> String {
            "fake".into()
        }
        fn hardware(&self) -> bool {
            self.1
        }
        fn encode(&self, picture: VideoPicture, keyframe: bool) -> Result<Vec<EncodedSample>, VideoFailure> {
            let frame = I420Frame::new(picture.width, picture.height, picture.data).map_err(|error| VideoFailure::Failed { reason: error.to_string() })?;
            let frames = self.0.lock().unwrap().encode(&frame, keyframe).map_err(|error| VideoFailure::Failed { reason: error.to_string() })?;
            Ok(frames.into_iter().map(|frame| EncodedSample { data: frame.data, keyframe: frame.keyframe, parameter_sets: Vec::new() }).collect())
        }
        fn set_bitrate(&self, _kbps: u32) -> bool {
            false
        }
    }

    impl PlatformDecoder for FakeDecoder {
        fn name(&self) -> String {
            "fake".into()
        }
        fn hardware(&self) -> bool {
            false
        }
        fn decode(&self, sample: Vec<u8>, _parameter_sets: Vec<Vec<u8>>) -> Result<Vec<VideoPicture>, VideoFailure> {
            let frames = self.0.lock().unwrap().decode(&sample).map_err(|error| VideoFailure::Failed { reason: error.to_string() })?;
            Ok(frames.into_iter().map(|frame| VideoPicture { width: frame.width, height: frame.height, data: frame.data }).collect())
        }
    }

    impl PlatformVideo for Fake {
        fn encoders(&self) -> Vec<VideoKind> {
            vec![VideoKind::H264, VideoKind::Vp8, VideoKind::Vp9]
        }
        fn decoders(&self) -> Vec<VideoKind> {
            vec![VideoKind::Vp9, VideoKind::H264]
        }
        fn make_encoder(&self, codec: VideoKind, width: u32, height: u32, bitrate_kbps: u32, fps: u32, _hardware: bool) -> Option<Arc<dyn PlatformEncoder>> {
            let settings = EncoderSettings { width, height, bitrate_kbps, fps };
            match codec {
                VideoKind::Vp8 => Some(Arc::new(FakeEncoder(Mutex::new(VpxEncoder::new(VideoCodec::Vp8, &settings).ok()?), true))),
                // Asked for in hardware, made in software: not the hardware rung.
                VideoKind::Vp9 => Some(Arc::new(FakeEncoder(Mutex::new(VpxEncoder::new(VideoCodec::Vp9, &settings).ok()?), false))),
                _ => None,
            }
        }
        fn make_decoder(&self, codec: VideoKind, hardware: bool) -> Option<Arc<dyn PlatformDecoder>> {
            match (codec, hardware) {
                (VideoKind::Vp9, false) => Some(Arc::new(FakeDecoder(Mutex::new(VpxDecoder::new(VideoCodec::Vp9).ok()?)))),
                _ => None,
            }
        }
    }

    #[test]
    fn the_probe_takes_the_first_rung_that_works() {
        let probed = run_probe(&Fake);
        assert_eq!(probed.encoders, vec![(VideoCodec::Vp8, Rung::Hardware), (VideoCodec::Vp9, Rung::Software)]);
        assert_eq!(probed.decoders, vec![(VideoCodec::Vp9, Rung::Software)]);
        assert!(probed.lines.iter().any(|line| line.starts_with("video: probe: encoding H.264: hardware: cannot be made; software: cannot be made")), "{:?}", probed.lines);
        assert!(probed.lines.iter().any(|line| line.contains("encoding VP9: hardware: cannot be made; fake (software): 20 frames")), "{:?}", probed.lines);
    }

    #[test]
    fn h264_samples_go_out_as_annex_b_with_their_parameter_sets_on_keyframes() {
        let sets = vec![vec![0x67, 0x42], vec![0x68, 0xce]];
        let keyframe = EncodedSample { data: vec![0, 0, 0, 2, 0x65, 0x88], keyframe: true, parameter_sets: sets.clone() };
        assert_eq!(annex_b(VideoCodec::H264, keyframe).unwrap(), [0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x68, 0xce, 0, 0, 0, 1, 0x65, 0x88]);
        let delta = EncodedSample { data: vec![0, 0, 0, 2, 0x41, 0x9a], keyframe: false, parameter_sets: sets };
        assert_eq!(annex_b(VideoCodec::H264, delta).unwrap(), [0, 0, 0, 1, 0x41, 0x9a]);
        let vp8 = EncodedSample { data: vec![1, 2, 3], keyframe: false, parameter_sets: Vec::new() };
        assert_eq!(annex_b(VideoCodec::Vp8, vp8).unwrap(), [1, 2, 3]);
    }

    #[test]
    fn the_test_picture_has_even_sides() {
        let picture = test_picture(641, 361, 3);
        assert_eq!((picture.width, picture.height), (640, 360));
        assert_eq!(picture.data.len(), I420Frame::byte_len(640, 360));
    }
}
