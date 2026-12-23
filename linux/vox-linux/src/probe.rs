//! What this machine can do with video (ARCHITECTURE.md, "Video efficiency"): for each codec and direction, the best
//! path that works here, tried in order: GStreamer's `va` plugin (Intel through iHD, AMD through Mesa; the
//! low-power encoders first), GStreamer's `nvcodec` (NVIDIA), then software. VP8 in libvpx, linked into Vox Nubis,
//! is always the last rung.
//!
//! An element can be installed and still fail (no render node, a driver without that profile, a context the driver
//! refuses), so each candidate is tried: a decoder decodes a tiny keyframe kept here, an encoder encodes a few test
//! pictures as a call would ([`crate::encoder::GstEncoder`]) and must make a keyframe when asked. The best software
//! path is found too, for the rung below the hardware. For an encoder, the probe also reads what it offers: its
//! profiles (H.264 must have constrained baseline), the largest picture, whether it takes GPU memory (VAMemory,
//! dmabufs) as input, and whether its bit rate changes while running. Nothing is chosen by CPU model or vendor: the same chip offers different codecs on
//! different distributions. The probe runs once per process, on a thread of its own at start ([`start`]), and its
//! result is kept ([`probe`]).
//!
//! `VOX_NUBIS_VIDEO=software` (or `cpu`) leaves the hardware out, so the software rungs can be checked on a machine
//! that has hardware.

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codec {
    Vp8,
    Vp9,
    Av1,
    H264,
}

impl Codec {
    pub const ALL: [Codec; 4] = [Codec::Vp8, Codec::Vp9, Codec::Av1, Codec::H264];

    pub fn name(self) -> &'static str {
        match self {
            Codec::Vp8 => "VP8",
            Codec::Vp9 => "VP9",
            Codec::Av1 => "AV1",
            Codec::H264 => "H.264",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Direction {
    Decode,
    Encode,
}

impl Direction {
    pub fn name(self) -> &'static str {
        match self {
            Direction::Decode => "decode",
            Direction::Encode => "encode",
        }
    }
}

/// Where a path runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    /// VA-API's low-power encoding (Intel's VDEnc): the fixed-function encoder, the cheapest on power.
    VaLowPower,
    /// VA-API: Intel's iHD driver, Mesa's for AMD.
    Va,
    /// NVIDIA's NVDEC and NVENC.
    NvCodec,
    /// The CPU: a GStreamer element, or libvpx linked into Vox Nubis.
    Software,
}

impl Backend {
    pub fn is_hardware(self) -> bool {
        self != Backend::Software
    }

    pub fn name(self) -> &'static str {
        match self {
            Backend::VaLowPower => "va, low power",
            Backend::Va => "va",
            Backend::NvCodec => "nvcodec",
            Backend::Software => "software",
        }
    }
}

/// libvpx, linked into Vox Nubis: VP8 both ways, everywhere.
pub const BUILT_IN_VP8: &str = "libvpx";

/// The candidates for a codec and direction, best first. VP8's software rung is libvpx itself ([`BUILT_IN_VP8`]).
pub fn candidates(codec: Codec, direction: Direction) -> &'static [(&'static str, Backend)] {
    use Backend::*;
    match (codec, direction) {
        (Codec::Vp8, Direction::Decode) => &[("vavp8dec", Va), ("nvvp8dec", NvCodec)],
        (Codec::Vp8, Direction::Encode) => &[],
        (Codec::Vp9, Direction::Decode) => &[("vavp9dec", Va), ("nvvp9dec", NvCodec), ("vp9dec", Software)],
        (Codec::Vp9, Direction::Encode) => &[("vavp9lpenc", VaLowPower), ("vavp9enc", Va), ("vp9enc", Software)],
        (Codec::Av1, Direction::Decode) => &[("vaav1dec", Va), ("nvav1dec", NvCodec), ("dav1ddec", Software), ("av1dec", Software)],
        // Not SVT-AV1: its GStreamer element hangs in low delay with constant bit rate (GStreamer 1.28, SVT-AV1
        // 3.1), and holds frames back otherwise.
        (Codec::Av1, Direction::Encode) => &[("vaav1lpenc", VaLowPower), ("vaav1enc", Va), ("nvav1enc", NvCodec), ("av1enc", Software), ("rav1enc", Software)],
        // FFmpeg's decoder where there is no OpenH264: the Flatpak's runtime has it (its codecs-extra extension).
        (Codec::H264, Direction::Decode) => &[("vah264dec", Va), ("nvh264dec", NvCodec), ("openh264dec", Software), ("avdec_h264", Software)],
        (Codec::H264, Direction::Encode) => &[("vah264lpenc", VaLowPower), ("vah264enc", Va), ("nvh264enc", NvCodec), ("openh264enc", Software)],
    }
}

/// What trying a candidate showed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Not installed.
    Missing,
    /// Left out by `VOX_NUBIS_VIDEO=software`.
    Off,
    /// Decoded or encoded a frame. For a decoder, what it hands over: `DMABuf NV12:0x0100000000000009`, or `system
    /// memory NV12`.
    Works(String),
    /// Installed, and failed on the test frame.
    Fails(String),
}

/// The path a row takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    /// The GStreamer element, or [`BUILT_IN_VP8`].
    pub element: String,
    pub backend: Backend,
    /// A decoder that hands over dmabufs: their DRM format, as GStreamer writes it (`NV12:0x0100000000000009`).
    pub dmabuf: Option<String>,
    /// An encoder: what it offers.
    pub encoder: Option<EncoderInfo>,
}

/// What an encoder offers, from its pads and properties and the frames it encoded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EncoderInfo {
    /// The profiles it writes (`constrained-baseline`, `main`), as its pad says.
    pub profiles: Vec<String>,
    /// The largest picture it takes.
    pub max_width: u32,
    pub max_height: u32,
    /// The memory it takes frames in: `VAMemory`, `DMABuf`, `system memory`.
    pub inputs: Vec<String>,
    /// Its bit rate changes while it runs.
    pub live_bitrate: bool,
}

impl EncoderInfo {
    fn describe(&self) -> String {
        let size = if self.max_width >= 65536 { "any size".to_string() } else { format!("up to {}x{}", self.max_width, self.max_height) };
        let mut parts = vec![format!("takes {}", self.inputs.join(", ")), size];
        if !self.profiles.is_empty() {
            parts.push(format!("profiles {}", self.profiles.join(", ")));
        }
        parts.push(if self.live_bitrate { "bit rate changes live".into() } else { "fixed bit rate".into() });
        parts.join("; ")
    }
}

/// One codec and direction: the best path, the best in software (the rung below), and what each candidate showed.
#[derive(Clone, Debug)]
pub struct Row {
    pub codec: Codec,
    pub direction: Direction,
    pub best: Option<Path>,
    pub software: Option<Path>,
    pub tried: Vec<(String, Outcome)>,
}

/// The probe's result.
#[derive(Clone, Debug)]
pub struct Probe {
    pub rows: Vec<Row>,
    /// `vapostproc`, VA-API's scaler and converter, for the camera.
    pub postproc: Outcome,
    /// `vajpegdec`, VA-API's JPEG decoder, for a camera that sends MJPEG.
    pub jpeg: Outcome,
    /// Hardware left out (`VOX_NUBIS_VIDEO=software`).
    pub software_only: bool,
}

impl Probe {
    pub fn row(&self, codec: Codec, direction: Direction) -> Option<&Row> {
        self.rows.iter().find(|row| row.codec == codec && row.direction == direction)
    }

    /// The best working path for a codec and direction, if any.
    pub fn best(&self, codec: Codec, direction: Direction) -> Option<&Path> {
        self.row(codec, direction)?.best.as_ref()
    }

    /// Whether `vapostproc` works.
    pub fn postproc_works(&self) -> bool {
        matches!(self.postproc, Outcome::Works(_))
    }

    /// Whether `vajpegdec` decodes a camera's MJPEG (4:2:2, as a UVC camera's is) to pictures in memory.
    pub fn jpeg_works(&self) -> bool {
        matches!(self.jpeg, Outcome::Works(_))
    }

    /// A line per row, then the camera's converter: for the log and the About window.
    pub fn summary(&self) -> String {
        let mut lines = Vec::new();
        for row in &self.rows {
            let best = match &row.best {
                Some(path) => {
                    let output = path.dmabuf.as_ref().map(|format| format!(", DMABuf {format}")).unwrap_or_default();
                    let offers = path.encoder.as_ref().map(|info| format!("; {}", info.describe())).unwrap_or_default();
                    format!("{} ({}{output}{offers})", path.element, path.backend.name())
                }
                None => "none".to_string(),
            };
            let best = match &row.software {
                Some(software) if row.best.as_ref() != Some(software) => format!("{best}, software {}", software.element),
                _ => best,
            };
            let failed: Vec<String> = row
                .tried
                .iter()
                .filter_map(|(element, outcome)| match outcome {
                    Outcome::Fails(why) => Some(format!("{element} fails: {why}")),
                    Outcome::Off => Some(format!("{element} off")),
                    _ => None,
                })
                .collect();
            let failed = if failed.is_empty() { String::new() } else { format!("; {}", failed.join("; ")) };
            lines.push(format!("{} {}: {best}{failed}", row.codec.name(), row.direction.name()));
        }
        let postproc = match &self.postproc {
            Outcome::Works(_) => "vapostproc".to_string(),
            Outcome::Missing => "videoconvert (no vapostproc)".to_string(),
            Outcome::Off => "videoconvert (vapostproc off)".to_string(),
            Outcome::Fails(why) => format!("videoconvert (vapostproc fails: {why})"),
        };
        lines.push(format!("camera scaling: {postproc}"));
        let jpeg = match &self.jpeg {
            Outcome::Works(_) => "vajpegdec".to_string(),
            Outcome::Missing => "jpegdec (no vajpegdec)".to_string(),
            Outcome::Off => "jpegdec (vajpegdec off)".to_string(),
            Outcome::Fails(why) => format!("jpegdec (vajpegdec fails: {why})"),
        };
        lines.push(format!("camera MJPEG: {jpeg}"));
        lines.join("\n")
    }
}

static PROBE: OnceLock<Probe> = OnceLock::new();

/// The probe, run on first use (it takes up to a second) and kept for the process.
pub fn probe() -> &'static Probe {
    PROBE.get_or_init(|| {
        let probe = run(std::env::var("VOX_NUBIS_VIDEO").is_ok_and(|value| value == "software" || value == "cpu"));
        for line in probe.summary().lines() {
            gst::glib::g_info!("vox-nubis", "video: {line}");
        }
        probe
    })
}

/// The probe if it has finished, without waiting for it.
pub fn probed() -> Option<&'static Probe> {
    PROBE.get()
}

/// Runs the probe on a thread of its own, so it is ready when a call starts.
pub fn start() {
    std::thread::spawn(|| {
        probe();
    });
}

/// The probe, as run; `software_only` leaves hardware out.
pub fn run(software_only: bool) -> Probe {
    if gst::init().is_err() {
        return Probe { rows: Codec::ALL.iter().flat_map(|codec| [Direction::Decode, Direction::Encode].map(|direction| built_in_row(*codec, direction))).collect(), postproc: Outcome::Missing, jpeg: Outcome::Missing, software_only };
    }
    let mut rows = Vec::new();
    for codec in Codec::ALL {
        for direction in [Direction::Decode, Direction::Encode] {
            let mut row = built_in_row(codec, direction);
            let (mut best, mut software): (Option<Path>, Option<Path>) = (None, None);
            for (element, backend) in candidates(codec, direction) {
                let wanted = best.is_none() || (!backend.is_hardware() && software.is_none());
                let mut encoder = None;
                let outcome = if gst::ElementFactory::find(element).is_none() {
                    Outcome::Missing
                } else if software_only && backend.is_hardware() {
                    Outcome::Off
                } else if !wanted {
                    // A better path works already: the rest are not tried, which keeps the probe short.
                    continue;
                } else {
                    match direction {
                        Direction::Decode => try_decoder(codec, element),
                        Direction::Encode => {
                            let (outcome, info) = try_encoder(codec, element, backend.is_hardware());
                            encoder = info;
                            outcome
                        }
                    }
                };
                if let Outcome::Works(output) = &outcome {
                    let dmabuf = output.strip_prefix("DMABuf ").map(str::to_string);
                    let path = Path { element: element.to_string(), backend: *backend, dmabuf, encoder };
                    if !backend.is_hardware() && software.is_none() {
                        software = Some(path.clone());
                    }
                    if best.is_none() {
                        best = Some(path);
                    }
                }
                row.tried.push((element.to_string(), outcome));
            }
            if best.is_some() {
                row.best = best;
            }
            if software.is_some() {
                row.software = software;
            }
            rows.push(row);
        }
    }
    let postproc = if gst::ElementFactory::find("vapostproc").is_none() {
        Outcome::Missing
    } else if software_only {
        Outcome::Off
    } else {
        try_pipeline("videotestsrc num-buffers=1 ! video/x-raw,format=YUY2,width=320,height=240,framerate=30/1 ! vapostproc ! video/x-raw,format=I420,width=160,height=120 ! appsink name=sink", None)
    };
    // As the camera's pipeline decodes: parsed (`vajpegdec` takes parsed JPEG alone), into memory for the converter.
    let jpeg = if gst::ElementFactory::find("vajpegdec").is_none() {
        Outcome::Missing
    } else if software_only {
        Outcome::Off
    } else {
        try_pipeline("videotestsrc num-buffers=1 ! video/x-raw,format=Y42B,width=320,height=240,framerate=30/1 ! jpegenc ! jpegparse ! vajpegdec ! videoconvert ! video/x-raw,format=I420 ! appsink name=sink", None)
    };
    Probe { rows, postproc, jpeg, software_only }
}

/// A row before any candidate: VP8's rungs end with libvpx, the others with nothing.
fn built_in_row(codec: Codec, direction: Direction) -> Row {
    let best = (codec == Codec::Vp8).then(|| Path { element: BUILT_IN_VP8.to_string(), backend: Backend::Software, dmabuf: None, encoder: None });
    Row { codec, direction, software: best.clone(), best, tried: Vec::new() }
}

/// One keyframe of 128x96 black per codec, as their software encoders wrote it (libvpx, libaom, OpenH264), with the
/// caps that say how it is framed.
fn test_frame(codec: Codec) -> (&'static [u8], &'static str, Option<&'static str>) {
    match codec {
        Codec::Vp8 => (&VP8_KEYFRAME, "video/x-vp8,width=128,height=96,framerate=30/1", None),
        Codec::Vp9 => (&VP9_KEYFRAME, "video/x-vp9,width=128,height=96,framerate=30/1", Some("vp9parse ! video/x-vp9,alignment=frame")),
        Codec::Av1 => (&AV1_KEYFRAME, "video/x-av1,stream-format=obu-stream,alignment=tu,width=128,height=96,framerate=30/1", Some("av1parse")),
        Codec::H264 => (&H264_KEYFRAME, "video/x-h264,stream-format=byte-stream,alignment=au,width=128,height=96,framerate=30/1", Some("h264parse")),
    }
}

/// The codec's test keyframe (128x96, black), for tests of a decoder.
pub fn test_keyframe(codec: Codec) -> &'static [u8] {
    test_frame(codec).0
}

/// What appsinks ask a decoder for: dmabufs first, then system memory.
pub const DECODED_CAPS: &str = "video/x-raw(memory:DMABuf),format=DMA_DRM; video/x-raw";

fn try_decoder(codec: Codec, element: &str) -> Outcome {
    let (frame, caps, parser) = test_frame(codec);
    let parser = match parser {
        // Without the parser installed, the decoder gets the frame as it is.
        Some(parser) if gst::ElementFactory::find(parser.split(' ').next().unwrap_or_default()).is_some() => format!("{parser} ! "),
        _ => String::new(),
    };
    let description = format!("appsrc name=source format=time caps={caps} ! {parser}{element} ! appsink name=sink caps=\"{DECODED_CAPS}\"");
    try_pipeline(&description, Some(frame))
}

/// An encoder as a call uses it: twenty frames of 320x240, a keyframe asked for at the fifth, and what it offers.
fn try_encoder(codec: Codec, element: &str, hardware: bool) -> (Outcome, Option<EncoderInfo>) {
    use vox_call::video::{I420Frame, VideoEncode};
    let info = encoder_info(element);
    if codec == Codec::H264 && !info.profiles.is_empty() && !info.profiles.iter().any(|profile| profile == "constrained-baseline") {
        return (Outcome::Fails("no constrained baseline profile".into()), Some(info));
    }
    let settings = vox_call::video::EncoderSettings { width: 320, height: 240, bitrate_kbps: 600, fps: 30 };
    let mut encoder = match crate::encoder::GstEncoder::new(codec.video_codec(), element, hardware, &settings) {
        Ok(encoder) => encoder,
        Err(error) => return (Outcome::Fails(error.to_string()), Some(info)),
    };
    let mut keyframes = Vec::new();
    let mut count = 0;
    // A keyframe asked for early, then frames enough after it that an encoder which goes wrong after a keyframe
    // mid-stream (vavp9enc, without its restart) shows it.
    for index in 0..20 {
        match encoder.encode(&I420Frame::test_pattern(320, 240, index), index == 4) {
            Ok(frames) => {
                for frame in frames {
                    if frame.keyframe && codec.video_codec().is_keyframe(&frame.data) {
                        keyframes.push(count);
                    }
                    count += 1;
                }
            }
            Err(error) => return (Outcome::Fails(error.to_string()), Some(info)),
        }
    }
    let info = EncoderInfo { live_bitrate: encoder.live_bitrate(), ..info };
    let outcome = if keyframes.first() != Some(&0) {
        Outcome::Fails(format!("{count} frames, no keyframe first"))
    } else if !keyframes.iter().any(|at| (4..=5).contains(at)) {
        Outcome::Fails(format!("no keyframe when asked (keyframes at {keyframes:?})"))
    } else {
        Outcome::Works(format!("{count} frames, keyframes on request"))
    };
    (outcome, Some(info))
}

/// What an encoder's pads say: the profiles it writes, the largest picture and the memory it takes.
fn encoder_info(element: &str) -> EncoderInfo {
    let mut info = EncoderInfo::default();
    let Some(factory) = gst::ElementFactory::find(element) else { return info };
    for template in factory.static_pad_templates() {
        let caps = template.caps();
        for (structure, features) in caps.iter_with_features() {
            if template.direction() == gst::PadDirection::Sink {
                let memory = if features.contains("memory:VAMemory") {
                    "VAMemory"
                } else if features.contains("memory:DMABuf") {
                    "DMABuf"
                } else if features.contains("memory:CUDAMemory") {
                    "CUDAMemory"
                } else {
                    "system memory"
                };
                if !info.inputs.iter().any(|known| known == memory) {
                    info.inputs.push(memory.to_string());
                }
                let largest = |field: &str| structure.get::<gst::IntRange<i32>>(field).map(|range| range.max() as u32).or_else(|_| structure.get::<i32>(field).map(|value| value as u32)).unwrap_or(u32::MAX);
                info.max_width = info.max_width.max(largest("width"));
                info.max_height = info.max_height.max(largest("height"));
            } else if let Ok(profiles) = structure.get::<gst::List>("profile") {
                info.profiles.extend(profiles.iter().filter_map(|value| value.get::<String>().ok()));
            } else if let Ok(profile) = structure.get::<String>("profile") {
                info.profiles.push(profile);
            }
        }
    }
    info.profiles.dedup();
    info
}

/// Runs a pipeline to its end, with `frame` pushed into its `source` if given, and says what reached its `sink`.
fn try_pipeline(description: &str, frame: Option<&'static [u8]>) -> Outcome {
    let pipeline = match gst::parse::launch(description) {
        Ok(element) => match element.downcast::<gst::Pipeline>() {
            Ok(pipeline) => pipeline,
            Err(_) => return Outcome::Fails("not a pipeline".into()),
        },
        Err(error) => return Outcome::Fails(error.to_string()),
    };
    let Some(sink) = pipeline.by_name("sink").and_then(|element| element.downcast::<gst_app::AppSink>().ok()) else {
        return Outcome::Fails("no sink".into());
    };
    // The sample waits in the sink to be read after the end: EOS must not wait for it to be taken.
    sink.set_sync(false);
    sink.set_wait_on_eos(false);
    accept_video_meta(&sink);
    let outcome = run_pipeline(&pipeline, &sink, frame);
    let _ = pipeline.set_state(gst::State::Null);
    outcome
}

fn run_pipeline(pipeline: &gst::Pipeline, sink: &gst_app::AppSink, frame: Option<&'static [u8]>) -> Outcome {
    if let Err(error) = pipeline.set_state(gst::State::Playing) {
        return Outcome::Fails(first_error(pipeline).unwrap_or_else(|| error.to_string()));
    }
    if let Some(frame) = frame {
        let Some(source) = pipeline.by_name("source").and_then(|element| element.downcast::<gst_app::AppSrc>().ok()) else {
            return Outcome::Fails("no source".into());
        };
        let mut buffer = gst::Buffer::from_slice(frame);
        if let Some(buffer) = buffer.get_mut() {
            buffer.set_pts(gst::ClockTime::ZERO);
        }
        let _ = source.push_buffer(buffer);
        let _ = source.end_of_stream();
    }
    let Some(bus) = pipeline.bus() else { return Outcome::Fails("no bus".into()) };
    let message = bus.timed_pop_filtered(gst::ClockTime::from_seconds(5), &[gst::MessageType::Eos, gst::MessageType::Error]);
    match message.as_ref().map(|message| message.view()) {
        Some(gst::MessageView::Error(error)) => return Outcome::Fails(error.error().to_string()),
        Some(_) => {}
        None => return Outcome::Fails("no answer in 5 seconds".into()),
    }
    match sink.try_pull_sample(gst::ClockTime::ZERO) {
        Some(sample) => Outcome::Works(describe_output(&sample)),
        None => Outcome::Fails("no frame came out".into()),
    }
}

fn first_error(pipeline: &gst::Pipeline) -> Option<String> {
    let message = pipeline.bus()?.pop_filtered(&[gst::MessageType::Error])?;
    match message.view() {
        gst::MessageView::Error(error) => Some(error.error().to_string()),
        _ => None,
    }
}

/// What a sample is: `DMABuf <drm format>`, `system memory <format>`, or the caps' name (encoded).
fn describe_output(sample: &gst::Sample) -> String {
    let Some(caps) = sample.caps() else { return String::new() };
    if gstreamer_video::is_dma_drm_caps(caps) {
        if let Ok(info) = gstreamer_video::VideoInfoDmaDrm::from_caps(caps) {
            return format!("DMABuf {}", gstreamer_video::dma_drm_fourcc_to_string(info.fourcc(), info.modifier()));
        }
    }
    match caps.structure(0) {
        Some(structure) if structure.name() == "video/x-raw" => format!("system memory {}", structure.get::<&str>("format").unwrap_or("?")),
        Some(structure) => structure.name().to_string(),
        None => String::new(),
    }
}

/// An appsink says it reads video meta (each plane's offset and stride), which a decoder needs before it hands
/// over dmabufs: GStreamer's `va` decoders refuse DMABuf caps otherwise.
pub fn accept_video_meta(sink: &gst_app::AppSink) {
    let Some(pad) = sink.static_pad("sink") else { return };
    pad.add_probe(gst::PadProbeType::QUERY_DOWNSTREAM, |_, info| {
        if let Some(query) = info.query_mut() {
            if let gst::QueryViewMut::Allocation(allocation) = query.view_mut() {
                allocation.add_allocation_meta::<gstreamer_video::VideoMeta>(None);
            }
        }
        gst::PadProbeReturn::Ok
    });
}

/// The keyframes (`test_frame`): 128x96, black, made with GStreamer's `vp8enc`, `vp9enc`, `av1enc` (with
/// `av1parse`, as an OBU stream) and `openh264enc` (with `h264parse`, as a byte stream).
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

    #[test]
    fn vp8_always_has_a_path_both_ways() {
        let probe = run(true);
        for direction in [Direction::Decode, Direction::Encode] {
            let best = probe.best(Codec::Vp8, direction).expect("VP8 has a path");
            assert!(!best.backend.is_hardware(), "software only: {best:?}");
        }
        assert_eq!(probe.best(Codec::Vp8, Direction::Encode).unwrap().element, BUILT_IN_VP8);
        assert!(probe.rows.iter().all(|row| row.tried.iter().all(|(_, outcome)| !matches!(outcome, Outcome::Works(_)) || row.best.is_some())));
        assert_eq!(probe.summary().lines().count(), 10);
    }

    #[test]
    fn hardware_left_out_is_never_tried() {
        let probe = run(true);
        for row in &probe.rows {
            for (element, outcome) in &row.tried {
                let hardware = candidates(row.codec, row.direction).iter().any(|(name, backend)| name == element && backend.is_hardware());
                if hardware {
                    assert!(matches!(outcome, Outcome::Off | Outcome::Missing), "{element}: {outcome:?}");
                }
            }
        }
    }

    #[test]
    fn a_software_decoder_decodes_its_test_frame() {
        // GStreamer's libvpx VP9 decoder is in gst-plugins-good, where the camera's elements are.
        if gst::init().is_err() || gst::ElementFactory::find("vp9dec").is_none() {
            return;
        }
        assert!(matches!(try_decoder(Codec::Vp9, "vp9dec"), Outcome::Works(output) if output.starts_with("system memory")));
    }

    #[test]
    fn a_missing_element_fails_plainly() {
        let _ = gst::init();
        assert!(matches!(try_pipeline("videotestsrc num-buffers=1 ! no-such-element ! appsink name=sink", None), Outcome::Fails(_)));
    }
}
