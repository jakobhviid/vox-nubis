//! What a platform's probe tries each candidate encoder and decoder with, the same on every platform
//! (ARCHITECTURE.md, "Video efficiency", "The capability probe"): an encoder encodes twenty test pictures as a call
//! would and must make a keyframe first and another when asked, with frames enough after it to show one that goes
//! wrong there; a decoder decodes a tiny keyframe of its codec kept here (128x96, black). Linux's probe runs its
//! GStreamer elements through them, the Mac's bridge its VideoToolbox sessions.

use super::{I420Frame, Picture, VideoDecode, VideoEncode};
use crate::codecs::VideoCodec;

/// The test pictures' size: small, and a size every encoder takes.
pub const TEST_WIDTH: u32 = 320;
pub const TEST_HEIGHT: u32 = 240;
/// How many test pictures an encoder gets, and the one a keyframe is asked for at.
pub const TEST_FRAMES: u32 = 20;
pub const KEYFRAME_ASKED_AT: u32 = 4;

/// The codec's test keyframe: 128x96, black, as GStreamer's `vp8enc`, `vp9enc`, `av1enc` (with `av1parse`, as an
/// OBU stream) and `openh264enc` (with `h264parse`, as an Annex B byte stream) wrote it.
pub fn test_keyframe(codec: VideoCodec) -> &'static [u8] {
    match codec {
        VideoCodec::Vp8 => &VP8_KEYFRAME,
        VideoCodec::Vp9 => &VP9_KEYFRAME,
        VideoCodec::Av1 => &AV1_KEYFRAME,
        VideoCodec::H264 => &H264_KEYFRAME,
    }
}

/// Tries an encoder as a call uses it: [`TEST_FRAMES`] pictures of [`TEST_WIDTH`] by [`TEST_HEIGHT`], a keyframe asked
/// for at [`KEYFRAME_ASKED_AT`]. What it did, or why it fails.
pub fn check_encoder(encoder: &mut dyn VideoEncode) -> Result<String, String> {
    let codec = encoder.codec();
    let mut keyframes = Vec::new();
    let mut count = 0;
    for index in 0..TEST_FRAMES {
        let frames = encoder.encode(&I420Frame::test_pattern(TEST_WIDTH, TEST_HEIGHT, index), index == KEYFRAME_ASKED_AT).map_err(|error| error.to_string())?;
        for frame in frames {
            if frame.keyframe && codec.is_keyframe(&frame.data) {
                keyframes.push(count);
            }
            count += 1;
        }
    }
    if keyframes.first() != Some(&0) {
        Err(format!("{count} frames, no keyframe first"))
    } else if !keyframes.iter().any(|at| (KEYFRAME_ASKED_AT..=KEYFRAME_ASKED_AT + 1).contains(at)) {
        Err(format!("no keyframe when asked (keyframes at {keyframes:?})"))
    } else {
        Ok(format!("{count} frames, keyframes on request"))
    }
}

/// Tries a decoder on its codec's test keyframe: it must give a picture of the keyframe's size.
pub fn check_decoder(decoder: &mut dyn VideoDecode) -> Result<String, String> {
    let pictures = decoder.decode(test_keyframe(decoder.codec())).map_err(|error| error.to_string())?;
    match pictures.first() {
        Some(picture) if (picture.width(), picture.height()) == (128, 96) => Ok(format!("a {}x{} picture", picture.width(), picture.height())),
        Some(picture) => Err(format!("a picture of {}x{}, not 128x96", picture.width(), picture.height())),
        None => Err("no picture".to_string()),
    }
}

/// A decoded picture's kind, for the probe's line.
pub fn describe(picture: &Picture) -> &'static str {
    match picture {
        Picture::I420(_) => "memory",
        Picture::Native(_) => "the platform's",
    }
}

const VP8_KEYFRAME: [u8; 52] = [
    0xb0, 0x04, 0x00, 0x9d, 0x01, 0x2a, 0x80, 0x00, 0x60, 0x00, 0x00, 0x47, 0x08, 0x85, 0x85, 0x88, 0x85, 0x84, 0x88, 0x02, 0x02, 0x00, 0x06, 0x2e, 0x13, 0xe0,
    0x86, 0xba, 0xb3, 0x9c, 0x82, 0x1a, 0xea, 0xce, 0x72, 0x08, 0x6b, 0xab, 0x39, 0xc8, 0x21, 0xae, 0xac, 0xe7, 0x20, 0x28, 0x00, 0xfe, 0xff, 0xab, 0x50, 0x80,
];
const VP9_KEYFRAME: [u8; 33] = [
    0x82, 0x49, 0x83, 0x42, 0x20, 0x07, 0xf0, 0x05, 0xf6, 0x00, 0x38, 0x24, 0x1c, 0x18, 0x42, 0x00, 0x00, 0x30, 0x60, 0x00, 0x00, 0x67, 0x3f, 0xff, 0xff, 0x59,
    0xaf, 0x11, 0x3b, 0xb8, 0xa6, 0xd8, 0x80,
];
const AV1_KEYFRAME: [u8; 36] = [
    0x12, 0x00, 0x0a, 0x0b, 0x00, 0x00, 0x00, 0x03, 0x37, 0xfb, 0xfc, 0x0d, 0xaf, 0x90, 0x04, 0x32, 0x13, 0x10, 0x80, 0x80, 0x01, 0x00, 0x00, 0xb4, 0x51, 0xb4,
    0xf0, 0xa1, 0xf1, 0x97, 0xe0, 0x13, 0x25, 0xc6, 0xfb, 0x56,
];
const H264_KEYFRAME: [u8; 87] = [
    0x00, 0x00, 0x00, 0x01, 0x09, 0xf0, 0x00, 0x00, 0x00, 0x01, 0x67, 0x42, 0xd0, 0x0b, 0x8c, 0x68, 0x20, 0xd2, 0x01, 0xe1, 0x10, 0x8d, 0x40, 0x00, 0x00, 0x00,
    0x01, 0x68, 0xce, 0x3c, 0x80, 0x00, 0x00, 0x00, 0x01, 0x65, 0xb8, 0x00, 0x04, 0x13, 0xff, 0xff, 0xe1, 0xe8, 0xa0, 0x00, 0x20, 0x2f, 0xe4, 0xe4, 0xe4, 0xe4,
    0xe4, 0xe4, 0xe4, 0xea, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae, 0xba, 0xeb, 0xae,
    0xba, 0xeb, 0xa9, 0x2b, 0xae, 0xba, 0xeb, 0xae, 0xbc,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::video::{VpxDecoder, VpxEncoder, EncoderSettings};

    #[test]
    fn libvpx_passes_the_probes_checks() {
        let settings = EncoderSettings { width: TEST_WIDTH, height: TEST_HEIGHT, bitrate_kbps: 600, fps: 30 };
        for codec in [VideoCodec::Vp8, VideoCodec::Vp9] {
            let mut encoder = VpxEncoder::new(codec, &settings).unwrap();
            assert!(check_encoder(&mut encoder).is_ok(), "{codec} encodes");
            let mut decoder = VpxDecoder::new(codec).unwrap();
            assert_eq!(check_decoder(&mut decoder), Ok("a 128x96 picture".to_string()), "{codec} decodes");
        }
    }

    #[test]
    fn the_h264_keyframe_is_one() {
        assert!(VideoCodec::H264.is_keyframe(test_keyframe(VideoCodec::H264)));
        assert!(VideoCodec::Vp8.is_keyframe(test_keyframe(VideoCodec::Vp8)));
    }
}
