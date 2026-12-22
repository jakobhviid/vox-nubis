//! Sending one video source, the camera or the screen, to links that may each take another codec (ARCHITECTURE.md,
//! "Video efficiency", "Encoder ladder"): one encoder per codec in use, made on the best rung, its bit rate following
//! what the links' receivers report, and a keyframe whenever one of them asks or a link starts on it.
//!
//! When an encoder fails mid-call, the call goes on: links that can move to VP8 (negotiated on every mesh link) do,
//! and the codec is not encoded again in this call; where a link cannot move (the media server's publisher, which
//! negotiated one codec), a software encoder of the same codec takes over.

use super::{EncodedFrame, EncoderFactory, EncoderSettings, I420Frame, VideoEncode, VpxEncoder};
use crate::codecs::{Rung, VideoCodec};
use crate::engine::VideoFeedback;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

/// Frames a second the encoders are made for (the camera's usual rate; the screen comes slower, which only lowers
/// the bit rate it uses).
pub const FPS: u32 = 30;

/// What one link wants of the source for this frame.
#[derive(Clone, Debug)]
pub struct LinkWant {
    pub link: u64,
    /// The codec it sends.
    pub codec: VideoCodec,
    pub feedback: VideoFeedback,
    /// Whether it can move to another codec without renegotiating (one it negotiated besides this one).
    pub can_switch: bool,
}

/// What a frame came to.
#[derive(Default)]
pub struct Encoded {
    /// The frame in each codec in use.
    pub frames: Vec<(VideoCodec, Vec<EncodedFrame>)>,
    /// Codecs that cannot be encoded any more: their links move to another.
    pub failed: Vec<VideoCodec>,
    /// Encoders made for this frame (a codec newly in use, or a rung given up): the codec, the encoder's name, and
    /// whether it is in hardware.
    pub made: Vec<(VideoCodec, String, bool)>,
    /// Encoders that failed on this frame: the codec and why (the next rung, or another codec, took over).
    pub errors: Vec<(VideoCodec, String)>,
}

struct Slot {
    encoder: Box<dyn VideoEncode>,
    rung: Rung,
    settings: EncoderSettings,
    control: BitrateControl,
    /// The links this encoder's stream went to: a link new to it gets a keyframe first.
    links: HashSet<u64>,
}

/// One video source's encoders.
pub struct VideoSource {
    ceiling_kbps: u32,
    factory: Option<EncoderFactory>,
    slots: HashMap<VideoCodec, Slot>,
    /// Codecs whose encoders failed in this call: not tried again.
    failed: HashSet<VideoCodec>,
}

impl VideoSource {
    /// `ceiling_kbps`: the most this source sends (800 for the camera, 1500 for the screen's text).
    pub fn new(ceiling_kbps: u32, factory: Option<EncoderFactory>) -> Self {
        Self { ceiling_kbps, factory, slots: HashMap::new(), failed: HashSet::new() }
    }

    /// The encoder of a codec in use: its name, and whether it is in hardware.
    pub fn encoder(&self, codec: VideoCodec) -> Option<(&str, bool)> {
        self.slots.get(&codec).map(|slot| (slot.encoder.name(), slot.encoder.hardware()))
    }

    /// The bit rate a codec's encoder is at.
    pub fn bitrate(&self, codec: VideoCodec) -> Option<u32> {
        self.slots.get(&codec).map(|slot| slot.control.applied())
    }

    /// Whether a codec's encoders failed in this call.
    pub fn has_failed(&self, codec: VideoCodec) -> bool {
        self.failed.contains(&codec)
    }

    /// Encodes a frame for the links that send this source, each in its codec.
    pub fn push(&mut self, frame: &I420Frame, wants: &[LinkWant], now: Instant) -> Encoded {
        let mut by_codec: BTreeMap<VideoCodec, Vec<&LinkWant>> = BTreeMap::new();
        for want in wants {
            by_codec.entry(want.codec).or_default().push(want);
        }
        // Encoders nobody takes any more go: a hardware encoder holds the GPU's resources.
        self.slots.retain(|codec, _| by_codec.contains_key(codec));
        let mut encoded = Encoded::default();
        for (codec, links) in by_codec {
            if self.failed.contains(&codec) {
                encoded.failed.push(codec);
                continue;
            }
            let can_switch = links.iter().all(|link| link.can_switch);
            let settings = EncoderSettings { width: frame.width, height: frame.height, bitrate_kbps: self.ceiling_kbps, fps: FPS };
            let size_changed = self.slots.get(&codec).is_some_and(|slot| (slot.settings.width, slot.settings.height) != (frame.width, frame.height));
            let mut fresh = false;
            if size_changed || !self.slots.contains_key(&codec) {
                // A new size keeps the rung and the bit rate it had come to.
                let (rung, bitrate) = match self.slots.get(&codec) {
                    Some(slot) => (Some(slot.rung), slot.control.applied()),
                    None => (None, self.ceiling_kbps),
                };
                let settings = EncoderSettings { bitrate_kbps: bitrate, ..settings };
                match self.make(codec, rung, can_switch, &settings) {
                    Some((encoder, rung)) => {
                        encoded.made.push((codec, encoder.name().to_string(), encoder.hardware()));
                        let control = self.slots.remove(&codec).map(|slot| slot.control).unwrap_or_else(|| BitrateControl::new(self.ceiling_kbps));
                        self.slots.insert(codec, Slot { encoder, rung, settings, control, links: HashSet::new() });
                        fresh = true;
                    }
                    None => {
                        self.fail(codec, &mut encoded);
                        continue;
                    }
                }
            }
            let slot = self.slots.get_mut(&codec).expect("made above");
            let keyframe = fresh || links.iter().any(|link| link.feedback.keyframe || !slot.links.contains(&link.link));
            slot.links = links.iter().map(|link| link.link).collect();
            let remb = links.iter().filter_map(|link| link.feedback.remb_kbps).min();
            let loss = links.iter().filter_map(|link| link.feedback.loss).reduce(f32::max);
            if let Some(kbps) = slot.control.update(now, remb, loss) {
                slot.encoder.set_bitrate(kbps);
            }
            match slot.encoder.encode(frame, keyframe) {
                Ok(frames) => encoded.frames.push((codec, frames)),
                Err(error) => {
                    encoded.errors.push((codec, error.to_string()));
                    // The next rung: software of the same codec where the links cannot move, else another codec.
                    let (rung, settings) = (slot.rung, EncoderSettings { bitrate_kbps: slot.control.applied(), ..slot.settings });
                    let next = (rung == Rung::Hardware && !can_switch).then(|| self.software(codec, &settings)).flatten();
                    match next {
                        Some(mut encoder) => {
                            encoded.made.push((codec, encoder.name().to_string(), encoder.hardware()));
                            if let Ok(frames) = encoder.encode(frame, true) {
                                encoded.frames.push((codec, frames));
                            }
                            let slot = self.slots.get_mut(&codec).expect("still there");
                            slot.encoder = encoder;
                            slot.rung = Rung::Software;
                        }
                        None => self.fail(codec, &mut encoded),
                    }
                }
            }
        }
        encoded
    }

    /// Gives a codec up for this call; VP8, the baseline, is made anew on the next frame instead.
    fn fail(&mut self, codec: VideoCodec, encoded: &mut Encoded) {
        self.slots.remove(&codec);
        if codec != VideoCodec::Vp8 {
            self.failed.insert(codec);
            encoded.failed.push(codec);
        }
    }

    /// An encoder for `codec`: on `rung` where given (a new size), else the best there is, hardware first. Software
    /// only for VP8 (libvpx), for what the platform lists as its best (the debug override chose it), or where the
    /// links cannot move to another codec.
    fn make(&self, codec: VideoCodec, rung: Option<Rung>, can_switch: bool, settings: &EncoderSettings) -> Option<(Box<dyn VideoEncode>, Rung)> {
        let listed = self.factory.as_ref().and_then(|factory| factory.codecs().iter().find(|(known, _)| *known == codec).map(|(_, rung)| *rung));
        let hardware = rung != Some(Rung::Software) && listed == Some(Rung::Hardware);
        if hardware {
            if let Some(encoder) = self.factory.as_ref().and_then(|factory| factory.make(codec, Rung::Hardware, settings)) {
                return Some((encoder, Rung::Hardware));
            }
        }
        let software_allowed = codec == VideoCodec::Vp8 || listed == Some(Rung::Software) || !can_switch || rung == Some(Rung::Software) || (!hardware && codec == VideoCodec::Vp9);
        if !software_allowed {
            return None;
        }
        self.software(codec, settings).map(|encoder| (encoder, Rung::Software))
    }

    /// A software encoder: libvpx for VP8 and VP9, the platform's for the others.
    fn software(&self, codec: VideoCodec, settings: &EncoderSettings) -> Option<Box<dyn VideoEncode>> {
        if matches!(codec, VideoCodec::Vp8 | VideoCodec::Vp9) {
            return VpxEncoder::new(codec, settings).ok().map(|encoder| Box::new(encoder) as Box<dyn VideoEncode>);
        }
        self.factory.as_ref().and_then(|factory| factory.make(codec, Rung::Software, settings))
    }
}

/// The least a stream is sent at, however bad the link: below it the picture is not worth its packets.
const LEAST_KBPS: u32 = 150;
/// The bit rate changes at most this often, and only by this much or more, so an encoder is not retuned on every
/// report.
const CHANGE_INTERVAL: Duration = Duration::from_secs(1);
const CHANGE_STEP: f64 = 0.1;

/// A stream's bit rate: at most its ceiling and what the receivers estimate they can take (REMB, which the media
/// server sends), lowered while they report losses and raised again slowly while they report none (the
/// loss-based half of Google's congestion control).
#[derive(Clone, Debug)]
pub struct BitrateControl {
    ceiling: u32,
    estimate: f64,
    remb: Option<u32>,
    applied: u32,
    changed: Option<Instant>,
}

impl BitrateControl {
    pub fn new(ceiling_kbps: u32) -> Self {
        Self { ceiling: ceiling_kbps, estimate: ceiling_kbps as f64, remb: None, applied: ceiling_kbps, changed: None }
    }

    /// The bit rate the encoder is at.
    pub fn applied(&self) -> u32 {
        self.applied
    }

    /// What the receivers reported since the last frame: the lowest estimate (kbit/s), the highest fraction lost.
    /// Returns the bit rate to set, when it should change.
    pub fn update(&mut self, now: Instant, remb_kbps: Option<u32>, loss: Option<f32>) -> Option<u32> {
        if remb_kbps.is_some() {
            self.remb = remb_kbps;
        }
        if let Some(loss) = loss {
            if loss > 0.10 {
                self.estimate *= 1.0 - 0.5 * loss as f64;
            } else if loss < 0.02 {
                self.estimate *= 1.08;
            }
            self.estimate = self.estimate.clamp(LEAST_KBPS as f64, self.ceiling as f64);
        }
        let target = (self.estimate.round() as u32).min(self.remb.unwrap_or(u32::MAX)).min(self.ceiling).max(LEAST_KBPS);
        let step = (target as f64 - self.applied as f64).abs() / self.applied as f64;
        let due = self.changed.is_none_or(|changed| now.duration_since(changed) >= CHANGE_INTERVAL);
        if step < CHANGE_STEP || !due {
            return None;
        }
        self.applied = target;
        self.changed = Some(now);
        Some(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::VideoError;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    #[test]
    fn the_bit_rate_follows_the_receivers() {
        let start = Instant::now();
        let mut control = BitrateControl::new(800);
        assert_eq!(control.update(start, None, Some(0.0)), None, "no lower than the ceiling");
        // The media server's estimate ramps up from a quarter (Janus does so).
        assert_eq!(control.update(start, Some(200), None), Some(200));
        assert_eq!(control.update(start + Duration::from_millis(500), Some(400), None), None, "at most once a second");
        assert_eq!(control.update(start + Duration::from_secs(1), None, None), Some(400), "the latest estimate holds");
        assert_eq!(control.update(start + Duration::from_secs(2), Some(1000), None), Some(800), "never above the ceiling");
        // A fifth lost: down by a tenth each report, then back up slowly once nothing is lost.
        let mut at = start + Duration::from_secs(3);
        let lossy = control.update(at, None, Some(0.2)).unwrap();
        assert_eq!(lossy, 720);
        for _ in 0..5 {
            at += Duration::from_secs(1);
            control.update(at, None, Some(0.2));
        }
        assert!(control.applied() < 500, "{}", control.applied());
        let low = control.applied();
        at += Duration::from_secs(1);
        assert_eq!(control.update(at, None, Some(0.05)), None, "a little loss holds it");
        for _ in 0..30 {
            at += Duration::from_secs(1);
            control.update(at, None, Some(0.0));
        }
        assert!(control.applied() > low && control.applied() <= 800);
        for _ in 0..100 {
            at += Duration::from_secs(1);
            control.update(at, None, Some(0.9));
        }
        assert_eq!(control.applied(), LEAST_KBPS);
    }

    /// A hardware encoder that fails once `broken` is set.
    struct Breakable {
        inner: VpxEncoder,
        broken: Arc<AtomicBool>,
    }

    impl VideoEncode for Breakable {
        fn codec(&self) -> VideoCodec {
            self.inner.codec
        }

        fn name(&self) -> &str {
            "breakable"
        }

        fn hardware(&self) -> bool {
            true
        }

        fn encode(&mut self, frame: &I420Frame, keyframe: bool) -> Result<Vec<EncodedFrame>, VideoError> {
            if self.broken.load(Ordering::Relaxed) {
                return Err(VideoError::Codec("the GPU went away".into()));
            }
            self.inner.encode(frame, keyframe)
        }

        fn set_bitrate(&mut self, kbps: u32) -> bool {
            self.inner.set_bitrate(kbps)
        }
    }

    fn factory(broken: Arc<AtomicBool>) -> EncoderFactory {
        EncoderFactory::new(vec![(VideoCodec::Vp9, Rung::Hardware)], move |codec, rung, settings| {
            (rung == Rung::Hardware && !broken.load(Ordering::Relaxed)).then(|| Box::new(Breakable { inner: VpxEncoder::new(codec, settings).unwrap(), broken: broken.clone() }) as Box<dyn VideoEncode>)
        })
    }

    fn want(link: u64, codec: VideoCodec, can_switch: bool) -> LinkWant {
        LinkWant { link, codec, feedback: VideoFeedback::default(), can_switch }
    }

    #[test]
    fn each_codec_has_its_encoder_and_a_newcomer_gets_a_keyframe() {
        let broken = Arc::new(AtomicBool::new(false));
        let mut source = VideoSource::new(800, Some(factory(broken)));
        let now = Instant::now();
        let frame = I420Frame::test_pattern(320, 240, 0);
        let first = source.push(&frame, &[want(1, VideoCodec::Vp9, true), want(2, VideoCodec::Vp8, true)], now);
        assert_eq!(first.made.len(), 2);
        assert_eq!(source.encoder(VideoCodec::Vp9), Some(("breakable", true)));
        assert_eq!(source.encoder(VideoCodec::Vp8), Some(("libvpx", false)));
        assert!(first.frames.iter().all(|(_, frames)| frames[0].keyframe));
        let second = source.push(&I420Frame::test_pattern(320, 240, 1), &[want(1, VideoCodec::Vp9, true)], now);
        assert!(!second.frames[0].1[0].keyframe);
        assert_eq!(source.encoder(VideoCodec::Vp8), None, "nobody takes VP8 any more");
        let third = source.push(&I420Frame::test_pattern(320, 240, 2), &[want(1, VideoCodec::Vp9, true), want(3, VideoCodec::Vp9, true)], now);
        assert!(third.made.is_empty());
        assert!(third.frames[0].1[0].keyframe, "link 3 starts on a keyframe");
        let mut asking = want(1, VideoCodec::Vp9, true);
        asking.feedback.keyframe = true;
        assert!(source.push(&I420Frame::test_pattern(320, 240, 3), &[asking], now).frames[0].1[0].keyframe, "asked for");
        let resized = source.push(&I420Frame::test_pattern(640, 360, 4), &[want(1, VideoCodec::Vp9, true)], now);
        assert_eq!(resized.made.len(), 1);
        assert!(resized.frames[0].1[0].keyframe);
    }

    #[test]
    fn a_failing_hardware_encoder_gives_way() {
        let now = Instant::now();
        // Links that can move: the codec is given up, and they move to VP8.
        let broken = Arc::new(AtomicBool::new(false));
        let mut source = VideoSource::new(800, Some(factory(broken.clone())));
        source.push(&I420Frame::test_pattern(320, 240, 0), &[want(1, VideoCodec::Vp9, true)], now);
        broken.store(true, Ordering::Relaxed);
        let failed = source.push(&I420Frame::test_pattern(320, 240, 1), &[want(1, VideoCodec::Vp9, true)], now);
        assert_eq!(failed.failed, vec![VideoCodec::Vp9]);
        assert!(failed.frames.is_empty());
        assert!(source.has_failed(VideoCodec::Vp9));
        let moved = source.push(&I420Frame::test_pattern(320, 240, 2), &[want(1, VideoCodec::Vp8, true)], now);
        assert!(moved.frames[0].1[0].keyframe);
        // A link that cannot move (the media server's publisher): libvpx's VP9 takes over at once.
        let broken = Arc::new(AtomicBool::new(false));
        let mut source = VideoSource::new(800, Some(factory(broken.clone())));
        source.push(&I420Frame::test_pattern(320, 240, 0), &[want(1, VideoCodec::Vp9, false)], now);
        broken.store(true, Ordering::Relaxed);
        let taken_over = source.push(&I420Frame::test_pattern(320, 240, 1), &[want(1, VideoCodec::Vp9, false)], now);
        assert!(taken_over.failed.is_empty());
        assert_eq!(taken_over.made, vec![(VideoCodec::Vp9, "libvpx".to_string(), false)]);
        assert!(taken_over.frames[0].1[0].keyframe, "the frame is not lost");
        // Without hardware from the start, VP9 is not encoded in software for links that can take VP8.
        let mut source = VideoSource::new(800, Some(factory(broken)));
        assert_eq!(source.push(&I420Frame::test_pattern(320, 240, 0), &[want(1, VideoCodec::Av1, true)], now).failed, vec![VideoCodec::Av1]);
    }
}
