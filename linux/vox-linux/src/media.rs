//! A call's microphone, speakers and camera on Linux, through GStreamer (ARCHITECTURE.md, "Linux", "Media"): what
//! the system plays and records through (PipeWire, or PulseAudio), chosen by GStreamer's `auto` elements, so the
//! system's default devices and its own echo cancellation, when set up, apply.
//!
//! The formats are the call's (`vox-call`): 48 kHz mono `f32` audio in 10 ms frames of 480 samples, and I420 video.
//! The camera is asked for what is sent, and converted on the GPU where the probe found that working (`probe`). Video
//! is scaled to the height sent and keeps its own shape: a 4:3 camera gives 480x360, never a squashed 640x360.

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use std::sync::mpsc;

pub const SAMPLE_RATE: i32 = 48_000;
pub const FRAME: usize = 480;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("GStreamer: {0}")]
    GStreamer(String),
    #[error("none found")]
    NoCamera,
    /// The Camera portal refused: the person said no, now or before (Settings, Apps).
    #[error("not allowed")]
    CameraNotAllowed,
}

fn gst_error(error: impl std::fmt::Display) -> MediaError {
    MediaError::GStreamer(error.to_string())
}

/// GStreamer starts once per process.
pub fn init() -> Result<(), MediaError> {
    gst::init().map_err(gst_error)
}

fn pipeline(description: &str) -> Result<gst::Pipeline, MediaError> {
    init()?;
    gst::parse::launch(description).map_err(gst_error)?.downcast::<gst::Pipeline>().map_err(|_| MediaError::GStreamer("not a pipeline".into()))
}

/// A device the system offers: a microphone, speakers or a camera, by the name it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub name: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceKind {
    Microphone,
    Speakers,
    Camera,
}

impl DeviceKind {
    fn class(self) -> &'static str {
        match self {
            DeviceKind::Microphone => "Audio/Source",
            DeviceKind::Speakers => "Audio/Sink",
            DeviceKind::Camera => "Video/Source",
        }
    }
}

fn monitor_devices(kind: DeviceKind) -> Result<Vec<gst::Device>, MediaError> {
    init()?;
    if kind == DeviceKind::Camera && camera_through_portal() {
        return Ok(portal_cameras());
    }
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some(kind.class()), None);
    monitor.start().map_err(gst_error)?;
    let devices = monitor.devices().into_iter().collect();
    monitor.stop();
    Ok(devices)
}

/// The devices of a kind, as the system lists them. A speaker's monitor ("Monitor of ...") is a source too, which
/// records what is played rather than a voice: it is not offered as a microphone, as GNOME's Settings offers none.
pub fn devices(kind: DeviceKind) -> Vec<Device> {
    monitor_devices(kind)
        .unwrap_or_default()
        .into_iter()
        .filter(|device| kind != DeviceKind::Microphone || !is_monitor(device))
        .map(|device| Device { name: device.display_name().to_string() })
        .collect()
}

fn is_monitor(device: &gst::Device) -> bool {
    device.properties().is_some_and(|properties| properties.get::<String>("device.class").is_ok_and(|class| class == "monitor"))
}

/// Whether PipeWire's echo-cancel takes the echo out of this microphone for these speakers (each by name, `None`
/// for the system's default): the microphone is its source and the speakers its sink, one instance of the module
/// (the same `node.group`, `echo-cancel-...`). Anything less (its source with other speakers, whose sound it never
/// hears) cancels nothing. The call runs AEC3 after it all the same (ARCHITECTURE.md, "Audio"), and says so.
pub fn system_cancels_echo(microphone: Option<&str>, speakers: Option<&str>) -> bool {
    let group = |kind: DeviceKind, name: Option<&str>| -> Option<String> {
        let devices: Vec<gst::Device> = monitor_devices(kind).ok()?.into_iter().filter(|device| !is_monitor(device)).collect();
        let device = name.and_then(|name| devices.iter().find(|device| device.display_name() == name)).or_else(|| devices.iter().find(|device| is_default(device)))?;
        let properties = device.properties()?;
        echo_cancel_group(&properties)
    };
    match (group(DeviceKind::Microphone, microphone), group(DeviceKind::Speakers, speakers)) {
        (Some(source), Some(sink)) => source == sink,
        _ => false,
    }
}

fn is_default(device: &gst::Device) -> bool {
    device.properties().is_some_and(|properties| properties.get::<bool>("is-default").unwrap_or(false))
}

/// The echo-cancel module's instance a device belongs to: its nodes share a `node.group` named `echo-cancel-...`
/// (PipeWire 1.6, through PipeWire's device provider and PulseAudio's alike).
fn echo_cancel_group(properties: &gst::StructureRef) -> Option<String> {
    properties.get::<String>("node.group").ok().filter(|group| group.starts_with("echo-cancel"))
}

/// A device's element by its name, or the system's default (`None`, or a name no longer there).
///
/// A microphone or speakers PipeWire lists are opened through the sound server by their node's name
/// (`pulsesrc`/`pulsesink`), as the system's default is (`autoaudiosrc` takes the sound server too): two `pipewiresrc`
/// in one process share one PipeWire connection, and one starting while the other negotiates deadlocks GStreamer's
/// PipeWire plugin (seen with a chosen microphone and the camera, PipeWire 1.6), so `pipewiresrc` stays the
/// camera's alone. A Flatpak reaches the sound server anyway (`--socket=pulseaudio`).
fn device_element(kind: DeviceKind, name: Option<&str>) -> Option<gst::Element> {
    let name = name?;
    let device = monitor_devices(kind).ok()?.into_iter().find(|device| device.display_name() == name)?;
    let node = device.properties().and_then(|properties| properties.get::<String>("node.name").ok());
    let through_sound_server = match kind {
        DeviceKind::Microphone => Some("pulsesrc"),
        DeviceKind::Speakers => Some("pulsesink"),
        DeviceKind::Camera => None,
    };
    if let (Some(node), Some(factory)) = (node, through_sound_server) {
        if let Ok(element) = gst::ElementFactory::make(factory).property("device", &node).build() {
            return Some(element);
        }
    }
    device.create_element(None).ok()
}

/// A pipeline of a device's element followed by `rest`, or `fallback` and `rest` when there is no such device.
fn pipeline_with(kind: DeviceKind, name: Option<&str>, fallback: &str, rest: &str, source_first: bool) -> Result<gst::Pipeline, MediaError> {
    let Some(element) = device_element(kind, name) else {
        let description = if source_first { format!("{fallback} ! {rest}") } else { format!("{rest} ! {fallback}") };
        return pipeline(&description);
    };
    let pipeline = gst::Pipeline::new();
    let bin = gst::parse::bin_from_description(rest, true).map_err(gst_error)?;
    pipeline.add_many([&element, bin.upcast_ref()]).map_err(gst_error)?;
    if source_first {
        element.link(&bin).map_err(gst_error)?;
    } else {
        bin.link(&element).map_err(gst_error)?;
    }
    Ok(pipeline)
}

/// A running pipeline; stopped when dropped.
pub struct Running {
    pipeline: gst::Pipeline,
    /// How it converts, for the log: the camera's `vapostproc` or `videoconvert`.
    path: &'static str,
    /// The Camera portal's remote the camera comes from, kept open while it runs (dropped after the pipeline stops).
    _remote: Option<std::sync::Arc<CameraRemote>>,
}

/// The Camera portal's PipeWire remote, where a sandbox finds the cameras ([`camera_portal`]).
pub struct CameraRemote(std::os::fd::OwnedFd);

/// The cameras the portal's remote held when the camera last turned on, for the camera menu.
///
/// They are listed once, on a remote of their own, by a device provider of their own: GStreamer's PipeWire plugin
/// shares one connection among the elements given the same remote, and its device provider stopping on the remote a
/// running `pipewiresrc` uses crashes the process (seen opening the camera menu during a call, PipeWire 1.6 in the
/// GNOME 51 runtime); and the factory's provider is one per process, shared with every device monitor, which would
/// keep the remote given to it and hang on it once it is closed.
static PORTAL_CAMERAS: std::sync::Mutex<Vec<gst::Device>> = std::sync::Mutex::new(Vec::new());

/// Whether the camera comes through the Camera portal: in a Flatpak, which has no `/dev/video*` and none of
/// PipeWire's cameras but those the portal hands over (ARCHITECTURE.md, "Vox Nubis as a Flatpak").
pub fn camera_through_portal() -> bool {
    crate::autostart::sandboxed()
}

/// Asks the Camera portal for the cameras: GNOME asks the person the first time, and keeps the answer (Settings,
/// Apps). Then the PipeWire remote that holds the cameras, for [`camera_from`], and the cameras listed on another
/// ([`PORTAL_CAMERAS`]). Called as the camera turns on, so the question comes when the person asked for the camera
/// (PRINCIPLES.md, 6).
pub async fn camera_portal() -> Result<CameraRemote, MediaError> {
    use ashpd::desktop::camera::Camera;
    crate::portal::introduce().await;
    let portal = Camera::new().await.map_err(gst_error)?;
    if !portal.is_present().await.unwrap_or(true) {
        return Err(MediaError::NoCamera);
    }
    let request = portal.request_access(Default::default()).await.map_err(gst_error)?;
    match request.response() {
        Ok(()) => {}
        Err(ashpd::Error::Response(_)) => return Err(MediaError::CameraNotAllowed),
        Err(error) => return Err(gst_error(error)),
    }
    let remote = portal.open_pipe_wire_remote(Default::default()).await.map_err(gst_error)?;
    // Opened while the camera's remote is open, so its number is another one even once closed.
    if let Ok(listing) = portal.open_pipe_wire_remote(Default::default()).await {
        let cameras = list_cameras(&listing);
        if let Ok(mut kept) = PORTAL_CAMERAS.lock() {
            *kept = cameras;
        }
    }
    Ok(CameraRemote(remote))
}

/// The cameras on a remote of the portal's, with a PipeWire device provider of their own started and stopped on it
/// (not the factory's, [`PORTAL_CAMERAS`]).
fn list_cameras(remote: &std::os::fd::OwnedFd) -> Vec<gst::Device> {
    use std::os::fd::AsRawFd;
    if init().is_err() {
        return Vec::new();
    }
    let Some(factory) = gst::DeviceProviderFactory::find("pipewiredeviceprovider").and_then(|factory| factory.load().ok()) else { return Vec::new() };
    let Ok(provider) = gst::glib::Object::with_type(factory.device_provider_type()).downcast::<gst::DeviceProvider>() else { return Vec::new() };
    if !provider.has_property("fd") {
        return Vec::new();
    }
    provider.set_property("fd", remote.as_raw_fd());
    if provider.start().is_err() {
        return Vec::new();
    }
    let cameras = provider.devices().into_iter().filter(|device| device.has_classes("Video/Source")).collect();
    provider.stop();
    cameras
}

/// The cameras listed when the camera last turned on in this run ([`PORTAL_CAMERAS`]); none before.
fn portal_cameras() -> Vec<gst::Device> {
    PORTAL_CAMERAS.lock().map(|cameras| cameras.clone()).unwrap_or_default()
}

impl Running {
    /// How the pipeline converts and scales (the camera's and a shared screen's: `vapostproc`, the GPU, or
    /// `videoconvert`, the CPU); empty for audio.
    pub fn path(&self) -> &'static str {
        self.path
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

/// The microphone: 10 ms frames on a channel. `source` replaces the system's microphone (`audiotestsrc` in tests).
///
/// `device` picks a microphone by name ([`devices`]); without one, or when it is gone, the system's default.
pub fn microphone(source: Option<&str>) -> Result<(Running, mpsc::Receiver<Vec<f32>>), MediaError> {
    microphone_from(source, None)
}

pub fn microphone_from(source: Option<&str>, device: Option<&str>) -> Result<(Running, mpsc::Receiver<Vec<f32>>), MediaError> {
    let rest = format!("audioconvert ! audioresample ! audio/x-raw,format=F32LE,rate={SAMPLE_RATE},channels=1,layout=interleaved ! appsink name=sink sync=false max-buffers=100 drop=true");
    let pipeline = match source {
        Some(source) => pipeline(&format!("{source} ! {rest}"))?,
        None => pipeline_with(DeviceKind::Microphone, device, "autoaudiosrc", &rest, true)?,
    };
    on_device_timing(&pipeline);
    let sink = pipeline.by_name("sink").and_then(|element| element.downcast::<gst_app::AppSink>().ok()).ok_or_else(|| MediaError::GStreamer("no sink".into()))?;
    let (sender, receiver) = mpsc::sync_channel::<Vec<f32>>(200);
    let mut pending: Vec<f32> = Vec::with_capacity(FRAME * 4);
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                let map = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                pending.extend(map.as_slice().as_chunks::<4>().0.iter().map(|bytes| f32::from_le_bytes(*bytes)));
                while pending.len() >= FRAME {
                    let frame: Vec<f32> = pending.drain(..FRAME).collect();
                    if sender.try_send(frame).is_err() {
                        // Nobody reads fast enough: drop rather than build up delay.
                    }
                }
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
    pipeline.set_state(gst::State::Playing).map_err(gst_error)?;
    Ok((Running { pipeline, path: "", _remote: None }, receiver))
}

/// The microphone and the speakers keep to the device's own timing (`slave-method` none on GStreamer's audio sources
/// and sinks, `autoaudiosink`'s and `autoaudiosrc`'s too, which they make as they start), so the delay from a frame
/// handed to the speakers to its echo at the microphone holds, as the echo canceller needs (ARCHITECTURE.md, "Linux").
///
/// A live pipeline takes the system's clock, as the sound server's is not ready when it starts to play, and GStreamer's
/// default then follows the drift between the two by moving the speakers' playback 20 ms at a time (`skew`): through
/// PipeWire the sound server's timing wanders by that much within seconds, and each move stepped the echo's delay, and
/// let the echo through until AEC3 found it again. Here the frames are stamped from zero and paced by the microphone,
/// so both ends run at the sound server's rate, which PipeWire keeps to one clock for all of a graph's devices.
fn on_device_timing(pipeline: &gst::Pipeline) {
    fn device_timing(element: &gst::Element) {
        if element.has_property("slave-method") {
            element.set_property_from_str("slave-method", "none");
        }
    }
    for element in pipeline.iterate_recurse().into_iter().flatten() {
        device_timing(&element);
    }
    pipeline.connect_deep_element_added(|_, _, element| device_timing(element));
}

/// What may wait for the speakers in their `appsrc`, and in the sound server (the sink's `buffer-time`), before the
/// oldest is dropped.
const SPEAKER_BACKLOG: std::time::Duration = std::time::Duration::from_millis(40);
const SPEAKER_BUFFER: std::time::Duration = std::time::Duration::from_millis(60);

/// The speakers play frames as they are pushed, at the device's pace, not at the time their stamps name
/// (ARCHITECTURE.md, "Linux"): `sync` off on the audio sink (`autoaudiosink`'s too, which it makes as it starts), and
/// its buffer at the sound server 60 ms.
///
/// The frames are stamped from the microphone's samples, and a synced sink holds each until the pipeline's clock (the
/// system's) reaches its stamp. A microphone whose clock runs slower than the system's (every sound card's differs by
/// some parts per million) then falls behind for good: once behind by the sink's latency, about 110 ms, every frame
/// came too late and was dropped, and the speakers went silent for the rest of the call (in the lab, after 25 s at
/// 2000 ppm; at 50 ppm it would be half an hour in). One faster than the system's made the delay grow without end.
/// Unsynced, the sink writes each frame after the last: speakers faster than the microphone run dry, play a moment
/// of silence and go on 10 ms later; slower ones fill their buffer and then the `appsrc`, which drops the oldest frame
/// past 40 ms. Either way the delay from a frame to its echo moves 10 ms at a time, which AEC3 follows (ARCHITECTURE.md,
/// "Audio"), and stays within about 30 to 140 ms.
fn speakers_unsynced(pipeline: &gst::Pipeline) {
    fn unsynced(element: &gst::Element) {
        // An audio sink: it has a `slave-method` and a `sync` (a source has the first alone).
        if element.has_property("slave-method") && element.has_property("sync") {
            element.set_property("sync", false);
            if element.has_property("buffer-time") {
                element.set_property("buffer-time", SPEAKER_BUFFER.as_micros() as i64);
            }
        }
    }
    for element in pipeline.iterate_recurse().into_iter().flatten() {
        unsynced(&element);
    }
    pipeline.connect_deep_element_added(|_, _, element| unsynced(element));
}

/// The speakers: push 10 ms frames as they come. `sink` replaces the system's speakers (`fakesink` in tests).
pub struct Speaker {
    _running: Running,
    source: gst_app::AppSrc,
    played: u64,
}

impl Speaker {
    pub fn start(sink: Option<&str>) -> Result<Self, MediaError> {
        Self::start_on(sink, None)
    }

    /// The speakers by name ([`devices`]), or the system's default.
    pub fn start_on(sink: Option<&str>, device: Option<&str>) -> Result<Self, MediaError> {
        let rest = format!("appsrc name=source is-live=true format=time caps=audio/x-raw,format=F32LE,rate={SAMPLE_RATE},channels=1,layout=interleaved ! audioconvert ! audioresample");
        let pipeline = match sink {
            Some(sink) => pipeline(&format!("{rest} ! {sink}"))?,
            None => pipeline_with(DeviceKind::Speakers, device, "autoaudiosink", &rest, false)?,
        };
        let source = pipeline.by_name("source").and_then(|element| element.downcast::<gst_app::AppSrc>().ok()).ok_or_else(|| MediaError::GStreamer("no source".into()))?;
        // At most 40 ms wait here for the sink; past that the oldest go (speakers slower than the microphone).
        source.set_property("max-time", SPEAKER_BACKLOG.as_nanos() as u64);
        source.set_property_from_str("leaky-type", "downstream");
        on_device_timing(&pipeline);
        speakers_unsynced(&pipeline);
        pipeline.set_state(gst::State::Playing).map_err(gst_error)?;
        Ok(Self { _running: Running { pipeline, path: "", _remote: None }, source, played: 0 })
    }

    /// What waits in the speakers' `appsrc` for the sink: a backlog that grows when the speakers play slower than the
    /// microphone records.
    pub fn queued(&self) -> std::time::Duration {
        // 48 kHz mono f32: 4 bytes a sample.
        std::time::Duration::from_secs_f64(self.source.current_level_bytes() as f64 / 4.0 / SAMPLE_RATE as f64)
    }

    pub fn push(&mut self, frame: &[f32]) -> Result<(), MediaError> {
        let bytes: Vec<u8> = frame.iter().flat_map(|sample| sample.to_le_bytes()).collect();
        let mut buffer = gst::Buffer::from_mut_slice(bytes);
        {
            let buffer = buffer.get_mut().expect("a new buffer");
            let duration = gst::ClockTime::from_nseconds(frame.len() as u64 * 1_000_000_000 / SAMPLE_RATE as u64);
            buffer.set_pts(gst::ClockTime::from_nseconds(self.played * 1_000_000_000 / SAMPLE_RATE as u64));
            buffer.set_duration(duration);
        }
        self.played += frame.len() as u64;
        self.source.push_buffer(buffer).map(|_| ()).map_err(gst_error)
    }
}

/// A camera picture: I420, `width` by `height` (both even), its planes packed without padding.
#[derive(Clone, Debug)]
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// The camera, scaled to `height` at up to 30 frames a second, as wide as its own shape makes it (`width` by `height`
/// is what it is asked for first). `source` replaces it (`videotestsrc`).
pub fn camera(source: Option<&str>, width: u32, height: u32) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    camera_from(source, None, None, width, height)
}

/// The camera by name ([`devices`]), or the system's default.
///
/// The camera is asked first for I420 or NV12 at the size sent (ARCHITECTURE.md, "Video efficiency"), so that
/// where it has them, conversion and scaling pass the picture through untouched; then for any format at that size,
/// then for anything. Its picture is scaled to `height` with square pixels, so its width follows the camera's shape. What is left to do goes to `vapostproc` (the GPU) where the probe found it working, else to
/// `videoconvert` and `videoscale`, and to them too when `vapostproc` refuses this camera.
///
/// `remote`, the Camera portal's ([`camera_portal`]), is where the camera is found in a sandbox: the chosen one on
/// it, or the first. It stays open while the camera runs.
pub fn camera_from(source: Option<&str>, device: Option<&str>, remote: Option<CameraRemote>, width: u32, height: u32) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    let remote = remote.map(std::sync::Arc::new);
    capture(source, device, remote.as_ref(), width, height, true)
}

/// What the camera is asked for, best first, at the size sent.
fn camera_preferences(width: u32, height: u32) -> String {
    format!(
        "video/x-raw,format=I420,width={width},height={height}; video/x-raw,format=NV12,width={width},height={height}; \
         video/x-raw,width={width},height={height}; video/x-raw,format=I420; video/x-raw,format=NV12; video/x-raw"
    )
}

/// How long a pipeline through `vapostproc` has to give its first picture before the CPU's conversion takes over.
const POSTPROC_TRIAL: std::time::Duration = std::time::Duration::from_secs(3);

fn capture(source: Option<&str>, device: Option<&str>, remote: Option<&std::sync::Arc<CameraRemote>>, width: u32, height: u32, prefer_size: bool) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    init()?;
    let gpu = crate::probe::probe().postproc_works();
    if gpu {
        match capture_through(source, device, remote, width, height, prefer_size, true) {
            Ok(Some(running)) => return Ok(running),
            Ok(None) => {}
            Err(MediaError::NoCamera) => return Err(MediaError::NoCamera),
            Err(_) => {}
        }
    }
    capture_through(source, device, remote, width, height, prefer_size, false)?.ok_or_else(|| MediaError::GStreamer("no picture".into()))
}

/// The capture through `vapostproc` (`gpu`) or `videoconvert`; through `vapostproc`, `None` when it gave no picture
/// in its trial.
fn capture_through(source: Option<&str>, device: Option<&str>, remote: Option<&std::sync::Arc<CameraRemote>>, width: u32, height: u32, prefer_size: bool, gpu: bool) -> Result<Option<(Running, mpsc::Receiver<CameraFrame>)>, MediaError> {
    // A camera's pixels are taken as square, as a screen's are (`SQUARE_PIXELS`): PipeWire's cameras say 1/2147483647
    // too (seen with a PipeWire camera on Ubuntu 26.04 and Arch), and a webcam's are square.
    let prefer = if prefer_size { format!("capsfilter caps=\"{}\" ! {SQUARE_PIXELS} ! ", camera_preferences(width, height)) } else { String::new() };
    let convert = if gpu { "vapostproc" } else { "videoconvert ! videoscale" };
    // The height is fixed and the pixels square: the scaler gives the width that keeps the picture's own shape.
    let rest = format!("{prefer}videorate ! {convert} ! video/x-raw,format=I420,height={height},pixel-aspect-ratio=1/1,framerate=30/1 ! appsink name=sink sync=false max-buffers=2 drop=true");
    let pipeline = match (source, remote) {
        (Some(source), _) => pipeline(&format!("{source} ! {rest}"))?,
        (None, Some(remote)) => portal_pipeline(remote, device, &rest)?,
        (None, None) => pipeline_with(DeviceKind::Camera, device, "autovideosrc name=camera", &rest, true)?,
    };
    if source.is_none() && test_picture_instead(&pipeline)? {
        return Err(MediaError::NoCamera);
    }
    let sink = pipeline.by_name("sink").and_then(|element| element.downcast::<gst_app::AppSink>().ok()).ok_or_else(|| MediaError::GStreamer("no sink".into()))?;
    let (sender, receiver) = mpsc::sync_channel::<CameraFrame>(4);
    let pictured = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let first = pictured.clone();
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                let info = sample.caps().and_then(|caps| gst_video::VideoInfo::from_caps(caps).ok()).ok_or(gst::FlowError::NotNegotiated)?;
                let frame = packed_i420(buffer, &info).ok_or(gst::FlowError::Error)?;
                first.store(true, std::sync::atomic::Ordering::Relaxed);
                let _ = sender.try_send(frame);
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
    let running = Running { pipeline, path: if gpu { "vapostproc" } else { "videoconvert" }, _remote: remote.cloned() };
    running.pipeline.set_state(gst::State::Playing).map_err(gst_error)?;
    if gpu {
        // An error before the first picture (a format the GPU's converter does not take) hands over to the CPU.
        let bus = running.pipeline.bus().ok_or_else(|| MediaError::GStreamer("no bus".into()))?;
        let started = std::time::Instant::now();
        while !pictured.load(std::sync::atomic::Ordering::Relaxed) {
            if started.elapsed() > POSTPROC_TRIAL || bus.timed_pop_filtered(gst::ClockTime::from_mseconds(50), &[gst::MessageType::Error]).is_some() {
                return Ok(None);
            }
        }
    }
    Ok(Some((running, receiver)))
}

/// An I420 picture with its planes packed and its size even, as the call takes it: GStreamer pads a plane's rows to
/// four bytes (an odd width, a width whose half is odd), and a size the camera's shape makes odd loses its last row
/// or column.
fn packed_i420(buffer: &gst::BufferRef, info: &gst_video::VideoInfo) -> Option<CameraFrame> {
    use gst_video::prelude::VideoFrameExt;
    let frame = gst_video::VideoFrameRef::from_buffer_ref_readable(buffer, info).ok()?;
    let (width, height) = (info.width() & !1, info.height() & !1);
    if width == 0 || height == 0 {
        return None;
    }
    let mut data = Vec::with_capacity((width * height * 3 / 2) as usize);
    for plane in 0..3u32 {
        let (columns, rows) = if plane == 0 { (width, height) } else { (width / 2, height / 2) };
        let stride = *frame.plane_stride().get(plane as usize)? as usize;
        let bytes = frame.plane_data(plane).ok()?;
        for row in 0..rows as usize {
            data.extend_from_slice(bytes.get(row * stride..row * stride + columns as usize)?);
        }
    }
    Some(CameraFrame { width, height, data })
}

/// The camera on the Camera portal's remote: the one chosen by name where it is there, else the first PipeWire finds
/// (`pipewiresrc` with no target).
fn portal_pipeline(remote: &CameraRemote, device: Option<&str>, rest: &str) -> Result<gst::Pipeline, MediaError> {
    use std::os::fd::AsRawFd;
    let chosen = device.and_then(|name| portal_cameras().into_iter().find(|camera| camera.display_name() == name)).and_then(|camera| camera.create_element(None).ok());
    let element = match chosen {
        Some(element) => element,
        None => gst::ElementFactory::make("pipewiresrc").build().map_err(gst_error)?,
    };
    element.set_property("fd", remote.0.as_raw_fd());
    let pipeline = gst::Pipeline::new();
    let bin = gst::parse::bin_from_description(rest, true).map_err(gst_error)?;
    pipeline.add_many([&element, bin.upcast_ref()]).map_err(gst_error)?;
    element.link(&bin).map_err(gst_error)?;
    Ok(pipeline)
}

/// Whether `autovideosrc` (named `camera`) found no camera and fell back to its test picture, which would be sent
/// to everyone as the person's camera. It chooses when it gets ready. In a Flatpak the camera comes through the
/// Camera portal instead ([`camera_portal`]).
fn test_picture_instead(pipeline: &gst::Pipeline) -> Result<bool, MediaError> {
    let Some(camera) = pipeline.by_name("camera").and_then(|element| element.downcast::<gst::Bin>().ok()) else { return Ok(false) };
    pipeline.set_state(gst::State::Ready).map_err(gst_error)?;
    let fallback = camera.iterate_recurse().into_iter().flatten().any(|element| element.factory().is_some_and(|factory| factory.name() == "videotestsrc"));
    if fallback {
        let _ = pipeline.set_state(gst::State::Null);
    }
    Ok(fallback)
}

/// A screen being shared through the ScreenCast portal: the PipeWire stream it gave, kept open while this lives.
pub struct ScreenShare {
    fd: std::os::fd::OwnedFd,
    node: u32,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
    /// A whole screen or a window, as the portal tells (GNOME names neither the screen nor the window).
    pub source: SharedSource,
    closed: Option<tokio::sync::oneshot::Receiver<()>>,
}

/// What the person chose to share in the portal's chooser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SharedSource {
    Screen,
    Window,
}

impl ScreenShare {
    /// Resolves when the system ended the share by itself (GNOME's Stop in its top bar's sharing indicator), once.
    pub fn take_closed(&mut self) -> Option<tokio::sync::oneshot::Receiver<()>> {
        self.closed.take()
    }
}

impl Drop for ScreenShare {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

/// Asks the portal for a screen or a window (GNOME shows its own chooser), with the cursor drawn in.
pub async fn choose_screen() -> Result<ScreenShare, MediaError> {
    use ashpd::desktop::screencast::{CursorMode, Screencast, SelectSourcesOptions, SourceType};
    use ashpd::desktop::PersistMode;
    crate::portal::introduce().await;
    let proxy = Screencast::new().await.map_err(gst_error)?;
    let session = proxy.create_session(Default::default()).await.map_err(gst_error)?;
    proxy
        .select_sources(
            &session,
            SelectSourcesOptions::default()
                .set_cursor_mode(CursorMode::EMBEDDED)
                .set_sources(SourceType::MONITOR | SourceType::WINDOW)
                .set_multiple(false)
                .set_persist_mode(PersistMode::DoNot),
        )
        .await
        .map_err(gst_error)?;
    let response = proxy.start(&session, None, Default::default()).await.map_err(gst_error)?.response().map_err(gst_error)?;
    let stream = response.streams().first().ok_or_else(|| MediaError::GStreamer("no stream chosen".into()))?;
    let node = stream.pipe_wire_node_id();
    let source = if stream.source_type() == Some(SourceType::WINDOW) { SharedSource::Window } else { SharedSource::Screen };
    let fd = proxy.open_pipe_wire_remote(&session, Default::default()).await.map_err(gst_error)?;
    // The portal's session lasts while its task waits; dropping the share ends it. The system may end it too (its
    // Closed signal), which the share's owner hears.
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let (tell_closed, closed) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        use futures_util::StreamExt;
        let ended_by_system = async {
            match session.receive_closed().await {
                Ok(signals) => {
                    let mut signals = std::pin::pin!(signals);
                    signals.next().await;
                }
                Err(_) => std::future::pending::<()>().await,
            }
        };
        tokio::select! {
            _ = stopped => {
                let _ = session.close().await;
            }
            _ = ended_by_system => {
                let _ = tell_closed.send(());
            }
        }
        drop(proxy);
    });
    Ok(ScreenShare { fd, node, stop: Some(stop), source, closed: Some(closed) })
}

/// The shared screen's pictures, scaled to `height` and as wide as the screen's shape makes it (`width` is the
/// 16:9 width), at up to 15 a second.
pub fn screen_frames(share: &ScreenShare, width: u32, height: u32) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    use std::os::fd::AsRawFd;
    let fd = share.fd.as_raw_fd();
    // The screen comes at its own size, and is scaled here: asked for the call's size, a compositor could crop it.
    capture(Some(&format!("pipewiresrc fd={fd} path={} do-timestamp=true keepalive-time=1000 ! {SQUARE_PIXELS}", share.node)), None, None, width, height, false)
}

/// A screen's pixels are square, and a camera's. GNOME's screencast and PipeWire's cameras say 1/2147483647, which the
/// scaler cannot work with (an integer overflow), so no picture came. The converter in front (passing the pictures
/// through) keeps the setter out of the format pipewiresrc asks the compositor or the camera for: asked straight, it
/// found no stream ("target not found").
const SQUARE_PIXELS: &str = "videoconvert ! capssetter caps=\"video/x-raw,pixel-aspect-ratio=1/1\"";

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_test_picture_in_place_of_the_camera_is_noticed() {
        let fallback = pipeline("bin.( name=camera videotestsrc ) ! fakesink").unwrap();
        assert!(test_picture_instead(&fallback).unwrap());
        let real = pipeline("bin.( name=camera audiotestsrc ) ! fakesink").unwrap();
        assert!(!test_picture_instead(&real).unwrap());
        let _ = real.set_state(gst::State::Null);
    }

    #[test]
    fn pipewires_echo_cancel_is_known_by_its_group() {
        init().unwrap();
        let source = gst::Structure::builder("properties").field("node.name", "echo-cancel-source").field("node.group", "echo-cancel-2515-14").build();
        assert_eq!(echo_cancel_group(&source).as_deref(), Some("echo-cancel-2515-14"));
        let remapped = gst::Structure::builder("properties").field("node.name", "lab_mic").field("node.group", "remap-source-536870917").build();
        assert_eq!(echo_cancel_group(&remapped), None);
        let plain = gst::Structure::builder("properties").field("node.name", "alsa_input.pci").build();
        assert_eq!(echo_cancel_group(&plain), None);
        // Without an echo-cancel node, as in the tests' environment, there is none to find.
        assert!(!system_cancels_echo(Some("no such microphone"), Some("no such speakers")) || echo_cancel_present());
    }

    /// Whether this machine has PipeWire's echo-cancel set up as its default devices (a developer's own).
    fn echo_cancel_present() -> bool {
        monitor_devices(DeviceKind::Microphone).unwrap_or_default().iter().any(|device| device.properties().is_some_and(|properties| echo_cancel_group(&properties).is_some()))
    }

    #[test]
    fn a_test_tone_arrives_in_10_ms_frames() {
        let (_running, frames) = microphone(Some("audiotestsrc is-live=true freq=440 volume=0.5")).unwrap();
        let mut loud = 0;
        for _ in 0..20 {
            let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a frame");
            assert_eq!(frame.len(), FRAME);
            if frame.iter().any(|sample| sample.abs() > 0.2) {
                loud += 1;
            }
        }
        assert!(loud > 10, "the tone is there");
    }

    #[test]
    fn a_missing_device_falls_back_to_the_default_description() {
        // No device has this name: the fallback (here a test source) is used.
        let rest = format!("audioconvert ! audioresample ! audio/x-raw,format=F32LE,rate={SAMPLE_RATE},channels=1 ! fakesink");
        assert!(pipeline_with(DeviceKind::Microphone, Some("no such device"), "audiotestsrc", &rest, true).is_ok());
        let _ = devices(DeviceKind::Microphone);
    }

    #[test]
    fn frames_play_into_a_sink() {
        let mut speaker = Speaker::start(Some("fakesink sync=false")).unwrap();
        for _ in 0..50 {
            speaker.push(&[0.1; FRAME]).unwrap();
        }
    }

    #[test]
    fn a_test_camera_gives_i420_pictures() {
        let (running, frames) = camera(Some("videotestsrc is-live=true ! video/x-raw,width=320,height=180"), 640, 360).unwrap();
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!((frame.width, frame.height), (640, 360));
        assert_eq!(frame.data.len(), 640 * 360 * 3 / 2);
        assert!(!running.path().is_empty());
    }

    #[test]
    fn a_screen_with_gnomes_pixel_shape_gives_pictures() {
        // GNOME 50's screencast, as it came in the lab VM.
        let gnome = format!("videotestsrc is-live=true ! video/x-raw,format=BGRx,width=1920,height=1080,pixel-aspect-ratio=1/2147483647 ! {SQUARE_PIXELS}");
        let (_running, frames) = capture(Some(&gnome), None, None, 1280, 720, false).unwrap();
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!((frame.width, frame.height), (1280, 720));
    }

    #[test]
    fn the_sound_servers_devices_keep_their_own_timing() {
        let slave_method = |element: &gst::Element| {
            let value = element.property_value("slave-method");
            gst::glib::EnumValue::from_value(&value).map(|(_, enumerated)| enumerated.nick().to_string())
        };
        // An audio sink in the description, and one added later, as `autoaudiosink` adds its own as it starts.
        let Ok(pipeline) = pipeline("audiotestsrc is-live=true ! audioconvert ! pulsesink name=first") else { return };
        on_device_timing(&pipeline);
        let first = pipeline.by_name("first").unwrap();
        assert_eq!(slave_method(&first).as_deref(), Some("none"));
        let later = gst::ElementFactory::make("pulsesrc").build().unwrap();
        pipeline.add(&later).unwrap();
        assert_eq!(slave_method(&later).as_deref(), Some("none"));
    }

    #[test]
    fn a_camera_with_pipewires_pixel_shape_gives_pictures() {
        // The lab's PipeWire camera, as pipewiresrc gave it on Ubuntu 26.04 and Arch.
        let pipewire = "videotestsrc is-live=true ! video/x-raw,format=YUY2,width=1280,height=720,pixel-aspect-ratio=1/2147483647";
        let (_running, frames) = camera(Some(pipewire), 640, 360).unwrap();
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!((frame.width, frame.height), (640, 360));
    }

    #[test]
    fn a_camera_keeps_its_shape() {
        // 4:3 is narrower, not squashed into 16:9.
        let (_running, frames) = camera(Some("videotestsrc is-live=true ! video/x-raw,width=640,height=480"), 640, 360).unwrap();
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!((frame.width, frame.height), (480, 360));
        assert_eq!(frame.data.len(), 480 * 360 * 3 / 2);
        // A shape whose width at that height is odd, or whose rows GStreamer pads, comes packed and even.
        let (_running, frames) = camera(Some("videotestsrc is-live=true ! video/x-raw,width=301,height=200"), 640, 120).unwrap();
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!(frame.height, 120);
        assert!(frame.width % 2 == 0 && (178..=182).contains(&frame.width), "{}", frame.width);
        assert_eq!(frame.data.len(), (frame.width * frame.height * 3 / 2) as usize);
    }
}
