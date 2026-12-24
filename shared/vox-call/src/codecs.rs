//! The video codecs a call can use, and which it offers (ARCHITECTURE.md, "Video efficiency"): AV1, VP9, H.264
//! and VP8, in that order of preference, each only where this machine can encode it at a sane cost (a working
//! hardware encoder, or VP8 in software) and decode it. VP8 is always among them: it is Talk's baseline, which
//! every Talk client has.
//!
//! Here is what does not need a codec library: the codecs' SDP (payload types, format parameters), reading which
//! codecs a description holds, telling a keyframe from the bitstream, and the RTP payloaders and depacketizers
//! (webrtc-rs's, and a VP9 payloader of our own). [`CodecPlan`] is the choice of codecs, as a pure function of what
//! the platform can encode and decode.

use bytes::{BufMut, Bytes, BytesMut};
use rtc::peer_connection::configuration::media_engine::{MIME_TYPE_AV1, MIME_TYPE_H264, MIME_TYPE_VP8, MIME_TYPE_VP9};
use rtc::rtp::packetizer::{Depacketizer, Payloader};
use rtc::rtp_transceiver::rtp_sender::{RTCRtpCodec, RTCRtpCodecParameters};

/// A video codec Vox Nubis can negotiate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum VideoCodec {
    Av1,
    Vp9,
    H264,
    Vp8,
}

impl VideoCodec {
    /// Every codec, best first: the order of preference.
    pub const PREFERENCE: [VideoCodec; 4] = [VideoCodec::Av1, VideoCodec::Vp9, VideoCodec::H264, VideoCodec::Vp8];

    /// Its name for people and the log: `AV1`, `VP9`, `H.264`, `VP8`.
    pub fn name(self) -> &'static str {
        match self {
            VideoCodec::Av1 => "AV1",
            VideoCodec::Vp9 => "VP9",
            VideoCodec::H264 => "H.264",
            VideoCodec::Vp8 => "VP8",
        }
    }

    /// Its name in `VOX_NUBIS_CODECS` and in the HPB's `videocodec`: `av1`, `vp9`, `h264`, `vp8`.
    pub fn token(self) -> &'static str {
        match self {
            VideoCodec::Av1 => "av1",
            VideoCodec::Vp9 => "vp9",
            VideoCodec::H264 => "h264",
            VideoCodec::Vp8 => "vp8",
        }
    }

    pub fn from_token(token: &str) -> Option<Self> {
        Self::PREFERENCE.into_iter().find(|codec| codec.token().eq_ignore_ascii_case(token.trim()) || (token.trim().eq_ignore_ascii_case("h.264") && *codec == VideoCodec::H264))
    }

    pub fn mime_type(self) -> &'static str {
        match self {
            VideoCodec::Av1 => MIME_TYPE_AV1,
            VideoCodec::Vp9 => MIME_TYPE_VP9,
            VideoCodec::H264 => MIME_TYPE_H264,
            VideoCodec::Vp8 => MIME_TYPE_VP8,
        }
    }

    /// The payload type this client gives it in its offers. An answer takes the offer's, so these only need to
    /// differ from each other (and from Opus's 111); they are the ones Chromium uses where it can.
    pub fn payload_type(self) -> u8 {
        match self {
            VideoCodec::Vp8 => 96,
            VideoCodec::Vp9 => 98,
            VideoCodec::H264 => 102,
            VideoCodec::Av1 => 45,
        }
    }

    /// The format parameters offered: VP9's profile 0 and AV1's main profile (8-bit 4:2:0, what cameras give);
    /// H.264's constrained baseline, level 3.1, in packetization mode 1 (fragmented NAL units), as browsers offer it.
    pub fn sdp_fmtp(self) -> &'static str {
        match self {
            VideoCodec::Vp8 => "",
            VideoCodec::Vp9 => "profile-id=0",
            VideoCodec::Av1 => "level-idx=5;profile=0;tier=0",
            VideoCodec::H264 => "level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42e01f",
        }
    }

    /// The codec as webrtc-rs registers it.
    pub fn rtp_codec(self) -> RTCRtpCodecParameters {
        RTCRtpCodecParameters {
            rtp_codec: RTCRtpCodec { mime_type: self.mime_type().to_owned(), clock_rate: 90_000, channels: 0, sdp_fmtp_line: self.sdp_fmtp().to_owned(), rtcp_feedback: vec![] },
            payload_type: self.payload_type(),
        }
    }

    /// The codec a description's format is, where it is one this client can take: `subtype` from `a=rtpmap`
    /// (`VP9`), `fmtp` from `a=fmtp`. VP9 only in profile 0, AV1 only in profile 0, H.264 only in the baseline
    /// profiles with packetization mode 1 (what OpenH264 and the hardware's baseline encoders write, and what they
    /// decode).
    pub fn from_format(subtype: &str, fmtp: &str) -> Option<Self> {
        let parameter = |name: &str| {
            fmtp.split(';').find_map(|pair| {
                let (key, value) = pair.trim().split_once('=')?;
                key.trim().eq_ignore_ascii_case(name).then(|| value.trim().to_ascii_lowercase())
            })
        };
        match subtype.to_ascii_uppercase().as_str() {
            "VP8" => Some(VideoCodec::Vp8),
            "VP9" => parameter("profile-id").is_none_or(|profile| profile == "0").then_some(VideoCodec::Vp9),
            "AV1" => parameter("profile").is_none_or(|profile| profile == "0").then_some(VideoCodec::Av1),
            "H264" => {
                let mode = parameter("packetization-mode").is_some_and(|mode| mode == "1");
                let baseline = parameter("profile-level-id").is_some_and(|id| id.len() == 6 && id.starts_with("42"));
                (mode && baseline).then_some(VideoCodec::H264)
            }
            _ => None,
        }
    }

    /// Whether an encoded frame (as the depacketizer gives it) can be decoded on its own.
    pub fn is_keyframe(self, frame: &[u8]) -> bool {
        match self {
            // RFC 6386, 9.1: bit 0 of the first byte clear.
            VideoCodec::Vp8 => frame.first().is_some_and(|byte| byte & 0x01 == 0),
            VideoCodec::Vp9 => vp9_header(frame).is_some_and(|header| header.keyframe),
            VideoCodec::Av1 => av1_has_sequence_header(frame),
            VideoCodec::H264 => h264_nal_types(frame).any(|kind| kind == 5),
        }
    }

    /// The RTP payloader for frames of this codec: webrtc-rs's, but VP9's is ours ([`Vp9Payloader`]).
    pub fn payloader(self) -> Box<dyn Payloader> {
        match self {
            VideoCodec::Vp8 => {
                let mut payloader = rtc::rtp::codec::vp8::Vp8Payloader::default();
                payloader.enable_picture_id = true;
                Box::new(payloader)
            }
            VideoCodec::Vp9 => Box::<Vp9Payloader>::default(),
            VideoCodec::Av1 => Box::<rtc::rtp::codec::av1::Av1Payloader>::default(),
            VideoCodec::H264 => Box::<rtc::rtp::codec::h264::H264Payloader>::default(),
        }
    }
}

impl std::fmt::Display for VideoCodec {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.name())
    }
}

/// A list of codecs from `VOX_NUBIS_CODECS` (`vp9,vp8`): unknown names are left out.
pub fn parse_codecs(list: &str) -> Vec<VideoCodec> {
    let mut codecs = Vec::new();
    for codec in list.split(',').filter_map(VideoCodec::from_token) {
        if !codecs.contains(&codec) {
            codecs.push(codec);
        }
    }
    codecs
}

/// `VOX_NUBIS_CODECS`, the debug override of the codecs offered, if set to anything known.
pub fn codecs_from_env() -> Option<Vec<VideoCodec>> {
    let codecs = parse_codecs(&std::env::var("VOX_NUBIS_CODECS").ok()?);
    (!codecs.is_empty()).then_some(codecs)
}

/// One format of a description's video section: its payload type, and the codec it is where this client takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VideoFormat {
    pub payload_type: u8,
    pub codec: Option<VideoCodec>,
}

/// The formats of a description's first video section, in its order (the describing side's preference).
pub fn video_formats(sdp: &str) -> Vec<VideoFormat> {
    let mut in_video = false;
    let mut order: Vec<u8> = Vec::new();
    let mut rtpmap: Vec<(u8, String)> = Vec::new();
    let mut fmtp: Vec<(u8, String)> = Vec::new();
    for line in sdp.lines().map(str::trim) {
        if let Some(media) = line.strip_prefix("m=") {
            if in_video {
                break;
            }
            let mut fields = media.split_whitespace();
            in_video = fields.next() == Some("video");
            if in_video {
                order = fields.skip(2).filter_map(|field| field.parse().ok()).collect();
            }
            continue;
        }
        if !in_video {
            continue;
        }
        if let Some(rest) = line.strip_prefix("a=rtpmap:") {
            if let Some((payload_type, encoding)) = rest.split_once(' ') {
                if let Ok(payload_type) = payload_type.parse() {
                    rtpmap.push((payload_type, encoding.split('/').next().unwrap_or_default().to_string()));
                }
            }
        } else if let Some(rest) = line.strip_prefix("a=fmtp:") {
            if let Some((payload_type, parameters)) = rest.split_once(' ') {
                if let Ok(payload_type) = payload_type.parse() {
                    fmtp.push((payload_type, parameters.to_string()));
                }
            }
        }
    }
    order
        .into_iter()
        .map(|payload_type| {
            let subtype = rtpmap.iter().find(|(known, _)| *known == payload_type).map(|(_, subtype)| subtype.as_str());
            let parameters = fmtp.iter().find(|(known, _)| *known == payload_type).map(|(_, parameters)| parameters.as_str()).unwrap_or_default();
            VideoFormat { payload_type, codec: subtype.and_then(|subtype| VideoCodec::from_format(subtype, parameters)) }
        })
        .collect()
}

/// Whether a description's first video section is rejected (port 0) or missing.
pub fn video_rejected(sdp: &str) -> bool {
    !sdp.lines().map(str::trim).any(|line| line.starts_with("m=video ") && !line.starts_with("m=video 0 "))
}

/// The codec to send on a link: the first of `ours` (best first) that the other side's description `remote` takes,
/// with the payload type that side gave it. The other side decodes any codec it listed, so the choice is ours: the
/// one this machine encodes best.
pub fn send_codec(ours: &[VideoCodec], remote: &[VideoFormat]) -> Option<(VideoCodec, u8)> {
    ours.iter().find_map(|codec| remote.iter().find(|format| format.codec == Some(*codec)).map(|format| (*codec, format.payload_type)))
}

/// How a codec is encoded or decoded here: in hardware, or in software.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rung {
    Hardware,
    Software,
}

/// The codecs a call offers, by kind of connection (ARCHITECTURE.md, "Video efficiency", "Codec choice").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodecPlan {
    /// Connections that send this client's video (a mesh's, the media server's publisher): codecs this machine
    /// encodes at a sane cost and decodes, best first, VP8 last.
    pub send: Vec<VideoCodec>,
    /// Connections that only receive: every codec this machine decodes, those it decodes in hardware first, then
    /// VP8, then the rest in software.
    pub receive: Vec<VideoCodec>,
    /// The media server's publisher: the codecs asked of the HPB (its `videocodec`); VP8 alone unless forced.
    pub publish: Vec<VideoCodec>,
}

impl Default for CodecPlan {
    /// VP8 alone, both ways: what libvpx gives everywhere.
    fn default() -> Self {
        Self { send: vec![VideoCodec::Vp8], receive: vec![VideoCodec::Vp8], publish: vec![VideoCodec::Vp8] }
    }
}

impl CodecPlan {
    /// The plan from what this machine encodes and decodes (each codec's best rung; VP8 both ways always, libvpx
    /// being linked in), and the codecs `forced` by `VOX_NUBIS_CODECS`, which take any rung, software included, in
    /// their order (VP8 kept last when left out).
    ///
    /// Without `forced`: a codec is sent only where it is encoded in hardware (AV1 and VP9 in software cost a laptop
    /// far more than VP8, and H.264 in software, OpenH264, no less), and decoded. Through the HPB only VP8 is
    /// published: one publisher stream goes to every subscriber, and only VP8 is known to be decoded by all of
    /// Talk's clients.
    pub fn choose(encoders: &[(VideoCodec, Rung)], decoders: &[(VideoCodec, Rung)], forced: Option<&[VideoCodec]>) -> Self {
        let encodes = |codec: VideoCodec| codec == VideoCodec::Vp8 || encoders.iter().any(|(known, _)| *known == codec);
        let encodes_in_hardware = |codec: VideoCodec| encoders.iter().any(|(known, rung)| *known == codec && *rung == Rung::Hardware);
        let decoder = |codec: VideoCodec| if codec == VideoCodec::Vp8 { Some(decoders.iter().find(|(known, _)| *known == codec).map_or(Rung::Software, |(_, rung)| *rung)) } else { decoders.iter().find(|(known, _)| *known == codec).map(|(_, rung)| *rung) };
        let with_vp8 = |mut codecs: Vec<VideoCodec>| {
            codecs.retain(|codec| *codec != VideoCodec::Vp8);
            codecs.push(VideoCodec::Vp8);
            codecs
        };
        let send = match forced {
            Some(forced) => with_vp8(forced.iter().copied().filter(|codec| encodes(*codec) && decoder(*codec).is_some()).collect()),
            None => with_vp8(VideoCodec::PREFERENCE.into_iter().filter(|codec| encodes_in_hardware(*codec) && decoder(*codec).is_some()).collect()),
        };
        let decodable: Vec<VideoCodec> = VideoCodec::PREFERENCE.into_iter().filter(|codec| decoder(*codec).is_some()).collect();
        let mut receive: Vec<VideoCodec> = match forced {
            Some(_) => send.iter().copied().filter(|codec| *codec != VideoCodec::Vp8).collect(),
            None => decodable.iter().copied().filter(|codec| *codec != VideoCodec::Vp8 && decoder(*codec) == Some(Rung::Hardware)).collect(),
        };
        receive.push(VideoCodec::Vp8);
        for codec in decodable {
            if !receive.contains(&codec) {
                receive.push(codec);
            }
        }
        let publish = match forced {
            Some(_) => send.clone(),
            None => vec![VideoCodec::Vp8],
        };
        Self { send, receive, publish }
    }
}

/// The VP9 RTP payloader (RFC 9628) in non-flexible mode, as Chromium sends a stream without layers: a picture id
/// on every packet, the P bit on frames that refer to earlier ones (so a receiver can tell a lost reference), and on
/// keyframes the scalability structure with the picture's size. webrtc-rs's own marks every frame as independent,
/// which a receiver cannot recover from after a loss without waiting for the next periodic keyframe.
#[derive(Clone, Debug, Default)]
pub struct Vp9Payloader {
    picture_id: Option<u16>,
}

impl Payloader for Vp9Payloader {
    fn payload(&mut self, mtu: usize, payload: &Bytes) -> rtc::shared::error::Result<Vec<Bytes>> {
        if payload.is_empty() || mtu <= 12 {
            return Ok(Vec::new());
        }
        let picture_id = *self.picture_id.get_or_insert_with(|| {
            let mut bytes = [0u8; 2];
            let _ = getrandom::fill(&mut bytes);
            u16::from_le_bytes(bytes) & 0x7fff
        });
        let header = vp9_header(payload);
        let keyframe = header.is_some_and(|header| header.keyframe);
        let size = header.and_then(|header| header.size);
        let mut payloads = Vec::new();
        let mut offset = 0;
        while offset < payload.len() {
            let first = offset == 0;
            let structure = first && keyframe && size.is_some();
            let descriptor = 3 + if structure { 5 } else { 0 };
            let room = mtu.saturating_sub(descriptor).max(1);
            let end = (offset + room).min(payload.len());
            let mut packet = BytesMut::with_capacity(descriptor + end - offset);
            // I, P, L, F, B, E, V, Z.
            let mut flags = 0x80;
            if !keyframe {
                flags |= 0x40;
            }
            if first {
                flags |= 0x08;
            }
            if end == payload.len() {
                flags |= 0x04;
            }
            if structure {
                flags |= 0x02;
            }
            packet.put_u8(flags);
            packet.put_u16(0x8000 | picture_id);
            if let (true, Some((width, height))) = (structure, size) {
                // N_S 0 (one spatial layer), Y (its size follows), G 0 (no picture group description).
                packet.put_u8(0x10);
                packet.put_u16(width);
                packet.put_u16(height);
            }
            packet.put_slice(&payload[offset..end]);
            payloads.push(packet.freeze());
            offset = end;
        }
        self.picture_id = Some((picture_id + 1) & 0x7fff);
        Ok(payloads)
    }

    fn clone_to(&self) -> Box<dyn Payloader> {
        Box::new(self.clone())
    }
}

/// What a VP9 frame's uncompressed header says (VP9 bitstream specification, 6.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vp9Header {
    pub keyframe: bool,
    /// A keyframe's width and height, where its header could be read that far.
    pub size: Option<(u16, u16)>,
}

/// Reads bits, most significant first.
struct Bits<'a> {
    data: &'a [u8],
    position: usize,
}

impl Bits<'_> {
    fn read(&mut self, count: usize) -> Option<u32> {
        let mut value = 0u32;
        for _ in 0..count {
            let byte = *self.data.get(self.position / 8)?;
            let bit = (byte >> (7 - self.position % 8)) & 1;
            value = (value << 1) | bit as u32;
            self.position += 1;
        }
        Some(value)
    }
}

/// The start of a VP9 frame's uncompressed header: whether it is a keyframe, and a keyframe's size.
pub fn vp9_header(frame: &[u8]) -> Option<Vp9Header> {
    let mut bits = Bits { data: frame, position: 0 };
    if bits.read(2)? != 2 {
        return None;
    }
    let profile = bits.read(1)? | (bits.read(1)? << 1);
    if profile == 3 {
        bits.read(1)?;
    }
    if bits.read(1)? == 1 {
        // show_existing_frame: shows an earlier frame again.
        return Some(Vp9Header { keyframe: false, size: None });
    }
    let keyframe = bits.read(1)? == 0;
    if !keyframe {
        return Some(Vp9Header { keyframe, size: None });
    }
    // show_frame, error_resilient_mode, the sync code, then the colour configuration.
    let size = (|| {
        bits.read(2)?;
        if bits.read(24)? != 0x49_83_42 {
            return None;
        }
        if profile >= 2 {
            bits.read(1)?;
        }
        let colour_space = bits.read(3)?;
        if colour_space != 7 {
            bits.read(1)?;
            if profile == 1 || profile == 3 {
                bits.read(3)?;
            }
        } else if profile == 1 || profile == 3 {
            bits.read(1)?;
        }
        let width = bits.read(16)? + 1;
        let height = bits.read(16)? + 1;
        Some((width as u16, height as u16))
    })();
    Some(Vp9Header { keyframe, size })
}

/// Whether an AV1 temporal unit (OBUs with their sizes) holds a sequence header: senders write one before each
/// keyframe, as the RTP payload's N bit does.
fn av1_has_sequence_header(frame: &[u8]) -> bool {
    av1_obus(frame).any(|(kind, _)| kind == 1)
}

/// An AV1 temporal unit's OBUs: their type, and where each starts.
pub fn av1_obus(frame: &[u8]) -> impl Iterator<Item = (u8, usize)> + '_ {
    let mut offset = 0usize;
    std::iter::from_fn(move || {
        let header = *frame.get(offset)?;
        let start = offset;
        let kind = (header >> 3) & 0x0f;
        let mut position = offset + 1 + usize::from(header & 0x04 != 0);
        if header & 0x02 == 0 {
            // No size: the OBU runs to the end.
            offset = frame.len();
            return Some((kind, start));
        }
        let mut size = 0usize;
        for index in 0..8 {
            let byte = *frame.get(position)?;
            position += 1;
            size |= ((byte & 0x7f) as usize) << (7 * index);
            if byte & 0x80 == 0 {
                break;
            }
        }
        offset = position.checked_add(size)?;
        Some((kind, start))
    })
}

/// The NAL unit types of an H.264 access unit in Annex B form (start codes).
fn h264_nal_types(frame: &[u8]) -> impl Iterator<Item = u8> + '_ {
    let mut index = 0usize;
    std::iter::from_fn(move || {
        while index + 3 < frame.len() {
            if frame[index] == 0 && frame[index + 1] == 0 && frame[index + 2] == 1 {
                index += 3;
                return Some(frame[index] & 0x1f);
            }
            index += 1;
        }
        None
    })
}

/// H.264's two framings. RTP carries, and webrtc-rs's payloader and depacketizer take, an access unit as an Annex B byte
/// stream: each NAL unit after a start code (`00 00 01`, or `00 00 00 01`), the parameter sets (SPS and PPS) in the
/// stream before a keyframe. Apple's VideoToolbox takes and gives AVCC: each NAL unit after its length in four bytes,
/// big-endian, with the parameter sets apart, in the stream's format description. The Mac's encoder and decoder go
/// through these.
pub mod h264 {
    /// The NAL unit types that matter here.
    pub const IDR: u8 = 5;
    pub const SPS: u8 = 7;
    pub const PPS: u8 = 8;
    pub const AUD: u8 = 9;

    /// A NAL unit's type, from its header byte.
    pub fn nal_type(unit: &[u8]) -> u8 {
        unit.first().map_or(0, |header| header & 0x1f)
    }

    /// The NAL units of an Annex B stream, without their start codes (nor the zero a four-byte start code begins with).
    pub fn nal_units(stream: &[u8]) -> Vec<&[u8]> {
        let mut starts = Vec::new();
        let mut index = 0;
        while index + 2 < stream.len() {
            if stream[index] == 0 && stream[index + 1] == 0 && stream[index + 2] == 1 {
                starts.push((index, index + 3));
                index += 3;
            } else {
                index += 1;
            }
        }
        let mut units = Vec::new();
        for (position, (_, begin)) in starts.iter().enumerate() {
            let next = starts.get(position + 1).map(|(code, _)| *code);
            let mut end = next.unwrap_or(stream.len());
            // A four-byte start code's first zero (and any zeros before it) belongs to no unit.
            while next.is_some() && end > *begin && stream[end - 1] == 0 {
                end -= 1;
            }
            if end > *begin {
                units.push(&stream[*begin..end]);
            }
        }
        units
    }

    /// An access unit as VideoToolbox takes it: the parameter sets it carries (SPS and PPS, in order), and the rest as
    /// AVCC (each unit after its four-byte length), access unit delimiters left out.
    pub fn to_avcc(stream: &[u8]) -> (Vec<Vec<u8>>, Vec<u8>) {
        let mut parameter_sets = Vec::new();
        let mut sample = Vec::with_capacity(stream.len());
        for unit in nal_units(stream) {
            match nal_type(unit) {
                SPS | PPS => parameter_sets.push(unit.to_vec()),
                AUD => {}
                _ => {
                    sample.extend_from_slice(&(unit.len() as u32).to_be_bytes());
                    sample.extend_from_slice(unit);
                }
            }
        }
        (parameter_sets, sample)
    }

    /// An AVCC sample (each unit after its length in `length_size` bytes, 1 to 4) as an Annex B access unit, with
    /// `parameter_sets` first (a keyframe's); `None` where a length runs past the sample.
    pub fn to_annex_b(sample: &[u8], length_size: usize, parameter_sets: &[Vec<u8>]) -> Option<Vec<u8>> {
        if !(1..=4).contains(&length_size) {
            return None;
        }
        let mut stream = Vec::with_capacity(sample.len() + 64);
        for set in parameter_sets {
            stream.extend_from_slice(&[0, 0, 0, 1]);
            stream.extend_from_slice(set);
        }
        let mut index = 0;
        while index < sample.len() {
            let length = sample.get(index..index + length_size)?.iter().fold(0usize, |length, byte| (length << 8) | usize::from(*byte));
            index += length_size;
            let unit = sample.get(index..index + length)?;
            stream.extend_from_slice(&[0, 0, 0, 1]);
            stream.extend_from_slice(unit);
            index += length;
        }
        Some(stream)
    }
}

/// RTP depacketizing for each codec, as webrtc-rs's sample builder takes it.
#[derive(Debug)]
pub enum VideoDepacketizer {
    Vp8(rtc::rtp::codec::vp8::Vp8Packet),
    Vp9(rtc::rtp::codec::vp9::Vp9Packet),
    Av1(rtc::rtp::codec::av1::Av1Depacketizer),
    H264(rtc::rtp::codec::h264::H264Packet),
}

impl VideoDepacketizer {
    pub fn new(codec: VideoCodec) -> Self {
        match codec {
            VideoCodec::Vp8 => VideoDepacketizer::Vp8(Default::default()),
            VideoCodec::Vp9 => VideoDepacketizer::Vp9(Default::default()),
            VideoCodec::Av1 => VideoDepacketizer::Av1(Default::default()),
            VideoCodec::H264 => VideoDepacketizer::H264(Default::default()),
        }
    }
}

impl Depacketizer for VideoDepacketizer {
    fn depacketize(&mut self, payload: &Bytes) -> rtc::shared::error::Result<Bytes> {
        match self {
            VideoDepacketizer::Vp8(inner) => inner.depacketize(payload),
            VideoDepacketizer::Vp9(inner) => inner.depacketize(payload),
            VideoDepacketizer::Av1(inner) => inner.depacketize(payload),
            VideoDepacketizer::H264(inner) => inner.depacketize(payload),
        }
    }

    fn is_partition_head(&self, payload: &Bytes) -> bool {
        match self {
            VideoDepacketizer::Vp8(inner) => inner.is_partition_head(payload),
            VideoDepacketizer::Vp9(inner) => inner.is_partition_head(payload),
            VideoDepacketizer::Av1(inner) => inner.is_partition_head(payload),
            VideoDepacketizer::H264(inner) => inner.is_partition_head(payload),
        }
    }

    fn is_partition_tail(&self, marker: bool, payload: &Bytes) -> bool {
        match self {
            VideoDepacketizer::Vp8(inner) => inner.is_partition_tail(marker, payload),
            VideoDepacketizer::Vp9(inner) => inner.is_partition_tail(marker, payload),
            VideoDepacketizer::Av1(inner) => inner.is_partition_tail(marker, payload),
            VideoDepacketizer::H264(inner) => inner.is_partition_tail(marker, payload),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Chromium's video section, cut down: VP8, VP9 in two profiles, AV1, H.264 in several, each with RTX.
    const CHROMIUM_OFFER: &str = "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\ns=-\r\nt=0 0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\na=rtpmap:111 opus/48000/2\r\n\
m=video 9 UDP/TLS/RTP/SAVPF 96 97 98 99 100 101 45 46 102 103 104 105 106 107\r\n\
a=rtpmap:96 VP8/90000\r\na=rtpmap:97 rtx/90000\r\na=fmtp:97 apt=96\r\n\
a=rtpmap:98 VP9/90000\r\na=fmtp:98 profile-id=0\r\na=rtpmap:99 rtx/90000\r\na=fmtp:99 apt=98\r\n\
a=rtpmap:100 VP9/90000\r\na=fmtp:100 profile-id=2\r\na=rtpmap:101 rtx/90000\r\na=fmtp:101 apt=100\r\n\
a=rtpmap:45 AV1/90000\r\na=fmtp:45 level-idx=5;profile=0;tier=0\r\na=rtpmap:46 rtx/90000\r\na=fmtp:46 apt=45\r\n\
a=rtpmap:102 H264/90000\r\na=fmtp:102 level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=42001f\r\n\
a=rtpmap:103 rtx/90000\r\na=fmtp:103 apt=102\r\n\
a=rtpmap:104 H264/90000\r\na=fmtp:104 level-asymmetry-allowed=1;packetization-mode=0;profile-level-id=42e01f\r\n\
a=rtpmap:105 rtx/90000\r\na=fmtp:105 apt=104\r\n\
a=rtpmap:106 H264/90000\r\na=fmtp:106 level-asymmetry-allowed=1;packetization-mode=1;profile-level-id=640c1f\r\n\
a=rtpmap:107 rtx/90000\r\na=fmtp:107 apt=106\r\nm=application 9 UDP/DTLS/SCTP webrtc-datachannel\r\n";

    #[test]
    fn a_description_says_its_codecs_in_order() {
        let formats = video_formats(CHROMIUM_OFFER);
        let codecs: Vec<(u8, Option<VideoCodec>)> = formats.iter().map(|format| (format.payload_type, format.codec)).collect();
        assert_eq!(
            codecs,
            vec![
                (96, Some(VideoCodec::Vp8)),
                (97, None),
                (98, Some(VideoCodec::Vp9)),
                (99, None),
                (100, None),
                (101, None),
                (45, Some(VideoCodec::Av1)),
                (46, None),
                (102, Some(VideoCodec::H264)),
                (103, None),
                (104, None),
                (105, None),
                (106, None),
                (107, None),
            ],
            "VP9 profile 2, H.264 in mode 0 and the high profile are not taken"
        );
        assert!(!video_rejected(CHROMIUM_OFFER));
        assert!(video_rejected("v=0\r\nm=audio 9 UDP/TLS/RTP/SAVPF 111\r\nm=video 0 UDP/TLS/RTP/SAVPF 96\r\n"));
    }

    #[test]
    fn the_codec_sent_is_ours_first_that_the_other_side_takes() {
        let formats = video_formats(CHROMIUM_OFFER);
        assert_eq!(send_codec(&[VideoCodec::Av1, VideoCodec::Vp9, VideoCodec::Vp8], &formats), Some((VideoCodec::Av1, 45)));
        assert_eq!(send_codec(&[VideoCodec::H264, VideoCodec::Vp8], &formats), Some((VideoCodec::H264, 102)));
        assert_eq!(send_codec(&[VideoCodec::Vp8], &formats), Some((VideoCodec::Vp8, 96)));
        // Janus answers with one codec.
        let janus = video_formats("m=video 9 UDP/TLS/RTP/SAVPF 96\r\na=rtpmap:96 VP8/90000\r\n");
        assert_eq!(send_codec(&[VideoCodec::Av1, VideoCodec::Vp8], &janus), Some((VideoCodec::Vp8, 96)));
        assert_eq!(send_codec(&[VideoCodec::Av1], &janus), None);
    }

    #[test]
    fn the_plan_offers_only_what_is_encoded_in_hardware() {
        use Rung::*;
        use VideoCodec::*;
        // The Arrow Lake workstation: VP9 and AV1 in hardware both ways, H.264 in OpenH264, VP8 decoded on the GPU.
        let workstation = CodecPlan::choose(&[(Vp9, Hardware), (Av1, Hardware), (H264, Software)], &[(Vp8, Hardware), (Vp9, Hardware), (Av1, Hardware), (H264, Software)], None);
        assert_eq!(workstation.send, vec![Av1, Vp9, Vp8]);
        assert_eq!(workstation.receive, vec![Av1, Vp9, Vp8, H264]);
        assert_eq!(workstation.publish, vec![Vp8]);
        // No GPU: VP8 to send, everything there is a decoder for to receive, VP8 first.
        let vm = CodecPlan::choose(&[(Vp9, Software), (H264, Software)], &[(Vp9, Software), (Av1, Software), (H264, Software)], None);
        assert_eq!(vm.send, vec![Vp8]);
        assert_eq!(vm.receive, vec![Vp8, Av1, Vp9, H264]);
        // A hardware encoder without a decoder for its codec is not offered.
        assert_eq!(CodecPlan::choose(&[(Av1, Hardware)], &[], None).send, vec![Vp8]);
        // Forced: any rung, in the order given, VP8 kept last.
        let forced = CodecPlan::choose(&[(H264, Software), (Av1, Hardware)], &[(H264, Software), (Av1, Hardware)], Some(&[H264]));
        assert_eq!(forced.send, vec![H264, Vp8]);
        assert_eq!(forced.publish, vec![H264, Vp8]);
        assert_eq!(forced.receive, vec![H264, Vp8, Av1]);
        assert_eq!(CodecPlan::choose(&[], &[], Some(&[Vp8, Av1])).send, vec![Vp8], "nothing to encode AV1 with");
        assert_eq!(parse_codecs("vp9, H264,nonsense,vp9,VP8"), vec![Vp9, H264, Vp8]);
    }

    #[test]
    fn keyframes_are_told_from_the_bitstream() {
        // The probe's 128x96 keyframes (vox-linux), and their interframes' first bytes.
        assert!(VideoCodec::Vp8.is_keyframe(&[0xb0, 0x04, 0x00, 0x9d, 0x01, 0x2a]));
        assert!(!VideoCodec::Vp8.is_keyframe(&[0x31, 0x00]));
        let vp9 = [0x82, 0x49, 0x83, 0x42, 0x20, 0x07, 0xf0, 0x05, 0xf6, 0x00];
        assert_eq!(vp9_header(&vp9), Some(Vp9Header { keyframe: true, size: Some((128, 96)) }));
        assert!(!VideoCodec::Vp9.is_keyframe(&[0x86, 0x00, 0x40]));
        let av1 = [0x12, 0x00, 0x0a, 0x0b, 0x00, 0x00, 0x00, 0x03, 0x37, 0xfb, 0xfc, 0x0d, 0xaf, 0x90, 0x32, 0x02, 0x10, 0x00];
        assert!(VideoCodec::Av1.is_keyframe(&av1));
        assert!(!VideoCodec::Av1.is_keyframe(&[0x12, 0x00, 0x32, 0x02, 0x10, 0x00]));
        assert!(VideoCodec::H264.is_keyframe(&[0, 0, 0, 1, 0x67, 0x42, 0, 0, 0, 1, 0x68, 0xce, 0, 0, 1, 0x65, 0xb8]));
        assert!(!VideoCodec::H264.is_keyframe(&[0, 0, 0, 1, 0x41, 0x9a, 0x00]));
    }

    #[test]
    fn vp9_packets_carry_the_picture_id_and_say_what_refers_back() {
        let mut payloader = Vp9Payloader::default();
        let mut keyframe = vec![0x82, 0x49, 0x83, 0x42, 0x20, 0x07, 0xf0, 0x05, 0xf6, 0x00];
        keyframe.resize(2500, 0xaa);
        let packets = payloader.payload(1200, &Bytes::from(keyframe.clone())).unwrap();
        assert_eq!(packets.len(), 3);
        assert_eq!(packets[0][0], 0x80 | 0x08 | 0x02, "I, B and V on the first packet of a keyframe");
        assert_eq!(&packets[0][3..8], &[0x10, 0x00, 0x80, 0x00, 0x60], "the size: 128x96");
        assert_eq!(packets[2][0] & 0x04, 0x04, "E on the last");
        let first_id = u16::from_be_bytes([packets[0][1], packets[0][2]]) & 0x7fff;
        let mut reassembled = Vec::new();
        let mut depacketizer = rtc::rtp::codec::vp9::Vp9Packet::default();
        for packet in &packets {
            assert_eq!(u16::from_be_bytes([packet[1], packet[2]]) & 0x7fff, first_id);
            reassembled.extend_from_slice(&depacketizer.depacketize(packet).unwrap());
        }
        assert_eq!(reassembled, keyframe, "webrtc-rs's depacketizer reads it back");
        let packets = payloader.payload(1200, &Bytes::from_static(&[0x86, 0x00, 0x40, 0x12])).unwrap();
        assert_eq!(packets.len(), 1);
        assert_eq!(packets[0][0], 0x80 | 0x40 | 0x08 | 0x04, "P on an interframe, no scalability structure");
        assert_eq!(u16::from_be_bytes([packets[0][1], packets[0][2]]) & 0x7fff, (first_id + 1) & 0x7fff);
    }

    #[test]
    fn h264_goes_between_annex_b_and_avcc() {
        let stream = [0, 0, 0, 1, 0x09, 0xf0, 0, 0, 0, 1, 0x67, 0x42, 0xd0, 0x0b, 0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80, 0, 0, 1, 0x65, 0xb8, 0x00, 0x04];
        let units = h264::nal_units(&stream);
        assert_eq!(units.iter().map(|unit| h264::nal_type(unit)).collect::<Vec<_>>(), [h264::AUD, h264::SPS, h264::PPS, h264::IDR]);
        assert_eq!(units[2], [0x68, 0xce, 0x3c, 0x80], "each unit without its start code");
        let (sets, sample) = h264::to_avcc(&stream);
        assert_eq!(sets, vec![vec![0x67, 0x42, 0xd0, 0x0b], vec![0x68, 0xce, 0x3c, 0x80]]);
        assert_eq!(sample, [0, 0, 0, 4, 0x65, 0xb8, 0x00, 0x04], "the delimiter and the parameter sets are left out");
        let back = h264::to_annex_b(&sample, 4, &sets).unwrap();
        assert_eq!(back, [0, 0, 0, 1, 0x67, 0x42, 0xd0, 0x0b, 0, 0, 0, 1, 0x68, 0xce, 0x3c, 0x80, 0, 0, 0, 1, 0x65, 0xb8, 0x00, 0x04]);
        assert!(VideoCodec::H264.is_keyframe(&back));
        assert_eq!(h264::to_annex_b(&[0, 0, 0, 9, 0x41], 4, &[]), None, "a length past the sample");
        assert_eq!(h264::to_annex_b(&[0, 2, 0x41, 0x9a], 2, &[]), Some(vec![0, 0, 0, 1, 0x41, 0x9a]));
    }
}
