//! Video (ARCHITECTURE.md, "Calls", "Video"): VP8, the codec Talk's web client and the HPB's media server use, from
//! libvpx (the reference implementation, BSD), and RTP's VP8 depacketizing from webrtc-rs.
//!
//! Frames are I420 (planar YUV 4:2:0), what cameras on both platforms give or convert to cheaply, and what VP8
//! takes. The platform captures the camera and shows the frames; this module encodes and decodes them.
//!
//! A platform can decode received VP8 itself, on its GPU ([`DecoderFactory`], ARCHITECTURE.md, "Video efficiency"):
//! its pictures stay in GPU memory ([`Picture::Native`]) for it to draw, and libvpx takes over a stream whose
//! hardware decoder fails.

use bytes::Bytes;
use rtc::media::io::sample_builder::SampleBuilder;
use rtc::rtp::codec::vp8::Vp8Packet;
use std::any::Any;
use std::mem::MaybeUninit;
use std::ptr;
use std::sync::Arc;
use std::time::Instant;
use vpx_sys as vpx;

#[derive(Debug, thiserror::Error)]
pub enum VideoError {
    #[error("libvpx: {0}")]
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

    /// The average brightness of the Y plane: a cheap fingerprint for tests.
    pub fn mean_luma(&self) -> f32 {
        let luma = &self.data[..(self.width * self.height) as usize];
        luma.iter().map(|value| *value as f32).sum::<f32>() / luma.len() as f32
    }
}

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

/// A VP8 decoder: libvpx ([`Vp8Decoder`]), or a platform's.
pub trait Vp8Decode: Send {
    /// What decodes, for the log: `libvpx`, or the platform's element (`vavp8dec`).
    fn name(&self) -> &str;
    /// Decodes one encoded frame into the pictures it holds (usually one; none for a frame that is not shown).
    fn decode(&mut self, data: &[u8]) -> Result<Vec<Picture>, VideoError>;
}

/// Makes a platform's VP8 decoder for each received stream, or `None` where it has none that works (then libvpx).
#[derive(Clone)]
pub struct DecoderFactory(Arc<dyn Fn() -> Option<Box<dyn Vp8Decode>> + Send + Sync>);

impl DecoderFactory {
    pub fn new(make: impl Fn() -> Option<Box<dyn Vp8Decode>> + Send + Sync + 'static) -> Self {
        Self(Arc::new(make))
    }

    /// A decoder, or `None` where the platform has none that works.
    pub fn make(&self) -> Option<Box<dyn Vp8Decode>> {
        (self.0)()
    }
}

impl std::fmt::Debug for DecoderFactory {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DecoderFactory")
    }
}

fn check(code: vpx::vpx_codec_err_t, what: &str) -> Result<(), VideoError> {
    if code == vpx::vpx_codec_err_t::VPX_CODEC_OK {
        Ok(())
    } else {
        Err(VideoError::Codec(format!("{what}: {code:?}")))
    }
}

/// An encoded frame.
#[derive(Clone, Debug)]
pub struct EncodedFrame {
    pub data: Vec<u8>,
    pub keyframe: bool,
}

/// VP8 encoding, tuned for calls: real time, constant bit rate, error resilient, a keyframe at least every two
/// seconds so a newcomer or a lost packet recovers soon.
pub struct Vp8Encoder {
    context: Box<vpx::vpx_codec_ctx_t>,
    width: u32,
    height: u32,
    frame_index: i64,
}

// libvpx's context is only touched through `&mut self`, so one thread at a time: sending it, or sharing a
// reference to it (which allows nothing), is sound.
unsafe impl Send for Vp8Encoder {}
unsafe impl Sync for Vp8Encoder {}

impl Vp8Encoder {
    pub fn new(width: u32, height: u32, bitrate_kbps: u32, fps: u32) -> Result<Self, VideoError> {
        unsafe {
            let interface = vpx::vpx_codec_vp8_cx();
            let mut config = MaybeUninit::<vpx::vpx_codec_enc_cfg_t>::uninit();
            check(vpx::vpx_codec_enc_config_default(interface, config.as_mut_ptr(), 0), "default configuration")?;
            let mut config = config.assume_init();
            config.g_w = width;
            config.g_h = height;
            config.g_timebase = vpx::vpx_rational { num: 1, den: fps as i32 };
            config.rc_target_bitrate = bitrate_kbps;
            config.rc_end_usage = vpx::vpx_rc_mode::VPX_CBR;
            config.g_error_resilient = vpx::VPX_ERROR_RESILIENT_DEFAULT;
            config.g_lag_in_frames = 0;
            config.kf_max_dist = fps * 2;
            config.g_threads = std::thread::available_parallelism().map(|count| count.get().min(4) as u32).unwrap_or(1);
            let mut context = Box::new(MaybeUninit::<vpx::vpx_codec_ctx_t>::zeroed().assume_init());
            check(vpx::vpx_codec_enc_init_ver(&mut *context, interface, &config, 0, vpx::VPX_ENCODER_ABI_VERSION as i32), "encoder")?;
            // Fastest real-time speed: a call cannot wait for a better frame.
            vpx::vpx_codec_control_(&mut *context, vpx::vp8e_enc_control_id::VP8E_SET_CPUUSED as i32, 8i32);
            Ok(Self { context, width, height, frame_index: 0 })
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
                return Err(VideoError::Codec("wrapping the frame".into()));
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
}

impl Drop for Vp8Encoder {
    fn drop(&mut self) {
        unsafe {
            vpx::vpx_codec_destroy(&mut *self.context);
        }
    }
}

/// VP8 decoding.
pub struct Vp8Decoder {
    context: Box<vpx::vpx_codec_ctx_t>,
}

unsafe impl Send for Vp8Decoder {}
unsafe impl Sync for Vp8Decoder {}

impl Vp8Decoder {
    pub fn new() -> Result<Self, VideoError> {
        unsafe {
            let mut context = Box::new(MaybeUninit::<vpx::vpx_codec_ctx_t>::zeroed().assume_init());
            check(vpx::vpx_codec_dec_init_ver(&mut *context, vpx::vpx_codec_vp8_dx(), ptr::null(), 0, vpx::VPX_DECODER_ABI_VERSION as i32), "decoder")?;
            Ok(Self { context })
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

impl Vp8Decode for Vp8Decoder {
    fn name(&self) -> &str {
        "libvpx"
    }

    fn decode(&mut self, data: &[u8]) -> Result<Vec<Picture>, VideoError> {
        Ok(Vp8Decoder::decode(self, data)?.into_iter().map(Picture::I420).collect())
    }
}

impl Drop for Vp8Decoder {
    fn drop(&mut self) {
        unsafe {
            vpx::vpx_codec_destroy(&mut *self.context);
        }
    }
}

/// Failures of a platform's decoder on one stream before libvpx takes the stream over.
const PLATFORM_FAILURES: u32 = 3;

/// One remote video stream: RTP packets in, pictures out.
pub struct VideoReceiver {
    builder: SampleBuilder<Vp8Packet>,
    decoder: Box<dyn Vp8Decode>,
    /// Whether the decoder is the platform's, and how often it failed.
    platform: bool,
    failures: u32,
    waiting_for_keyframe: bool,
}

impl VideoReceiver {
    /// A stream decoded by libvpx.
    pub fn new() -> Result<Self, VideoError> {
        Self::with_decoder(None)
    }

    /// A stream decoded by the platform's decoder where `factory` makes one, else by libvpx.
    pub fn with_decoder(factory: Option<&DecoderFactory>) -> Result<Self, VideoError> {
        let (decoder, platform): (Box<dyn Vp8Decode>, bool) = match factory.and_then(DecoderFactory::make) {
            Some(decoder) => (decoder, true),
            None => (Box::new(Vp8Decoder::new()?), false),
        };
        Ok(Self { builder: SampleBuilder::new(128, Vp8Packet::default(), 90_000), decoder, platform, failures: 0, waiting_for_keyframe: true })
    }

    /// What decodes this stream (`libvpx`, or the platform's element).
    pub fn decoder_name(&self) -> &str {
        self.decoder.name()
    }

    /// Whether a keyframe is wanted (none decoded yet, or decoding failed): the runtime asks the sender for one.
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
            // A VP8 keyframe has bit 0 of the first byte clear.
            let keyframe = data.first().is_some_and(|byte| byte & 0x01 == 0);
            if self.waiting_for_keyframe && !keyframe {
                continue;
            }
            match self.decoder.decode(&data) {
                Ok(decoded) => {
                    self.waiting_for_keyframe = false;
                    pictures.extend(decoded);
                }
                Err(_) => {
                    self.waiting_for_keyframe = true;
                    self.platform_failed();
                }
            }
        }
        pictures
    }

    /// A platform's decoder that keeps failing gives the stream to libvpx, from the next keyframe.
    fn platform_failed(&mut self) {
        if !self.platform {
            return;
        }
        self.failures += 1;
        if self.failures >= PLATFORM_FAILURES {
            if let Ok(decoder) = Vp8Decoder::new() {
                self.decoder = Box::new(decoder);
                self.platform = false;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_survive_vp8() {
        let mut encoder = Vp8Encoder::new(320, 240, 500, 30).unwrap();
        let mut decoder = Vp8Decoder::new().unwrap();
        let mut decoded = Vec::new();
        for index in 0..30 {
            let frame = I420Frame::test_pattern(320, 240, index);
            for encoded in encoder.encode(&frame, index == 0).unwrap() {
                if index == 0 {
                    assert!(encoded.keyframe, "the first frame is a keyframe");
                }
                decoded.extend(decoder.decode(&encoded.data).unwrap());
            }
        }
        assert_eq!(decoded.len(), 30);
        let last = decoded.last().unwrap();
        assert_eq!((last.width, last.height), (320, 240));
        let original = I420Frame::test_pattern(320, 240, 29).mean_luma();
        assert!((last.mean_luma() - original).abs() < 12.0, "the picture is close: {} vs {original}", last.mean_luma());
    }

    /// A platform decoder that fails every frame.
    struct Failing;

    impl Vp8Decode for Failing {
        fn name(&self) -> &str {
            "failing"
        }

        fn decode(&mut self, _: &[u8]) -> Result<Vec<Picture>, VideoError> {
            Err(VideoError::Codec("no".into()))
        }
    }

    #[test]
    fn libvpx_takes_over_from_a_platform_decoder_that_keeps_failing() {
        let factory = DecoderFactory::new(|| Some(Box::new(Failing)));
        let mut receiver = VideoReceiver::with_decoder(Some(&factory)).unwrap();
        assert_eq!(receiver.decoder_name(), "failing");
        for _ in 0..PLATFORM_FAILURES {
            assert_eq!(receiver.decoder_name(), "failing");
            receiver.platform_failed();
        }
        assert_eq!(receiver.decoder_name(), "libvpx");
        assert!(VideoReceiver::with_decoder(Some(&DecoderFactory::new(|| None))).unwrap().decoder_name() == "libvpx");
    }

    #[test]
    fn a_frame_of_the_wrong_size_is_refused() {
        assert!(I420Frame::new(4, 4, vec![0; 10]).is_err());
        assert!(I420Frame::new(4, 4, vec![0; 24]).is_ok());
    }
}
