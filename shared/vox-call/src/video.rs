//! Video (ARCHITECTURE.md, "Calls", "Video efficiency"): encoding and decoding the codecs a call negotiates
//! ([`crate::codecs`]), with webrtc-rs's RTP depacketizing.
//!
//! Frames are I420 (planar YUV 4:2:0), what cameras on both platforms give or convert to cheaply. The platform
//! captures the camera and shows the pictures; this module encodes and decodes them.
//!
//! libvpx (the reference implementation, BSD) is linked in for VP8 and VP9, so every machine can send and receive
//! VP8. The rest is the platform's, behind two factories: an [`EncoderFactory`] and a [`DecoderFactory`] make its
//! encoders and decoders (on Linux, GStreamer's, on the GPU where the machine has one), and pictures from its GPU
//! decoders stay in GPU memory ([`Picture::Native`]) for it to draw. Each falls back without the person noticing: a
//! decoder that keeps failing gives its stream to a software one, a failing encoder gives way as [`sender`] says.

use crate::codecs::{Rung, VideoCodec, VideoDepacketizer};
use bytes::Bytes;
use rtc::media::io::sample_builder::SampleBuilder;
use std::any::Any;
use std::mem::MaybeUninit;
use std::ptr;
use std::sync::Arc;
use std::time::Instant;
use vpx_sys as vpx;

pub mod probe;
pub mod sender;

#[derive(Debug, thiserror::Error)]
pub enum VideoError {
    #[error("{0}")]
    Codec(String),
    #[error("a frame of {width}x{height} needs {expected} bytes, got {got}")]
    Size { width: u32, height: u32, expected: usize, got: usize },
}

/// A picture in I420: the Y plane, then U and V at half the width and height. Dimensions are even.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct I420Frame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

impl I420Frame {
    pub fn byte_len(width: u32, height: u32) -> usize {
        let luma = (width * height) as usize;
        luma + 2 * ((width / 2) * (height / 2)) as usize
    }

    pub fn new(width: u32, height: u32, data: Vec<u8>) -> Result<Self, VideoError> {
        let expected = Self::byte_len(width, height);
        if data.len() != expected {
            return Err(VideoError::Size { width, height, expected, got: data.len() });
        }
        Ok(Self { width, height, data })
    }

    /// A test picture: a gradient that moves with `index`, so successive frames differ.
    pub fn test_pattern(width: u32, height: u32, index: u32) -> Self {
        let mut data = vec![128u8; Self::byte_len(width, height)];
        for row in 0..height {
            for column in 0..width {
                data[(row * width + column) as usize] = ((column + row + index * 4) % 256) as u8;
            }
        }
        Self { width, height, data }
    }

    /// Eight vertical colour bars ([`BARS`]), with a band along the bottom that moves with `index`, so successive
    /// frames differ and the colours can be checked on the other side ([`I420Frame::bar_colours`]).
    pub fn colour_bars(width: u32, height: u32, index: u32) -> Self {
        let (luma, chroma) = ((width * height) as usize, ((width / 2) * (height / 2)) as usize);
        let mut data = vec![0u8; luma + 2 * chroma];
        let band = height - height / 8;
        for row in 0..height {
            for column in 0..width {
                let value = if row >= band { ((column + index * 8) % 256) as u8 } else { BARS[(column * 8 / width) as usize].0 };
                data[(row * width + column) as usize] = value;
            }
        }
        for row in 0..height / 2 {
            for column in 0..width / 2 {
                let at = (row * (width / 2) + column) as usize;
                let bar = BARS[(column * 16 / width) as usize];
                let (u, v) = if row * 2 >= band { (128, 128) } else { (bar.1, bar.2) };
                data[luma + at] = u;
                data[luma + chroma + at] = v;
            }
        }
        Self { width, height, data }
    }

    /// The colour in the middle of each of [`I420Frame::colour_bars`]'s bars, as (Y, U, V), averaged over a small
    /// square: to check that a picture which went through a codec kept its colours.
    pub fn bar_colours(&self) -> Vec<(u8, u8, u8)> {
        let (width, height) = (self.width as usize, self.height as usize);
        let (luma, chroma) = (width * height, (width / 2) * (height / 2));
        (0..8)
            .map(|bar| {
                let (centre_x, centre_y) = ((bar * 2 + 1) * width / 16, height * 7 / 16);
                let (mut sums, mut count) = ([0u32; 3], 0u32);
                for y in centre_y.saturating_sub(4)..(centre_y + 4).min(height) {
                    for x in centre_x.saturating_sub(4)..(centre_x + 4).min(width) {
                        let at = (y / 2) * (width / 2) + x / 2;
                        sums[0] += self.data[y * width + x] as u32;
                        sums[1] += self.data[luma + at] as u32;
                        sums[2] += self.data[luma + chroma + at] as u32;
                        count += 1;
                    }
                }
                ((sums[0] / count) as u8, (sums[1] / count) as u8, (sums[2] / count) as u8)
            })
            .collect()
    }

    /// Whether [`I420Frame::bar_colours`] are within `tolerance` of [`BARS`] in every bar and plane.
    pub fn has_bars(&self, tolerance: u8) -> bool {
        self.bar_colours().into_iter().zip(BARS).all(|(got, want)| got.0.abs_diff(want.0) <= tolerance && got.1.abs_diff(want.1) <= tolerance && got.2.abs_diff(want.2) <= tolerance)
    }

    /// The average brightness of the Y plane: a cheap fingerprint for tests.
    pub fn mean_luma(&self) -> f32 {
        let luma = &self.data[..(self.width * self.height) as usize];
        luma.iter().map(|value| *value as f32).sum::<f32>() / luma.len() as f32
    }
}

/// The bars of [`I420Frame::colour_bars`] as (Y, U, V), BT.601 limited range: white, yellow, cyan, green, magenta,
/// red, blue, black.
pub const BARS: [(u8, u8, u8); 8] = [(235, 128, 128), (210, 16, 146), (170, 166, 16), (145, 54, 34), (106, 202, 222), (81, 90, 240), (41, 240, 110), (16, 128, 128)];

/// A decoded picture: I420 in memory, or the platform's own (a GPU buffer from its hardware decoder), which only the
/// platform that made it reads.
#[derive(Clone, Debug)]
pub enum Picture {
    I420(I420Frame),
    Native(NativePicture),
}

impl Picture {
    pub fn width(&self) -> u32 {
        match self {
            Picture::I420(frame) => frame.width,
            Picture::Native(picture) => picture.width,
        }
    }

    pub fn height(&self) -> u32 {
        match self {
            Picture::I420(frame) => frame.height,
            Picture::Native(picture) => picture.height,
        }
    }
}

/// A platform's picture, held for it: it downcasts `inner` to its own type.
#[derive(Clone)]
pub struct NativePicture {
    pub width: u32,
    pub height: u32,
    pub inner: Arc<dyn Any + Send + Sync>,
}

impl std::fmt::Debug for NativePicture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "NativePicture({}x{})", self.width, self.height)
    }
}

/// A video decoder: libvpx ([`VpxDecoder`]), or a platform's.
pub trait VideoDecode: Send {
    fn codec(&self) -> VideoCodec;
    /// What decodes, for the log: `libvpx`, or the platform's element (`vavp9dec`).
    fn name(&self) -> &str;
    /// Whether it decodes on the GPU.
    fn hardware(&self) -> bool;
    /// Decodes one encoded frame into the pictures it holds (usually one; none for a frame that is not shown).
    fn decode(&mut self, data: &[u8]) -> Result<Vec<Picture>, VideoError>;
}

type MakeDecoder = dyn Fn(VideoCodec, Rung) -> Option<Box<dyn VideoDecode>> + Send + Sync;

/// Makes a platform's decoders: for each codec it lists with its best rung, a hardware decoder (`Rung::Hardware`)
/// or a software one (`Rung::Software`), or `None` where it has no such decoder that works.
#[derive(Clone)]
pub struct DecoderFactory {
    codecs: Vec<(VideoCodec, Rung)>,
    make: Arc<MakeDecoder>,
}

impl DecoderFactory {
    pub fn new(codecs: Vec<(VideoCodec, Rung)>, make: impl Fn(VideoCodec, Rung) -> Option<Box<dyn VideoDecode>> + Send + Sync + 'static) -> Self {
        Self { codecs, make: Arc::new(make) }
    }

    /// What the platform decodes, each codec with its best rung.
    pub fn codecs(&self) -> &[(VideoCodec, Rung)] {
        &self.codecs
    }

    pub fn make(&self, codec: VideoCodec, rung: Rung) -> Option<Box<dyn VideoDecode>> {
        if !self.codecs.iter().any(|(known, _)| *known == codec) {
            return None;
        }
        (self.make)(codec, rung)
    }
}

impl std::fmt::Debug for DecoderFactory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "DecoderFactory({:?})", self.codecs)
    }
}

/// An encoded frame.
#[derive(Clone, Debug)]
pub struct EncodedFrame {
    pub data: Vec<u8>,
    pub keyframe: bool,
}

/// What an encoder is made for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EncoderSettings {
    pub width: u32,
    pub height: u32,
    pub bitrate_kbps: u32,
    pub fps: u32,
}

/// A video encoder: libvpx ([`VpxEncoder`]), or a platform's. Each is tuned for calls (real time, constant bit
/// rate, no frames held back) and makes a keyframe at least every two seconds, so a newcomer or a lost packet
/// recovers soon even where nobody asks for one.
pub trait VideoEncode: Send {
    fn codec(&self) -> VideoCodec;
    /// What encodes, for the log: `libvpx`, or the platform's element (`vaav1enc`).
    fn name(&self) -> &str;
    /// Whether it encodes on the GPU.
    fn hardware(&self) -> bool;
    /// Encodes a frame of the size it was made for; `keyframe` forces one (a picture loss indication).
    fn encode(&mut self, frame: &I420Frame, keyframe: bool) -> Result<Vec<EncodedFrame>, VideoError>;
    /// Changes the bit rate while running; false where this encoder cannot.
    fn set_bitrate(&mut self, kbps: u32) -> bool;
}

type MakeEncoder = dyn Fn(VideoCodec, Rung, &EncoderSettings) -> Option<Box<dyn VideoEncode>> + Send + Sync;

/// Makes a platform's encoders: for each codec it lists with its best rung, a hardware encoder (`Rung::Hardware`)
/// or a software one (`Rung::Software`), or `None` where it has no such encoder that works.
#[derive(Clone)]
pub struct EncoderFactory {
    codecs: Vec<(VideoCodec, Rung)>,
    make: Arc<MakeEncoder>,
}

impl EncoderFactory {
    pub fn new(codecs: Vec<(VideoCodec, Rung)>, make: impl Fn(VideoCodec, Rung, &EncoderSettings) -> Option<Box<dyn VideoEncode>> + Send + Sync + 'static) -> Self {
        Self { codecs, make: Arc::new(make) }
    }

    /// What the platform encodes, each codec with its best rung.
    pub fn codecs(&self) -> &[(VideoCodec, Rung)] {
        &self.codecs
    }

    pub fn make(&self, codec: VideoCodec, rung: Rung, settings: &EncoderSettings) -> Option<Box<dyn VideoEncode>> {
        if !self.codecs.iter().any(|(known, _)| *known == codec) {
            return None;
        }
        (self.make)(codec, rung, settings)
    }
}

impl std::fmt::Debug for EncoderFactory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "EncoderFactory({:?})", self.codecs)
    }
}

/// The codecs this machine encodes, each with its best rung: the platform's, and libvpx's VP8 and VP9 in software.
pub fn encodable(factory: Option<&EncoderFactory>) -> Vec<(VideoCodec, Rung)> {
    with_libvpx(factory.map(|factory| factory.codecs().to_vec()).unwrap_or_default())
}

/// The codecs this machine decodes, each with its best rung: the platform's, and libvpx's VP8 and VP9 in software.
pub fn decodable(factory: Option<&DecoderFactory>) -> Vec<(VideoCodec, Rung)> {
    with_libvpx(factory.map(|factory| factory.codecs().to_vec()).unwrap_or_default())
}

fn with_libvpx(mut codecs: Vec<(VideoCodec, Rung)>) -> Vec<(VideoCodec, Rung)> {
    for codec in [VideoCodec::Vp8, VideoCodec::Vp9] {
        if !codecs.iter().any(|(known, _)| *known == codec) {
            codecs.push((codec, Rung::Software));
        }
    }
    codecs
}

fn check(code: vpx::vpx_codec_err_t, what: &str) -> Result<(), VideoError> {
    if code == vpx::vpx_codec_err_t::VPX_CODEC_OK {
        Ok(())
    } else {
        Err(VideoError::Codec(format!("libvpx: {what}: {code:?}")))
    }
}

/// VP8 or VP9 encoding in libvpx, tuned for calls: real time, constant bit rate, a keyframe at least every two
/// seconds. VP8 is error resilient, as Talk's web client sends it; VP9 uses libvpx's real-time tools for one layer
/// (cyclic refresh, threads by rows).
pub struct VpxEncoder {
    codec: VideoCodec,
    context: Box<vpx::vpx_codec_ctx_t>,
    config: vpx::vpx_codec_enc_cfg_t,
    width: u32,
    height: u32,
    frame_index: i64,
}

// libvpx's context is only touched through `&mut self`, so one thread at a time: sending it, or sharing a
// reference to it (which allows nothing), is sound.
unsafe impl Send for VpxEncoder {}
unsafe impl Sync for VpxEncoder {}

impl VpxEncoder {
    /// VP8.
    pub fn vp8(width: u32, height: u32, bitrate_kbps: u32, fps: u32) -> Result<Self, VideoError> {
        Self::new(VideoCodec::Vp8, &EncoderSettings { width, height, bitrate_kbps, fps })
    }

    /// `codec` is VP8 or VP9.
    pub fn new(codec: VideoCodec, settings: &EncoderSettings) -> Result<Self, VideoError> {
        let interface = match codec {
            VideoCodec::Vp8 => unsafe { vpx::vpx_codec_vp8_cx() },
            VideoCodec::Vp9 => unsafe { vpx::vpx_codec_vp9_cx() },
            other => return Err(VideoError::Codec(format!("libvpx does not encode {other}"))),
        };
        let EncoderSettings { width, height, bitrate_kbps, fps } = *settings;
        unsafe {
            let mut config = MaybeUninit::<vpx::vpx_codec_enc_cfg_t>::uninit();
            check(vpx::vpx_codec_enc_config_default(interface, config.as_mut_ptr(), 0), "default configuration")?;
            let mut config = config.assume_init();
            config.g_w = width;
            config.g_h = height;
            config.g_timebase = vpx::vpx_rational { num: 1, den: fps as i32 };
            config.rc_target_bitrate = bitrate_kbps;
            config.rc_end_usage = vpx::vpx_rc_mode::VPX_CBR;
            config.g_error_resilient = if codec == VideoCodec::Vp8 { vpx::VPX_ERROR_RESILIENT_DEFAULT } else { 0 };
            config.g_lag_in_frames = 0;
            config.kf_max_dist = fps * 2;
            config.g_threads = std::thread::available_parallelism().map(|count| count.get().min(4) as u32).unwrap_or(1);
            let mut context = Box::new(MaybeUninit::<vpx::vpx_codec_ctx_t>::zeroed().assume_init());
            check(vpx::vpx_codec_enc_init_ver(&mut *context, interface, &config, 0, vpx::VPX_ENCODER_ABI_VERSION as i32), "encoder")?;
            // Fast real-time speeds: a call cannot wait for a better frame.
            let speed = if codec == VideoCodec::Vp8 { 8i32 } else { 7i32 };
            vpx::vpx_codec_control_(&mut *context, vpx::vp8e_enc_control_id::VP8E_SET_CPUUSED as i32, speed);
            if codec == VideoCodec::Vp9 {
                vpx::vpx_codec_control_(&mut *context, vpx::vp8e_enc_control_id::VP9E_SET_ROW_MT as i32, 1u32);
                vpx::vpx_codec_control_(&mut *context, vpx::vp8e_enc_control_id::VP9E_SET_TILE_COLUMNS as i32, 1i32);
                vpx::vpx_codec_control_(&mut *context, vpx::vp8e_enc_control_id::VP9E_SET_AQ_MODE as i32, 3u32);
            }
            Ok(Self { codec, context, config, width, height, frame_index: 0 })
        }
    }

    /// Encodes a frame; `keyframe` forces one (after a picture loss indication).
    pub fn encode(&mut self, frame: &I420Frame, keyframe: bool) -> Result<Vec<EncodedFrame>, VideoError> {
        if frame.data.len() != I420Frame::byte_len(frame.width, frame.height) || frame.width % 2 == 1 || frame.height % 2 == 1 {
            return Err(VideoError::Size { width: frame.width, height: frame.height, expected: I420Frame::byte_len(frame.width, frame.height), got: frame.data.len() });
        }
        if frame.width != self.width || frame.height != self.height {
            return Err(VideoError::Codec(format!("the encoder is {}x{}, the frame {}x{}", self.width, self.height, frame.width, frame.height)));
        }
        let mut data = frame.data.clone();
        let mut frames = Vec::new();
        unsafe {
            let mut image = MaybeUninit::<vpx::vpx_image_t>::zeroed().assume_init();
            if vpx::vpx_img_wrap(&mut image, vpx::vpx_img_fmt::VPX_IMG_FMT_I420, self.width, self.height, 1, data.as_mut_ptr()).is_null() {
                return Err(VideoError::Codec("libvpx: wrapping the frame".into()));
            }
            let flags = if keyframe { vpx::VPX_EFLAG_FORCE_KF as i64 } else { 0 };
            check(vpx::vpx_codec_encode(&mut *self.context, &image, self.frame_index, 1, flags, vpx::VPX_DL_REALTIME as u64), "encoding")?;
            self.frame_index += 1;
            let mut iterator: vpx::vpx_codec_iter_t = ptr::null();
            loop {
                let packet = vpx::vpx_codec_get_cx_data(&mut *self.context, &mut iterator);
                if packet.is_null() {
                    break;
                }
                if (*packet).kind == vpx::vpx_codec_cx_pkt_kind::VPX_CODEC_CX_FRAME_PKT {
                    let encoded = (*packet).data.frame;
                    let bytes = std::slice::from_raw_parts(encoded.buf as *const u8, encoded.sz).to_vec();
                    frames.push(EncodedFrame { data: bytes, keyframe: encoded.flags & vpx::VPX_FRAME_IS_KEY != 0 });
                }
            }
        }
        Ok(frames)
    }

    /// Changes the bit rate while running.
    pub fn set_bitrate(&mut self, kbps: u32) -> bool {
        self.config.rc_target_bitrate = kbps;
        unsafe { vpx::vpx_codec_enc_config_set(&mut *self.context, &self.config) == vpx::vpx_codec_err_t::VPX_CODEC_OK }
    }
}

impl VideoEncode for VpxEncoder {
    fn codec(&self) -> VideoCodec {
        self.codec
    }

    fn name(&self) -> &str {
        "libvpx"
    }

    fn hardware(&self) -> bool {
        false
    }

    fn encode(&mut self, frame: &I420Frame, keyframe: bool) -> Result<Vec<EncodedFrame>, VideoError> {
        VpxEncoder::encode(self, frame, keyframe)
    }

    fn set_bitrate(&mut self, kbps: u32) -> bool {
        VpxEncoder::set_bitrate(self, kbps)
    }
}

impl Drop for VpxEncoder {
    fn drop(&mut self) {
        unsafe {
            vpx::vpx_codec_destroy(&mut *self.context);
        }
    }
}

/// VP8 or VP9 decoding in libvpx.
pub struct VpxDecoder {
    codec: VideoCodec,
    context: Box<vpx::vpx_codec_ctx_t>,
}

unsafe impl Send for VpxDecoder {}
unsafe impl Sync for VpxDecoder {}

impl VpxDecoder {
    /// VP8.
    pub fn vp8() -> Result<Self, VideoError> {
        Self::new(VideoCodec::Vp8)
    }

    /// `codec` is VP8 or VP9.
    pub fn new(codec: VideoCodec) -> Result<Self, VideoError> {
        let interface = match codec {
            VideoCodec::Vp8 => unsafe { vpx::vpx_codec_vp8_dx() },
            VideoCodec::Vp9 => unsafe { vpx::vpx_codec_vp9_dx() },
            other => return Err(VideoError::Codec(format!("libvpx does not decode {other}"))),
        };
        unsafe {
            let mut context = Box::new(MaybeUninit::<vpx::vpx_codec_ctx_t>::zeroed().assume_init());
            check(vpx::vpx_codec_dec_init_ver(&mut *context, interface, ptr::null(), 0, vpx::VPX_DECODER_ABI_VERSION as i32), "decoder")?;
            Ok(Self { codec, context })
        }
    }

    /// Decodes one encoded frame into the pictures it holds (usually one).
    pub fn decode(&mut self, data: &[u8]) -> Result<Vec<I420Frame>, VideoError> {
        let mut pictures = Vec::new();
        unsafe {
            check(vpx::vpx_codec_decode(&mut *self.context, data.as_ptr(), data.len() as u32, ptr::null_mut(), 0), "decoding")?;
            let mut iterator: vpx::vpx_codec_iter_t = ptr::null();
            loop {
                let image = vpx::vpx_codec_get_frame(&mut *self.context, &mut iterator);
                if image.is_null() {
                    break;
                }
                let image = &*image;
                let (width, height) = (image.d_w, image.d_h);
                let mut out = Vec::with_capacity(I420Frame::byte_len(width, height));
                for (plane, (plane_width, plane_height)) in [(width, height), (width / 2, height / 2), (width / 2, height / 2)].into_iter().enumerate() {
                    let stride = image.stride[plane] as usize;
                    for row in 0..plane_height as usize {
                        let start = image.planes[plane].add(row * stride);
                        out.extend_from_slice(std::slice::from_raw_parts(start, plane_width as usize));
                    }
                }
                pictures.push(I420Frame { width, height, data: out });
            }
        }
        Ok(pictures)
    }
}

impl VideoDecode for VpxDecoder {
    fn codec(&self) -> VideoCodec {
        self.codec
    }

    fn name(&self) -> &str {
        "libvpx"
    }

    fn hardware(&self) -> bool {
        false
    }

    fn decode(&mut self, data: &[u8]) -> Result<Vec<Picture>, VideoError> {
        Ok(VpxDecoder::decode(self, data)?.into_iter().map(Picture::I420).collect())
    }
}

impl Drop for VpxDecoder {
    fn drop(&mut self) {
        unsafe {
            vpx::vpx_codec_destroy(&mut *self.context);
        }
    }
}

/// Failures of a decoder on one stream before the next rung takes the stream over.
const DECODER_FAILURES: u32 = 3;

/// A decoder for `codec`, best first: the platform's in hardware, libvpx (VP8, VP9), the platform's in software.
/// `software` leaves the hardware out (it kept failing).
fn make_decoder(codec: VideoCodec, factory: Option<&DecoderFactory>, software: bool) -> Option<Box<dyn VideoDecode>> {
    if !software {
        if let Some(decoder) = factory.and_then(|factory| factory.make(codec, Rung::Hardware)) {
            return Some(decoder);
        }
    }
    if let Ok(decoder) = VpxDecoder::new(codec) {
        return Some(Box::new(decoder));
    }
    factory.and_then(|factory| factory.make(codec, Rung::Software))
}

/// One remote video stream of one codec: RTP packets in, pictures out.
pub struct VideoReceiver {
    codec: VideoCodec,
    builder: SampleBuilder<VideoDepacketizer>,
    decoder: Box<dyn VideoDecode>,
    factory: Option<DecoderFactory>,
    /// The decoder is the software rung, after the hardware kept failing.
    software: bool,
    failures: u32,
    waiting_for_keyframe: bool,
    /// Frames lost or undecodable so far (each one waited for a keyframe).
    pub losses: u64,
}

impl VideoReceiver {
    /// A VP8 stream decoded by libvpx.
    pub fn new() -> Result<Self, VideoError> {
        Self::with_decoder(VideoCodec::Vp8, None)
    }

    /// A stream of `codec`, decoded by the platform's hardware where `factory` makes a decoder for it, else by
    /// libvpx or the platform's software decoder.
    pub fn with_decoder(codec: VideoCodec, factory: Option<&DecoderFactory>) -> Result<Self, VideoError> {
        let decoder = make_decoder(codec, factory, false).ok_or_else(|| VideoError::Codec(format!("nothing decodes {codec}")))?;
        Ok(Self {
            codec,
            builder: SampleBuilder::new(128, VideoDepacketizer::new(codec), 90_000),
            decoder,
            factory: factory.cloned(),
            software: false,
            failures: 0,
            waiting_for_keyframe: true,
            losses: 0,
        })
    }

    pub fn codec(&self) -> VideoCodec {
        self.codec
    }

    /// What decodes this stream (`libvpx`, or the platform's element).
    pub fn decoder_name(&self) -> &str {
        self.decoder.name()
    }

    /// Whether the decoder is on the GPU.
    pub fn decoder_hardware(&self) -> bool {
        self.decoder.hardware()
    }

    /// Whether a keyframe is wanted (none decoded yet, a frame lost, or decoding failed): the runtime asks the
    /// sender for one.
    pub fn wants_keyframe(&self) -> bool {
        self.waiting_for_keyframe
    }

    /// An RTP packet; the pictures it completes.
    pub fn push(&mut self, packet: rtc::rtp::Packet) -> Vec<Picture> {
        let now = Instant::now();
        self.builder.push(now, packet);
        let mut pictures = Vec::new();
        while let Some(sample) = self.builder.pop(now) {
            let data: Bytes = sample.data;
            let keyframe = self.codec.is_keyframe(&data);
            // A frame was lost before this one: what follows refers to a picture this side does not have and would
            // decode garbled, so nothing more is decoded until a keyframe.
            if sample.prev_dropped_packets > 0 && !keyframe && !self.waiting_for_keyframe {
                self.waiting_for_keyframe = true;
                self.losses += 1;
            }
            if self.waiting_for_keyframe && !keyframe {
                continue;
            }
            let data = if self.codec == VideoCodec::Av1 { with_temporal_delimiter(data) } else { data };
            match self.decoder.decode(&data) {
                Ok(decoded) => {
                    self.waiting_for_keyframe = false;
                    pictures.extend(decoded);
                }
                Err(_) => {
                    self.waiting_for_keyframe = true;
                    self.losses += 1;
                    self.decoder_failed();
                }
            }
        }
        pictures
    }

    /// A hardware decoder that keeps failing gives the stream to the software rung (libvpx, or the platform's
    /// software decoder), from the next keyframe.
    fn decoder_failed(&mut self) {
        self.failures += 1;
        if self.failures < DECODER_FAILURES || self.software || !self.decoder.hardware() {
            return;
        }
        if let Some(decoder) = make_decoder(self.codec, self.factory.as_ref(), true) {
            self.decoder = decoder;
            self.software = true;
            self.failures = 0;
        }
    }
}

/// An AV1 temporal unit as a decoder reads it: webrtc-rs's depacketizer leaves out the temporal delimiter (RTP
/// carries none), which decoders reading a stream of OBUs (GStreamer's parser) want at the start of each.
fn with_temporal_delimiter(data: Bytes) -> Bytes {
    if data.first().is_some_and(|header| (header >> 3) & 0x0f == 2) {
        return data;
    }
    let mut unit = Vec::with_capacity(data.len() + 2);
    unit.extend_from_slice(&[0x12, 0x00]);
    unit.extend_from_slice(&data);
    Bytes::from(unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_survive_vp8_and_vp9() {
        for codec in [VideoCodec::Vp8, VideoCodec::Vp9] {
            let mut encoder = VpxEncoder::new(codec, &EncoderSettings { width: 320, height: 240, bitrate_kbps: 500, fps: 30 }).unwrap();
            let mut decoder = VpxDecoder::new(codec).unwrap();
            let mut decoded = Vec::new();
            for index in 0..30 {
                let frame = I420Frame::test_pattern(320, 240, index);
                for encoded in encoder.encode(&frame, index == 0).unwrap() {
                    if index == 0 {
                        assert!(encoded.keyframe, "{codec}: the first frame is a keyframe");
                    }
                    assert_eq!(codec.is_keyframe(&encoded.data), encoded.keyframe, "{codec}: told from the bitstream");
                    decoded.extend(decoder.decode(&encoded.data).unwrap());
                }
                if index == 15 {
                    assert!(encoder.set_bitrate(300), "the bit rate changes while running");
                }
            }
            assert_eq!(decoded.len(), 30, "{codec}");
            let last = decoded.last().unwrap();
            assert_eq!((last.width, last.height), (320, 240));
            let original = I420Frame::test_pattern(320, 240, 29).mean_luma();
            assert!((last.mean_luma() - original).abs() < 12.0, "{codec}: the picture is close: {} vs {original}", last.mean_luma());
        }
    }

    #[test]
    fn colour_bars_keep_their_colours() {
        assert!(I420Frame::colour_bars(320, 240, 0).has_bars(0));
        for codec in [VideoCodec::Vp8, VideoCodec::Vp9] {
            let mut encoder = VpxEncoder::new(codec, &EncoderSettings { width: 320, height: 240, bitrate_kbps: 2000, fps: 30 }).unwrap();
            let keyframe = encoder.encode(&I420Frame::colour_bars(320, 240, 0), true).unwrap().remove(0);
            let decoded = VpxDecoder::new(codec).unwrap().decode(&keyframe.data).unwrap().remove(0);
            assert!(decoded.has_bars(8), "{codec}: {:?}", decoded.bar_colours());
        }
    }

    /// A platform decoder on the GPU that fails every frame.
    struct Failing;

    impl VideoDecode for Failing {
        fn codec(&self) -> VideoCodec {
            VideoCodec::Vp8
        }

        fn name(&self) -> &str {
            "failing"
        }

        fn hardware(&self) -> bool {
            true
        }

        fn decode(&mut self, _: &[u8]) -> Result<Vec<Picture>, VideoError> {
            Err(VideoError::Codec("no".into()))
        }
    }

    #[test]
    fn libvpx_takes_over_from_a_hardware_decoder_that_keeps_failing() {
        let factory = DecoderFactory::new(vec![(VideoCodec::Vp8, Rung::Hardware)], |_, rung| (rung == Rung::Hardware).then(|| Box::new(Failing) as Box<dyn VideoDecode>));
        let mut receiver = VideoReceiver::with_decoder(VideoCodec::Vp8, Some(&factory)).unwrap();
        for _ in 0..DECODER_FAILURES {
            assert_eq!(receiver.decoder_name(), "failing");
            receiver.decoder_failed();
        }
        assert_eq!(receiver.decoder_name(), "libvpx");
        let none = DecoderFactory::new(vec![], |_, _| None);
        assert_eq!(VideoReceiver::with_decoder(VideoCodec::Vp9, Some(&none)).unwrap().decoder_name(), "libvpx");
        assert!(VideoReceiver::with_decoder(VideoCodec::Av1, Some(&none)).is_err(), "nothing decodes AV1 here");
        assert_eq!(decodable(Some(&none)), vec![(VideoCodec::Vp8, Rung::Software), (VideoCodec::Vp9, Rung::Software)]);
    }

    #[test]
    fn a_frame_of_the_wrong_size_is_refused() {
        assert!(I420Frame::new(4, 4, vec![0; 10]).is_err());
        assert!(I420Frame::new(4, 4, vec![0; 24]).is_ok());
    }

    #[test]
    fn an_av1_unit_gets_its_temporal_delimiter() {
        assert_eq!(&with_temporal_delimiter(Bytes::from_static(&[0x32, 0x00]))[..], &[0x12, 0x00, 0x32, 0x00]);
        assert_eq!(&with_temporal_delimiter(Bytes::from_static(&[0x12, 0x00, 0x32, 0x00]))[..], &[0x12, 0x00, 0x32, 0x00]);
    }
}
