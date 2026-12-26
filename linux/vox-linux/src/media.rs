//! A call's microphone, speakers and camera on Linux, through GStreamer (ARCHITECTURE.md, "Linux", "Media"): what
//! the system plays and records through (PipeWire, or PulseAudio), chosen by GStreamer's `auto` elements, so the
//! system's default devices and its own echo cancellation, when set up, apply.
//!
//! The formats are the call's (`vox-call`): 48 kHz mono `f32` audio in 10 ms frames of 480 samples, and I420 video.
//! The camera is asked for one of the modes it lists, raw or MJPEG or H.264, decoded and converted on the GPU where
//! the probe found that working (`probe`), and says when it cannot start or stops. Video is scaled to the height sent
//! and keeps its own shape: a 4:3 camera gives 480x360, never a squashed 640x360.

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
    /// The camera sends nothing that can be read here: each way of asking it was refused (what it offers, and why).
    #[error("no picture format it sends can be read: {0}")]
    CameraFormat(String),
    /// Another program has the camera.
    #[error("in use by another program: {0}")]
    CameraBusy(String),
    /// The camera started and sent no picture in this many seconds.
    #[error("no picture in {0} seconds")]
    NoPicture(u64),
    /// A running pipeline stopped: an error, or its stream ended (a camera unplugged).
    #[error("stopped: {0}")]
    Stopped(String),
}

fn gst_error(error: impl std::fmt::Display) -> MediaError {
    MediaError::GStreamer(error.to_string())
}

/// GStreamer starts once per process.
pub fn init() -> Result<(), MediaError> {
    gst::init().map_err(gst_error)
}

pub(crate) fn pipeline(description: &str) -> Result<gst::Pipeline, MediaError> {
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

/// The devices of a kind, from every provider (a camera's: [`cameras`]).
fn monitor_devices(kind: DeviceKind) -> Result<Vec<gst::Device>, MediaError> {
    init()?;
    if kind == DeviceKind::Camera {
        return Ok(cameras().into_iter().map(|camera| camera.device).collect());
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
/// The cameras are those [`cameras`] offers, by the names it gives them.
pub fn devices(kind: DeviceKind) -> Vec<Device> {
    if kind == DeviceKind::Camera {
        return cameras().into_iter().map(|camera| Device { name: camera.name }).collect();
    }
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

/// A camera as the menus offer it: its name there (unique among them), and the device.
#[derive(Clone, Debug)]
struct Camera {
    name: String,
    device: gst::Device,
}

/// Which of GStreamer's device providers listed a camera.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Api {
    PipeWire,
    V4l2,
    Libcamera,
    Other,
}

/// What the choice of cameras reads of each: kept apart from `gst::Device` so it can be tested.
#[derive(Clone, Debug)]
struct CameraInfo {
    /// GStreamer's name for it (`display_name`): PipeWire's node description, a V4L2 card's, a libcamera id.
    raw_name: String,
    /// A name from its properties, for where `raw_name` is a path or an id.
    other_name: Option<String>,
    api: Api,
    /// Where it is plugged in, which orders cameras of the same name the same way each time.
    place: String,
    /// It sends grey pictures alone: an infrared camera, for face sign-in (Windows Hello).
    infrared: bool,
    /// USB vendor and product (`2e1a:4c04`), where known.
    usb: Option<String>,
    /// The system's default camera (PipeWire's `default.video.source`).
    default: bool,
}

/// Whether a device's name is a name rather than a path or an id (`/dev/video0`, libcamera's
/// `\_SB_.PCI0...-2e1a:4c04`, `usb-0000:00:14.0-1`): a word with neither a space nor a separator, or with spaces.
fn looks_like_a_name(name: &str) -> bool {
    let name = name.trim();
    !name.is_empty() && (name.contains(' ') || !name.contains(['/', '\\', ':']))
}

/// The cameras to offer, by index into `cameras`, with their names. PipeWire's, where it lists any: it owns the
/// cameras (two programs can share one through it), it names them, and its device provider already hides V4L2's
/// view of the same cameras. Without PipeWire's, a camera libcamera lists that V4L2 lists too (a USB one, by its
/// vendor and product) is offered once, as V4L2's. An infrared camera is offered only where there is no other. A
/// name that is a path or an id gives way to one from its properties, and cameras of the same name are numbered,
/// "(2)" on, in the order of where they are plugged in, so a choice kept by name finds the same one again.
fn offer(cameras: &[CameraInfo]) -> Vec<(usize, String)> {
    let through_pipewire = cameras.iter().any(|camera| camera.api == Api::PipeWire);
    let v4l2_usb: Vec<&str> = cameras.iter().filter(|camera| camera.api == Api::V4l2).filter_map(|camera| camera.usb.as_deref()).collect();
    let mut kept: Vec<usize> = (0..cameras.len())
        .filter(|&index| {
            let camera = &cameras[index];
            if through_pipewire {
                return camera.api == Api::PipeWire;
            }
            !(camera.api == Api::Libcamera && camera.usb.as_deref().is_some_and(|usb| v4l2_usb.contains(&usb)))
        })
        .collect();
    if kept.iter().any(|&index| !cameras[index].infrared) {
        kept.retain(|&index| !cameras[index].infrared);
    }
    let base = |camera: &CameraInfo| -> String {
        if looks_like_a_name(&camera.raw_name) {
            camera.raw_name.trim().to_string()
        } else {
            camera.other_name.clone().filter(|name| looks_like_a_name(name)).unwrap_or_else(|| vox_core::i18n::tr("Camera").to_string())
        }
    };
    let names: Vec<String> = kept.iter().map(|&index| base(&cameras[index])).collect();
    kept.iter()
        .enumerate()
        .map(|(position, &index)| {
            let name = &names[position];
            let mut same: Vec<usize> = (0..kept.len()).filter(|&other| names[other] == *name).collect();
            same.sort_by(|&first, &second| cameras[kept[first]].place.cmp(&cameras[kept[second]].place).then(first.cmp(&second)));
            let number = same.iter().position(|&other| other == position).unwrap_or(0);
            (index, if number == 0 { name.clone() } else { format!("{name} ({})", number + 1) })
        })
        .collect()
}

/// What [`offer`] reads of a device.
fn camera_info(device: &gst::Device) -> CameraInfo {
    let properties = device.properties();
    let text = |key: &str| properties.as_ref().and_then(|properties| properties.get::<String>(key).ok()).filter(|value| !value.trim().is_empty());
    let api = match device.type_().name() {
        "GstPipeWireDevice" => Api::PipeWire,
        "GstV4l2Device" => Api::V4l2,
        "GstLibcameraDevice" => Api::Libcamera,
        _ => Api::Other,
    };
    let raw_name = device.display_name().to_string();
    let hex = |value: String| value.trim_start_matches("0x").to_lowercase();
    let usb = match (text("device.vendor.id"), text("device.product.id")) {
        (Some(vendor), Some(product)) => Some(format!("{}:{}", hex(vendor), hex(product))),
        // libcamera's id of a USB camera ends in its vendor and product.
        _ => raw_name.rsplit_once('-').map(|(_, end)| end.to_lowercase()).filter(|end| end.len() == 9 && end.as_bytes()[4] == b':' && end.chars().filter(|c| *c != ':').all(|c| c.is_ascii_hexdigit())),
    };
    let other_name = ["device.description", "node.description", "device.product.name", "api.libcamera.model", "v4l2.device.card", "device.model"].into_iter().find_map(text);
    let place = ["device.bus-path", "device.bus_path", "api.v4l2.path", "device.path", "object.path", "api.libcamera.path"].into_iter().find_map(text).unwrap_or_else(|| raw_name.clone());
    let default = properties.as_ref().is_some_and(|properties| properties.get::<bool>("is-default").unwrap_or(false));
    CameraInfo { raw_name, other_name, api, place, infrared: device.caps().is_some_and(|caps| sends_grey_alone(&caps)), usb, default }
}

/// Caps that are grey raw pictures alone: an infrared camera's.
fn sends_grey_alone(caps: &gst::CapsRef) -> bool {
    !caps.is_empty() && !caps.is_any() && caps.iter().all(|structure| structure.name() == "video/x-raw" && { let formats = strings(structure, "format"); !formats.is_empty() && formats.iter().all(|format| format.starts_with("GRAY")) })
}

/// The cameras on offer: through the Camera portal in a sandbox, else the system's ([`system_cameras`]).
fn cameras() -> Vec<Camera> {
    if init().is_err() {
        return Vec::new();
    }
    let devices = if camera_through_portal() { portal_cameras() } else { system_cameras() };
    let infos: Vec<CameraInfo> = devices.iter().map(camera_info).collect();
    offer(&infos).into_iter().map(|(index, name)| Camera { name, device: devices[index].clone() }).collect()
}

/// The system's cameras: PipeWire's alone where it lists any, asked of its device provider by itself, so GStreamer's
/// libcamera provider (which starts libcamera's camera manager each time) is not asked; else every provider's, V4L2's
/// among them (PipeWire's provider hides those while it runs).
fn system_cameras() -> Vec<gst::Device> {
    if let Some(provider) = gst::DeviceProviderFactory::by_name("pipewiredeviceprovider") {
        let cameras: Vec<gst::Device> = provider.devices().into_iter().filter(|device| device.has_classes("Video/Source")).collect();
        if !cameras.is_empty() {
            return cameras;
        }
    }
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some(DeviceKind::Camera.class()), None);
    monitor.set_show_all_devices(true);
    if monitor.start().is_err() {
        return Vec::new();
    }
    let devices = monitor.devices().into_iter().collect();
    monitor.stop();
    devices
}

/// The camera by its name in the menus; without one, or when it is gone, the system's default camera, else the first.
fn find_camera(name: Option<&str>) -> Option<Camera> {
    let cameras = cameras();
    if let Some(camera) = name.and_then(|name| cameras.iter().find(|camera| camera.name == name)) {
        return Some(camera.clone());
    }
    cameras.iter().find(|camera| camera_info(&camera.device).default).or(cameras.first()).cloned()
}

/// The cameras as the menus offer them, with what each says it sends and how it would be asked: for the log and
/// `examples/cameras.rs`.
pub fn camera_report(width: u32, height: u32) -> String {
    let mut lines = Vec::new();
    if init().is_err() {
        return "no GStreamer".into();
    }
    let devices = if camera_through_portal() { portal_cameras() } else { system_cameras() };
    let infos: Vec<CameraInfo> = devices.iter().map(camera_info).collect();
    let offered = offer(&infos);
    for (index, (device, info)) in devices.iter().zip(&infos).enumerate() {
        let name = offered.iter().find(|(offered, _)| *offered == index).map(|(_, name)| format!("\"{name}\"")).unwrap_or_else(|| "hidden".into());
        lines.push(format!("{name}: {info:?}"));
        let caps = device.caps();
        lines.push(format!("  caps: {}", caps.as_ref().map(|caps| caps.to_string()).unwrap_or_default()));
        for plan in plans(caps.as_deref(), width, height) {
            lines.push(format!("  plan: {plan:?}"));
        }
    }
    if devices.is_empty() {
        lines.push("no cameras listed".into());
    }
    lines.join("\n")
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
pub(crate) fn pipeline_with(kind: DeviceKind, name: Option<&str>, fallback: &str, rest: &str, source_first: bool) -> Result<gst::Pipeline, MediaError> {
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

    /// What stopped the pipeline since it was last asked, if anything has: an error (a camera unplugged, taken), or
    /// the end of its stream. Without waiting; what else waits on its bus is let go.
    pub fn trouble(&self) -> Option<MediaError> {
        let message = self.pipeline.bus()?.pop_filtered(&[gst::MessageType::Error, gst::MessageType::Eos])?;
        Some(MediaError::Stopped(error_text(&message)))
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
/// What the camera sends decides how it is asked ([`plans`]): from the modes it lists (a device's caps), one is
/// chosen, raw pictures where it has them at the size sent or above and at a smooth rate, else MJPEG, else H.264,
/// each decoded before the rest. Its picture is scaled to `height` with square pixels, so its width follows the
/// camera's shape. What is left to do goes to `vapostproc` (the GPU) where the probe found it working, and MJPEG to
/// `vajpegdec` where that works, else to `jpegdec`, `videoconvert` and `videoscale`, and to them too when the GPU
/// refuses this camera.
///
/// It returns once the first picture has come, or with what kept it from coming: a camera that sends nothing it can
/// read ([`MediaError::CameraFormat`]), one in use ([`MediaError::CameraBusy`]), or one that sends no picture in
/// [`FIRST_PICTURE`] ([`MediaError::NoPicture`]). Once running, [`Running::trouble`] says when it stops.
///
/// `remote`, the Camera portal's ([`camera_portal`]), is where the camera is found in a sandbox: the chosen one on
/// it, or the default. It stays open while the camera runs.
pub fn camera_from(source: Option<&str>, device: Option<&str>, remote: Option<CameraRemote>, width: u32, height: u32) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    init()?;
    let source = match (source, remote) {
        (Some(description), _) => CameraSource::Description(description.to_string()),
        (None, Some(remote)) => CameraSource::Portal(std::sync::Arc::new(remote), find_camera(device).map(|camera| camera.device)),
        // None listed: none to open (`autovideosrc` would take PipeWire's source with no camera behind it, which
        // fails only once its connection gives up, half a minute later).
        (None, None) => CameraSource::Device(find_camera(device).ok_or(MediaError::NoCamera)?),
    };
    capture_camera(&source, source.offered(), width, height, FIRST_PICTURE)
}

/// How long a camera has to give its first picture once asked, before it is reported as sending none.
pub const FIRST_PICTURE: std::time::Duration = std::time::Duration::from_secs(8);

/// How long a running camera may send no picture before it is taken as stopped: unplugged, taken by another program,
/// or hung, where its pipeline says nothing ([`Running::trouble`] has what it says).
pub const CAMERA_STALL: std::time::Duration = std::time::Duration::from_secs(6);

/// [`MediaError::Stopped`] when the last picture came longer than [`CAMERA_STALL`] ago.
pub fn stalled(last_picture: std::time::Instant) -> Option<MediaError> {
    (last_picture.elapsed() > CAMERA_STALL).then(|| MediaError::Stopped(format!("no picture for {} seconds", CAMERA_STALL.as_secs())))
}

/// Where a camera's pictures come from.
enum CameraSource {
    /// A GStreamer description standing in for the camera (`videotestsrc`; `VOX_NUBIS_CAMERA`).
    Description(String),
    /// A camera the system lists ([`cameras`]).
    Device(Camera),
    /// The Camera portal's remote, with the camera listed on it when there is one (else PipeWire's default there).
    Portal(std::sync::Arc<CameraRemote>, Option<gst::Device>),
}

impl CameraSource {
    /// What the camera says it sends, where it says: a device's caps, or what a description's last element offers.
    fn offered(&self) -> Option<gst::Caps> {
        let caps = match self {
            CameraSource::Description(description) => description_caps(description),
            CameraSource::Device(camera) => camera.device.caps(),
            CameraSource::Portal(_, device) => device.as_ref().and_then(gst::Device::caps),
        };
        caps.filter(|caps| !caps.is_any() && !caps.is_empty())
    }

    /// For the log.
    fn label(&self) -> String {
        match self {
            CameraSource::Description(description) => description.clone(),
            CameraSource::Device(camera) => camera.name.clone(),
            CameraSource::Portal(_, Some(device)) => device.display_name().to_string(),
            CameraSource::Portal(_, None) => "the portal's camera".into(),
        }
    }

    /// The pipeline of the camera's element and `rest`.
    fn pipeline(&self, rest: &str) -> Result<gst::Pipeline, MediaError> {
        let element = match self {
            CameraSource::Description(description) => return pipeline(&format!("{description} ! {rest}")),
            CameraSource::Device(camera) => camera.device.create_element(None).map_err(gst_error)?,
            CameraSource::Portal(remote, device) => {
                use std::os::fd::AsRawFd;
                let element = match device.as_ref().and_then(|device| device.create_element(None).ok()) {
                    Some(element) => element,
                    None => gst::ElementFactory::make("pipewiresrc").build().map_err(gst_error)?,
                };
                element.set_property("fd", remote.0.as_raw_fd());
                element
            }
        };
        let pipeline = gst::Pipeline::new();
        let bin = gst::parse::bin_from_description(rest, true).map_err(gst_error)?;
        pipeline.add_many([&element, bin.upcast_ref()]).map_err(gst_error)?;
        element.link(&bin).map_err(gst_error)?;
        Ok(pipeline)
    }

    fn remote(&self) -> Option<std::sync::Arc<CameraRemote>> {
        match self {
            CameraSource::Portal(remote, _) => Some(remote.clone()),
            _ => None,
        }
    }
}

/// What a description's last element offers, asked once it is ready (a test camera's forced caps).
fn description_caps(description: &str) -> Option<gst::Caps> {
    let bin = gst::parse::bin_from_description(description, true).ok()?;
    bin.set_state(gst::State::Ready).ok()?;
    let caps = bin.static_pad("src").map(|pad| pad.query_caps(None));
    let _ = bin.set_state(gst::State::Null);
    caps
}

/// What a camera sends: pictures as they are, or compressed by the camera (MJPEG, H.264), decoded here first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Encoding {
    Raw,
    Jpeg,
    H264,
}

impl Encoding {
    const ALL: [Encoding; 3] = [Encoding::Raw, Encoding::Jpeg, Encoding::H264];

    fn of(media_type: &str) -> Option<Self> {
        match media_type {
            "video/x-raw" => Some(Encoding::Raw),
            "image/jpeg" => Some(Encoding::Jpeg),
            "video/x-h264" => Some(Encoding::H264),
            _ => None,
        }
    }

    fn media_type(self) -> &'static str {
        match self {
            Encoding::Raw => "video/x-raw",
            Encoding::Jpeg => "image/jpeg",
            Encoding::H264 => "video/x-h264",
        }
    }
}

/// One way a camera can send, as its caps list it: a format at a size and a rate (`None`: a variable rate).
#[derive(Clone, Debug, PartialEq)]
struct Mode {
    encoding: Encoding,
    /// A raw picture's format (`YUY2`, `NV12`).
    format: Option<String>,
    width: i32,
    height: i32,
    framerate: Option<gst::Fraction>,
}

impl Mode {
    fn fps(&self) -> Option<f64> {
        self.framerate.filter(|rate| rate.numer() > 0 && rate.denom() > 0).map(|rate| f64::from(rate.numer()) / f64::from(rate.denom()))
    }

    /// The caps that ask the camera for this mode alone.
    fn caps(&self) -> String {
        let mut caps = self.encoding.media_type().to_string();
        if let Some(format) = &self.format {
            caps.push_str(&format!(",format={format}"));
        }
        caps.push_str(&format!(",width={},height={}", self.width, self.height));
        if let Some(rate) = self.framerate.filter(|rate| rate.numer() > 0) {
            caps.push_str(&format!(",framerate={}/{}", rate.numer(), rate.denom()));
        }
        caps
    }
}

/// A way of asking the camera, and how what it sends is decoded.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Plan {
    encoding: Encoding,
    caps: String,
}

/// The modes a camera's caps list, in system memory, each size as listed (a range: the size wanted, within it), each
/// with the rate chosen for it ([`rate_for`]). Formats nothing here converts (Bayer, a GPU's own) are left out.
fn modes(caps: &gst::CapsRef, width: i32, height: i32) -> Vec<Mode> {
    let mut modes = Vec::new();
    for (structure, features) in caps.iter_with_features() {
        if !(features.is_empty() || features.contains("memory:SystemMemory")) {
            continue;
        }
        let Some(encoding) = Encoding::of(structure.name()) else { continue };
        let formats: Vec<Option<String>> = match encoding {
            Encoding::Raw => strings(structure, "format").into_iter().filter(|format| readable_format(format)).map(Some).collect(),
            _ => vec![None],
        };
        let widths = sizes(structure, "width", width);
        let heights = sizes(structure, "height", height);
        let framerate = structure.value("framerate").ok().and_then(rate_for);
        for format in &formats {
            for (&mode_width, &mode_height) in widths.iter().flat_map(|width| heights.iter().map(move |height| (width, height))) {
                modes.push(Mode { encoding, format: format.clone(), width: mode_width, height: mode_height, framerate });
            }
        }
    }
    modes
}

/// A field's strings: one, or a list of them.
fn strings(structure: &gst::StructureRef, field: &str) -> Vec<String> {
    if let Ok(one) = structure.get::<String>(field) {
        return vec![one];
    }
    structure.get::<gst::List>(field).map(|list| list.iter().filter_map(|value| value.get::<String>().ok()).collect()).unwrap_or_default()
}

/// A raw format `videoconvert` takes.
fn readable_format(format: &str) -> bool {
    !matches!(gst_video::VideoFormat::from_string(format), gst_video::VideoFormat::Unknown | gst_video::VideoFormat::Encoded | gst_video::VideoFormat::DmaDrm)
}

/// A size field's values: one, a list, or from a range the one wanted, kept within it.
fn sizes(structure: &gst::StructureRef, field: &str, wanted: i32) -> Vec<i32> {
    if let Ok(one) = structure.get::<i32>(field) {
        return vec![one];
    }
    if let Ok(range) = structure.get::<gst::IntRange<i32>>(field) {
        return vec![wanted.clamp(range.min(), range.max())];
    }
    if let Ok(list) = structure.get::<gst::List>(field) {
        return list.iter().filter_map(|value| value.get::<i32>().ok()).collect();
    }
    Vec::new()
}

/// The rate a mode is asked for: the fastest up to 30 a second (29.97 too), else the slowest above it; from a range,
/// 30 where it holds it. `None` for a variable rate (0/1), which is left to the camera.
fn rate_for(value: &gst::glib::SendValue) -> Option<gst::Fraction> {
    let fps = |rate: &gst::Fraction| f64::from(rate.numer()) / f64::from(rate.denom().max(1));
    let pick = |rates: Vec<gst::Fraction>| -> Option<gst::Fraction> {
        let rates: Vec<gst::Fraction> = rates.into_iter().filter(|rate| rate.numer() > 0 && rate.denom() > 0).collect();
        let at_most = rates.iter().filter(|rate| fps(rate) <= 30.01).max_by(|first, second| fps(first).total_cmp(&fps(second)));
        at_most.or_else(|| rates.iter().min_by(|first, second| fps(first).total_cmp(&fps(second)))).copied()
    };
    if let Ok(rate) = value.get::<gst::Fraction>() {
        return pick(vec![rate]);
    }
    if let Ok(list) = value.get::<gst::List>() {
        return pick(list.iter().filter_map(|value| value.get::<gst::Fraction>().ok()).collect());
    }
    if let Ok(range) = value.get::<gst::FractionRange>() {
        let (min, max) = (range.min(), range.max());
        let thirty = gst::Fraction::new(30, 1);
        return if fps(&max) < 30.0 { pick(vec![max]) } else if fps(&min) > 30.0 { pick(vec![min]) } else { Some(thirty) };
    }
    None
}

/// The mode a camera is asked for, to send `width` by `height`: first a smooth rate (24 a second or more, then 15),
/// then a size at least as high as the one sent (scaled down, never up, where it can be), then raw over MJPEG over
/// H.264 (nothing to decode), then the size sent itself, then its shape, then the smallest such size (no 4K decoded
/// to send 360 lines where 720p is there), then I420 and NV12 (nothing to convert) over the other formats, and a
/// grey picture (an infrared camera's) last.
fn best_mode(modes: &[Mode], width: i32, height: i32) -> Option<Mode> {
    let shape = f64::from(width) / f64::from(height.max(1));
    modes
        .iter()
        .min_by_key(|mode| {
            let smooth = match mode.fps() {
                Some(fps) if fps >= 23.5 => 0,
                Some(fps) if fps >= 14.5 => 1,
                None => 1,
                Some(_) => 2,
            };
            let high_enough = mode.height >= height;
            let exact = (mode.width, mode.height) == (width, height);
            let same_shape = (f64::from(mode.width) / f64::from(mode.height.max(1)) - shape).abs() < 0.01;
            let size = if high_enough { i64::from(mode.height) * 100_000 + i64::from(mode.width) } else { -(i64::from(mode.height) * 100_000 + i64::from(mode.width)) };
            let format = match mode.format.as_deref() {
                None | Some("I420") => 0,
                Some("NV12") => 1,
                Some("YUY2") => 2,
                Some(format) if format.starts_with("GRAY") => 4,
                Some(_) => 3,
            };
            let faster = -(mode.fps().unwrap_or(0.0) * 1000.0) as i64;
            (smooth, !high_enough, mode.encoding, !exact, !same_shape, size, format, faster)
        })
        .cloned()
}

/// What the camera is asked for, best first. From what it says it sends, the best mode alone ([`best_mode`]), then,
/// should that be refused, each kind it sends asked loosely; knowing nothing of it, raw, then MJPEG, then H.264, each
/// asked loosely ([`loose_caps`]), as a camera whose device has no caps, or the portal's default, is.
fn plans(offered: Option<&gst::CapsRef>, width: u32, height: u32) -> Vec<Plan> {
    let (width, height) = (width as i32, height as i32);
    let loose = |encoding: Encoding| Plan { encoding, caps: loose_caps(encoding, width, height) };
    let modes = offered.map(|caps| modes(caps, width, height)).unwrap_or_default();
    match best_mode(&modes, width, height) {
        Some(best) => std::iter::once(Plan { encoding: best.encoding, caps: best.caps() })
            .chain(Encoding::ALL.into_iter().filter(|encoding| modes.iter().any(|mode| mode.encoding == *encoding)).map(loose))
            .collect(),
        None => Encoding::ALL.into_iter().map(loose).collect(),
    }
}

/// A kind of picture asked loosely, best first: raw I420 or NV12 at the size sent, any raw at that size, then I420 or
/// NV12, then any (where conversion and scaling pass the picture through untouched, ARCHITECTURE.md, "Video
/// efficiency"); compressed, at the size sent, then 720p, then from the height sent to 1080, then any.
fn loose_caps(encoding: Encoding, width: i32, height: i32) -> String {
    match encoding {
        Encoding::Raw => format!(
            "video/x-raw,format=I420,width={width},height={height}; video/x-raw,format=NV12,width={width},height={height}; \
             video/x-raw,width={width},height={height}; video/x-raw,format=I420; video/x-raw,format=NV12; video/x-raw"
        ),
        compressed => {
            let kind = compressed.media_type();
            format!("{kind},width={width},height={height}; {kind},width=1280,height=720; {kind},height=[{height},1080]; {kind}")
        }
    }
}

/// How long a pipeline through the GPU has to give its first picture before the CPU's conversion takes over.
const POSTPROC_TRIAL: std::time::Duration = std::time::Duration::from_secs(3);

/// The decoder in front of the conversion for what the camera sends, on the GPU (`gpu`) where the probe found one
/// working; `Err` with why where there is none.
fn decoder(encoding: Encoding, gpu: bool) -> Result<String, String> {
    use crate::probe::{Codec, Direction};
    match encoding {
        Encoding::Raw => Ok(String::new()),
        // `vajpegdec` takes parsed JPEG alone. A camera's MJPEG has a broken picture now and then (a USB hiccup):
        // `jpegdec` drops it and goes on, rather than stopping after ten.
        Encoding::Jpeg if gpu && crate::probe::probe().jpeg_works() => Ok("jpegparse ! vajpegdec ! ".into()),
        Encoding::Jpeg => Ok("jpegdec max-errors=-1 ! ".into()),
        Encoding::H264 => {
            let row = crate::probe::probe().row(Codec::H264, Direction::Decode);
            let path = if gpu { row.and_then(|row| row.best.as_ref()) } else { row.and_then(|row| row.software.as_ref()) };
            path.map(|path| format!("h264parse ! {} ! ", path.element)).ok_or_else(|| "no H.264 decoder here (OpenH264's or FFmpeg's GStreamer plugin)".to_string())
        }
    }
}

/// Whether the GPU's path differs from the CPU's for this kind of picture: `vapostproc`, or its decoder.
fn gpu_helps(encoding: Encoding) -> bool {
    use crate::probe::{Codec, Direction};
    let probe = crate::probe::probe();
    probe.postproc_works()
        || match encoding {
            Encoding::Raw => false,
            Encoding::Jpeg => probe.jpeg_works(),
            Encoding::H264 => probe.best(Codec::H264, Direction::Decode).is_some_and(|path| path.backend.is_hardware()),
        }
}

/// The camera, by plans and paths: each plan on the GPU where that helps, then on the CPU. A plan the camera refuses
/// (it sends nothing of the kind, or nothing decodes it) gives way to the next; a camera in use, or one that sends
/// no picture in `first_picture`, ends it. `offered` is what it says it sends ([`CameraSource::offered`]).
fn capture_camera(source: &CameraSource, offered: Option<gst::Caps>, width: u32, height: u32, first_picture: std::time::Duration) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    let plans = plans(offered.as_deref(), width, height);
    let mut refused = Vec::new();
    for plan in &plans {
        let gpu_first = gpu_helps(plan.encoding);
        for gpu in [true, false] {
            if gpu && !gpu_first {
                continue;
            }
            let decode = match decoder(plan.encoding, gpu) {
                Ok(decode) => decode,
                Err(why) => {
                    refused.push(format!("{}: {why}", plan.caps));
                    continue;
                }
            };
            let postproc = gpu && crate::probe::probe().postproc_works();
            let convert = if postproc { "vapostproc" } else { "videoconvert ! videoscale" };
            // A camera's pixels are taken as square, as a screen's are (`SQUARE_PIXELS`): PipeWire's cameras say
            // 1/2147483647 too (seen with a PipeWire camera on Ubuntu 26.04 and Arch), and a webcam's are square.
            // The height is fixed and the pixels square: the scaler gives the width that keeps the picture's own shape.
            let rest = format!(
                "capsfilter caps=\"{}\" ! {decode}{SQUARE_PIXELS} ! videorate ! {convert} ! video/x-raw,format=I420,height={height},pixel-aspect-ratio=1/1,framerate=30/1 ! appsink name=sink sync=false max-buffers=2 drop=true",
                plan.caps
            );
            let wait = if gpu { POSTPROC_TRIAL } else { first_picture };
            match start(source.pipeline(&rest), if postproc { "vapostproc" } else { "videoconvert" }, source.remote(), Some(wait)) {
                Attempt::Started(running, frames) => {
                    log::info!("camera: {}: {} through {decode}{convert}", source.label(), plan.caps);
                    return Ok((running, frames));
                }
                Attempt::Refused(why) => {
                    gst::glib::g_info!("vox-nubis", "camera: {} refused {}: {why}", source.label(), plan.caps);
                    refused.push(format!("{}: {why}", plan.caps));
                }
                // The GPU's path failed: the CPU's tries.
                Attempt::Failed(_) if gpu => {}
                Attempt::Failed(error) => return Err(error),
            }
        }
    }
    let offered = offered.map(|caps| caps.to_string()).unwrap_or_else(|| "nothing said".into());
    Err(MediaError::CameraFormat(format!("it offers {offered}; {}", refused.join("; "))))
}

/// How a pipeline's start went.
enum Attempt {
    Started(Running, mpsc::Receiver<CameraFrame>),
    /// The source sends nothing this pipeline takes, or the pipeline lacks an element: another may do.
    Refused(String),
    Failed(MediaError),
}

/// What an error says about a camera's start.
#[derive(Debug, PartialEq, Eq)]
enum Failure {
    /// Negotiation failed, or an element is missing: another plan may work.
    Refused,
    /// Another program has the camera.
    Busy,
    Other,
}

/// An error's text (with its debug line), as GStreamer and PipeWire word it, sorted.
fn failure(text: &str) -> Failure {
    let text = text.to_lowercase();
    if text.contains("busy") {
        Failure::Busy
    } else if ["no more input formats", "not-negotiated", "not negotiated", "could not link", "no element", "no such element", "flow-return=(int)-4"].iter().any(|sign| text.contains(sign)) {
        Failure::Refused
    } else {
        Failure::Other
    }
}

/// An error message's text, its debug line and details, for the log and [`failure`].
pub(crate) fn error_text(message: &gst::Message) -> String {
    match message.view() {
        gst::MessageView::Error(error) => {
            let mut text = error.error().to_string();
            if let Some(debug) = error.debug() {
                text.push_str(&format!(" ({debug})"));
            }
            if let Some(details) = error.details() {
                text.push_str(&format!(" {details}"));
            }
            if error.error().matches(gst::StreamError::Format) || error.error().matches(gst::CoreError::Negotiation) {
                text.push_str(" not-negotiated");
            }
            if error.error().matches(gst::ResourceError::Busy) {
                text.push_str(" busy");
            }
            text
        }
        gst::MessageView::Eos(_) => "the stream ended".into(),
        _ => String::new(),
    }
}

/// Starts a pipeline built for an appsink named `sink` that takes I420, and with `wait`, waits for its first picture
/// or its first error.
fn start(pipeline: Result<gst::Pipeline, MediaError>, path: &'static str, remote: Option<std::sync::Arc<CameraRemote>>, wait: Option<std::time::Duration>) -> Attempt {
    let pipeline = match pipeline {
        Ok(pipeline) => pipeline,
        Err(MediaError::GStreamer(why)) if failure(&why) == Failure::Refused => return Attempt::Refused(why),
        Err(error) => return Attempt::Failed(error),
    };
    let Some(sink) = pipeline.by_name("sink").and_then(|element| element.downcast::<gst_app::AppSink>().ok()) else {
        return Attempt::Failed(MediaError::GStreamer("no sink".into()));
    };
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
    let running = Running { pipeline, path, _remote: remote };
    let Some(bus) = running.pipeline.bus() else { return Attempt::Failed(MediaError::GStreamer("no bus".into())) };
    // A pipeline that failed is stopped on a thread of its own: PipeWire's source that lost its camera takes half a
    // minute to stop ("target not found"), which would hold back the next plan and the person's message.
    let failed = |running: Running, text: String| {
        crate::teardown::spawn(move || drop(running));
        match failure(&text) {
            Failure::Refused => Attempt::Refused(text),
            Failure::Busy => Attempt::Failed(MediaError::CameraBusy(text)),
            Failure::Other => Attempt::Failed(MediaError::GStreamer(text)),
        }
    };
    if let Err(error) = running.pipeline.set_state(gst::State::Playing) {
        let text = bus.pop_filtered(&[gst::MessageType::Error]).map(|message| error_text(&message)).unwrap_or_else(|| error.to_string());
        return failed(running, text);
    }
    if let Some(wait) = wait {
        let started = std::time::Instant::now();
        while !pictured.load(std::sync::atomic::Ordering::Relaxed) {
            if let Some(message) = bus.timed_pop_filtered(gst::ClockTime::from_mseconds(50), &[gst::MessageType::Error, gst::MessageType::Eos]) {
                return failed(running, error_text(&message));
            }
            if started.elapsed() > wait {
                crate::teardown::spawn(move || drop(running));
                return Attempt::Failed(MediaError::NoPicture(wait.as_secs()));
            }
        }
    }
    Attempt::Started(running, receiver)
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
    let _ = width;
    capture_screen(&format!("pipewiresrc fd={fd} path={} do-timestamp=true keepalive-time=1000 ! {SQUARE_PIXELS}", share.node), height)
}

/// A screen's pictures from `description`, scaled to `height`: through `vapostproc` where the probe found it working
/// and it gives a picture in its trial, else through `videoconvert` and `videoscale`, started without waiting.
fn capture_screen(description: &str, height: u32) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    init()?;
    let rest = |convert: &str| format!("{description} ! videorate ! {convert} ! video/x-raw,format=I420,height={height},pixel-aspect-ratio=1/1,framerate=30/1 ! appsink name=sink sync=false max-buffers=2 drop=true");
    if crate::probe::probe().postproc_works() {
        if let Attempt::Started(running, frames) = start(pipeline(&rest("vapostproc")), "vapostproc", None, Some(POSTPROC_TRIAL)) {
            return Ok((running, frames));
        }
    }
    match start(pipeline(&rest("videoconvert ! videoscale")), "videoconvert", None, None) {
        Attempt::Started(running, frames) => Ok((running, frames)),
        Attempt::Refused(why) => Err(MediaError::GStreamer(why)),
        Attempt::Failed(error) => Err(error),
    }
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
        let _settled = crate::teardown::SettleAtEnd;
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
        let _settled = crate::teardown::SettleAtEnd;
        let mut speaker = Speaker::start(Some("fakesink sync=false")).unwrap();
        for _ in 0..50 {
            speaker.push(&[0.1; FRAME]).unwrap();
        }
    }

    #[test]
    fn a_test_camera_gives_i420_pictures() {
        let _settled = crate::teardown::SettleAtEnd;
        let (running, frames) = camera(Some("videotestsrc is-live=true ! video/x-raw,width=320,height=180"), 640, 360).unwrap();
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!((frame.width, frame.height), (640, 360));
        assert_eq!(frame.data.len(), 640 * 360 * 3 / 2);
        assert!(!running.path().is_empty());
    }

    #[test]
    fn a_screen_with_gnomes_pixel_shape_gives_pictures() {
        let _settled = crate::teardown::SettleAtEnd;
        // GNOME 50's screencast, as it came in the lab VM.
        let gnome = format!("videotestsrc is-live=true ! video/x-raw,format=BGRx,width=1920,height=1080,pixel-aspect-ratio=1/2147483647 ! {SQUARE_PIXELS}");
        let (_running, frames) = capture_screen(&gnome, 720).unwrap();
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
        let _settled = crate::teardown::SettleAtEnd;
        // The lab's PipeWire camera, as pipewiresrc gave it on Ubuntu 26.04 and Arch.
        let pipewire = "videotestsrc is-live=true ! video/x-raw,format=YUY2,width=1280,height=720,pixel-aspect-ratio=1/2147483647";
        let (_running, frames) = camera(Some(pipewire), 640, 360).unwrap();
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!((frame.width, frame.height), (640, 360));
    }

    #[test]
    fn a_camera_keeps_its_shape() {
        let _settled = crate::teardown::SettleAtEnd;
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

    // The cameras people have, as their caps say what they send (the first release's sanity matrix of cameras).

    fn caps(text: &str) -> gst::Caps {
        init().unwrap();
        text.parse().unwrap()
    }

    fn first_plan(offered: &str) -> Plan {
        plans(Some(&caps(offered)), 640, 360).remove(0)
    }

    /// The maintainer's Insta360 Link 2, as `v4l2-ctl --list-formats-ext` lists it: MJPEG and H.264, no raw format.
    const INSTA360: &str = "image/jpeg, width=1920, height=1080, framerate={ 60/1, 50/1, 30/1, 25/1, 24/1 }; \
        image/jpeg, width=1920, height=1440, framerate={ 60/1, 50/1, 30/1, 25/1, 24/1 }; \
        image/jpeg, width=1280, height=720, framerate={ 60/1, 50/1, 30/1, 25/1, 24/1 }; \
        image/jpeg, width=1280, height=960, framerate={ 60/1, 50/1, 30/1, 25/1, 24/1 }; \
        image/jpeg, width=3840, height=2160, framerate={ 30/1, 25/1, 24/1 }; \
        video/x-h264, width=3840, height=2160, framerate={ 30/1, 25/1, 24/1 }; \
        video/x-h264, width=1920, height=1080, framerate={ 60/1, 50/1, 30/1, 25/1, 24/1 }; \
        video/x-h264, width=1280, height=720, framerate={ 60/1, 50/1, 30/1, 25/1, 24/1 }";

    #[test]
    fn a_camera_with_mjpeg_alone_is_asked_for_720p_mjpeg_at_30() {
        let plans = plans(Some(&caps(INSTA360)), 640, 360);
        assert_eq!(plans[0], Plan { encoding: Encoding::Jpeg, caps: "image/jpeg,width=1280,height=720,framerate=30/1".into() });
        // Should that be refused, MJPEG and H.264 asked loosely; never raw, which it does not send.
        assert_eq!(plans.iter().skip(1).map(|plan| plan.encoding).collect::<Vec<_>>(), [Encoding::Jpeg, Encoding::H264]);
    }

    #[test]
    fn mjpeg_is_never_4k_where_a_smaller_size_is_there() {
        assert_eq!(first_plan("image/jpeg, width=3840, height=2160, framerate=30/1; image/jpeg, width=1920, height=1080, framerate=30/1").caps, "image/jpeg,width=1920,height=1080,framerate=30/1");
        // 4K alone is taken, as there is nothing else.
        assert_eq!(first_plan("image/jpeg, width=3840, height=2160, framerate={ 30/1, 24/1 }").caps, "image/jpeg,width=3840,height=2160,framerate=30/1");
    }

    #[test]
    fn raw_at_a_low_size_alone_is_taken() {
        assert_eq!(first_plan("video/x-raw, format=YUY2, width=640, height=480, framerate={ 30/1, 15/1 }; video/x-raw, format=YUY2, width=320, height=240, framerate=30/1").caps, "video/x-raw,format=YUY2,width=640,height=480,framerate=30/1");
        // Below the height sent, the largest.
        assert_eq!(first_plan("video/x-raw, format=YUY2, width=320, height=240, framerate=30/1; video/x-raw, format=YUY2, width=160, height=120, framerate=30/1").caps, "video/x-raw,format=YUY2,width=320,height=240,framerate=30/1");
    }

    #[test]
    fn a_cheap_webcam_gives_raw_where_it_is_smooth_and_mjpeg_where_raw_is_slow() {
        // Raw at 720p only at 10 a second (USB 2's bandwidth), at 480p at 30, and MJPEG at 720p at 30: raw at 480p,
        // as high as is sent and nothing to decode.
        let cheap = "video/x-raw, format=YUY2, width=1280, height=720, framerate={ 10/1, 5/1 }; video/x-raw, format=YUY2, width=640, height=480, framerate=30/1; image/jpeg, width=1280, height=720, framerate=30/1";
        assert_eq!(first_plan(cheap).caps, "video/x-raw,format=YUY2,width=640,height=480,framerate=30/1");
        // Raw smooth only at 240 lines: MJPEG at 720p, rather than upscaling or 10 a second.
        let cheaper = "video/x-raw, format=YUY2, width=1280, height=720, framerate=10/1; video/x-raw, format=YUY2, width=320, height=240, framerate=30/1; image/jpeg, width=1280, height=720, framerate=30/1";
        assert_eq!(first_plan(cheaper).caps, "image/jpeg,width=1280,height=720,framerate=30/1");
    }

    #[test]
    fn the_size_sent_and_formats_with_nothing_to_convert_come_first() {
        let camera = "video/x-raw, format=YUY2, width=640, height=360, framerate=30/1; video/x-raw, format=NV12, width=640, height=360, framerate=30/1; video/x-raw, format=NV12, width=1280, height=720, framerate=30/1";
        assert_eq!(first_plan(camera).caps, "video/x-raw,format=NV12,width=640,height=360,framerate=30/1");
        let formats = "video/x-raw, format={ YUY2, BGRx, I420 }, width=1280, height=720, framerate=30/1";
        assert_eq!(first_plan(formats).caps, "video/x-raw,format=I420,width=1280,height=720,framerate=30/1");
        // The shape sent (16:9) over a smaller size of another, so the picture fills the tile.
        let shapes = "video/x-raw, format=YUY2, width=1280, height=720, framerate=30/1; video/x-raw, format=YUY2, width=640, height=480, framerate=30/1";
        assert_eq!(first_plan(shapes).caps, "video/x-raw,format=YUY2,width=1280,height=720,framerate=30/1");
    }

    #[test]
    fn odd_rates_are_asked_as_the_camera_has_them() {
        let rate = |framerate: &str| first_plan(&format!("video/x-raw, format=YUY2, width=640, height=360, framerate={framerate}")).caps;
        assert!(rate("{ 30000/1001, 15/1 }").ends_with("framerate=30000/1001"));
        assert!(rate("24/1").ends_with("framerate=24/1"));
        assert!(rate("15/1").ends_with("framerate=15/1"));
        // Faster than sent alone: as it is (the rest is dropped).
        assert!(rate("60/1").ends_with("framerate=60/1"));
        assert!(rate("[ 1/1, 60/1 ]").ends_with("framerate=30/1"));
        assert!(rate("[ 5/1, 15/1 ]").ends_with("framerate=15/1"));
        // A variable rate is left to the camera.
        assert_eq!(rate("0/1"), "video/x-raw,format=YUY2,width=640,height=360");
        // A smooth rate wins over a larger size.
        assert_eq!(first_plan("video/x-raw, format=YUY2, width=1280, height=720, framerate=7/1; video/x-raw, format=YUY2, width=640, height=360, framerate=25/1").caps, "video/x-raw,format=YUY2,width=640,height=360,framerate=25/1");
    }

    #[test]
    fn any_size_is_asked_at_the_size_sent() {
        // A virtual camera, or libcamera's: a range of sizes.
        assert_eq!(first_plan("video/x-raw, format=YUY2, width=[ 1, 4096 ], height=[ 1, 2160 ], framerate=[ 0/1, 60/1 ]").caps, "video/x-raw,format=YUY2,width=640,height=360,framerate=30/1");
    }

    #[test]
    fn h264_alone_is_asked_for_and_unknown_caps_take_the_ladder() {
        assert_eq!(first_plan("video/x-h264, stream-format=byte-stream, width=1920, height=1080, framerate=30/1; video/x-h264, width=1280, height=720, framerate=30/1").caps, "video/x-h264,width=1280,height=720,framerate=30/1");
        // Nothing said, or nothing readable (Bayer, a GPU's memory): raw, MJPEG, then H.264, each loosely.
        for offered in [None, Some(caps("video/x-bayer, format=rggb, width=640, height=480")), Some(caps("video/x-raw(memory:DMABuf), format=DMA_DRM, width=640, height=480"))] {
            let plans = plans(offered.as_deref(), 640, 360);
            assert_eq!(plans.iter().map(|plan| plan.encoding).collect::<Vec<_>>(), Encoding::ALL);
            assert!(plans[0].caps.starts_with("video/x-raw,format=I420,width=640,height=360"));
        }
    }

    #[test]
    fn an_infrared_camera_is_known_by_its_grey_pictures() {
        let _settled = crate::teardown::SettleAtEnd;
        assert!(sends_grey_alone(&caps("video/x-raw, format=GRAY8, width=640, height=360, framerate=30/1")));
        assert!(sends_grey_alone(&caps("video/x-raw, format={ GRAY8, GRAY16_LE }, width=340, height=340")));
        assert!(!sends_grey_alone(&caps("video/x-raw, format=GRAY8, width=640, height=360; image/jpeg, width=1280, height=720")));
        assert!(!sends_grey_alone(&caps("video/x-raw, format=YUY2, width=640, height=360")));
        // Alone, it is taken all the same.
        assert_eq!(first_plan("video/x-raw, format=GRAY8, width=640, height=360, framerate=30/1").caps, "video/x-raw,format=GRAY8,width=640,height=360,framerate=30/1");
    }

    fn info(raw_name: &str, api: Api, place: &str) -> CameraInfo {
        CameraInfo { raw_name: raw_name.into(), other_name: None, api, place: place.into(), infrared: false, usb: None, default: false }
    }

    fn names(cameras: &[CameraInfo]) -> Vec<String> {
        offer(cameras).into_iter().map(|(_, name)| name).collect()
    }

    #[test]
    fn a_path_or_an_id_is_not_a_name() {
        for id in ["\\_SB_.PCI0.GPP7.UP00.DP60.XH00.RHUB.POTA-3.1.4:1.0-2e1a:4c04", "/dev/video0", "usb-0000:00:14.0-1", "/base/soc/i2c0mux/i2c@1/imx219@10", "", "  "] {
            assert!(!looks_like_a_name(id), "{id}");
        }
        for name in ["Insta360 Link 2 (V4L2)", "lab-camera", "Integrated_Webcam_HD: Integrate", "HD Pro Webcam C920", "OBS Virtual Camera"] {
            assert!(looks_like_a_name(name), "{name}");
        }
    }

    #[test]
    fn pipewires_cameras_hide_libcameras_duplicate() {
        // As on atlas: PipeWire's V4L2 node, and GStreamer's own libcamera provider's view of the same camera.
        let mut libcamera = info("\\_SB_.PCI0.GPP7.UP00.DP60.XH00.RHUB.POTA-3.1.4:1.0-2e1a:4c04", Api::Libcamera, "\\_SB_");
        libcamera.usb = Some("2e1a:4c04".into());
        let pipewire = info("Insta360 Link 2 (V4L2)", Api::PipeWire, "pci-0000:0f:00.0-usb-0:3.1.4:1.0");
        assert_eq!(names(&[pipewire.clone(), libcamera.clone()]), ["Insta360 Link 2 (V4L2)"]);
        // Without PipeWire: V4L2's view of it, once.
        let mut v4l2 = info("Insta360 Link 2: Insta360 Link", Api::V4l2, "pci-0000:0f:00.0-usb-0:3.1.4:1.0");
        v4l2.usb = Some("2e1a:4c04".into());
        assert_eq!(names(&[libcamera.clone(), v4l2]), ["Insta360 Link 2: Insta360 Link"]);
        // libcamera's alone (a laptop's MIPI camera): named from its properties, else "Camera", never by its id.
        let mut mipi = info("\\_SB_.PC00.LNK1", Api::Libcamera, "\\_SB_.PC00.LNK1");
        assert_eq!(names(std::slice::from_ref(&mipi)), [vox_core::i18n::tr("Camera")]);
        mipi.other_name = Some("ov2740".into());
        assert_eq!(names(&[mipi]), ["ov2740"]);
    }

    #[test]
    fn cameras_of_one_name_are_numbered_by_where_they_are_plugged_in() {
        let left = info("HD Pro Webcam C920 (V4L2)", Api::PipeWire, "pci-0000:00:14.0-usb-0:1:1.0");
        let right = info("HD Pro Webcam C920 (V4L2)", Api::PipeWire, "pci-0000:00:14.0-usb-0:2:1.0");
        assert_eq!(names(&[left.clone(), right.clone()]), ["HD Pro Webcam C920 (V4L2)", "HD Pro Webcam C920 (V4L2) (2)"]);
        // Listed the other way round, each keeps its name.
        assert_eq!(offer(&[right, left]), [(0, "HD Pro Webcam C920 (V4L2) (2)".to_string()), (1, "HD Pro Webcam C920 (V4L2)".to_string())]);
    }

    #[test]
    fn an_infrared_camera_is_offered_only_alone() {
        let camera = info("Integrated Camera (V4L2)", Api::PipeWire, "a");
        let mut infrared = info("Integrated Camera (V4L2)", Api::PipeWire, "b");
        infrared.infrared = true;
        assert_eq!(names(&[infrared.clone(), camera]), ["Integrated Camera (V4L2)"]);
        assert_eq!(names(&[infrared]), ["Integrated Camera (V4L2)"]);
    }

    #[test]
    fn errors_are_sorted_by_what_they_say() {
        assert_eq!(failure("stream error: no more input formats (../src/gst/gstpipewiresrc.c(933): on_state_changed ())"), Failure::Refused);
        assert_eq!(failure("Internal data stream error. (streaming stopped, reason not-negotiated (-4)) details, flow-return=(int)-4;"), Failure::Refused);
        assert_eq!(failure("could not link capsfilter0 to capsfilter1"), Failure::Refused);
        assert_eq!(failure("no element \"jpegdec\""), Failure::Refused);
        assert_eq!(failure("stream error: error set output format: Device or resource busy"), Failure::Busy);
        assert_eq!(failure("Could not open device '/dev/video0' for reading and writing."), Failure::Other);
    }

    /// The camera's first pictures from `source`, as `camera` gives them.
    fn pictures(source: &str) -> (Running, mpsc::Receiver<CameraFrame>, CameraFrame) {
        let (running, frames) = camera(Some(source), 640, 360).unwrap_or_else(|error| panic!("{source}: {error}"));
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!(frame.data.len(), (frame.width * frame.height * 3 / 2) as usize);
        (running, frames, frame)
    }

    #[test]
    fn an_mjpeg_camera_gives_pictures_at_each_size() {
        let _settled = crate::teardown::SettleAtEnd;
        // UVC cameras' MJPEG is 4:2:2.
        let mjpeg = |width: u32, height: u32, rate: &str| format!("videotestsrc is-live=true ! video/x-raw,format=Y42B,width={width},height={height},framerate={rate} ! jpegenc ! image/jpeg,width={width},height={height},framerate={rate}");
        for (width, height, rate, sent) in [(1280, 720, "30/1", (640, 360)), (1920, 1440, "30/1", (480, 360)), (3840, 2160, "10/1", (640, 360))] {
            let (_running, _frames, frame) = pictures(&mjpeg(width, height, rate));
            assert_eq!((frame.width, frame.height), sent, "{width}x{height}");
        }
    }

    #[test]
    fn raw_formats_give_pictures() {
        let _settled = crate::teardown::SettleAtEnd;
        for format in ["NV12", "I420", "YUY2", "UYVY", "BGRx", "GRAY8"] {
            let (_running, _frames, frame) = pictures(&format!("videotestsrc is-live=true ! video/x-raw,format={format},width=1280,height=720,framerate=30/1"));
            assert_eq!((frame.width, frame.height), (640, 360), "{format}");
        }
    }

    #[test]
    fn odd_rates_and_pixel_shapes_give_pictures() {
        let _settled = crate::teardown::SettleAtEnd;
        for rate in ["15/1", "24/1", "30000/1001", "60/1"] {
            let (_running, frames, _) = pictures(&format!("videotestsrc is-live=true ! video/x-raw,format=YUY2,width=640,height=480,framerate={rate}"));
            // Thirty a second whatever comes in (repeated or dropped by `videorate`).
            let started = std::time::Instant::now();
            let mut count = 0;
            while started.elapsed() < Duration::from_secs(1) {
                if frames.recv_timeout(Duration::from_millis(500)).is_ok() {
                    count += 1;
                }
            }
            assert!((20..=40).contains(&count), "{rate}: {count} in a second");
        }
        // Pixels said to be other than square are taken as square: a webcam's are.
        for shape in ["16/15", "4/3", "1/2147483647"] {
            let (_running, _frames, frame) = pictures(&format!("videotestsrc is-live=true ! video/x-raw,format=YUY2,width=720,height=576,framerate=25/1,pixel-aspect-ratio={shape}"));
            assert_eq!((frame.width, frame.height), (450, 360), "{shape}");
        }
    }

    #[test]
    fn an_h264_camera_gives_pictures_where_a_decoder_is() {
        let _settled = crate::teardown::SettleAtEnd;
        init().unwrap();
        let Some(_) = crate::probe::probe().row(crate::probe::Codec::H264, crate::probe::Direction::Decode).and_then(|row| row.software.as_ref()) else { return };
        if gst::ElementFactory::find("openh264enc").is_none() {
            return;
        }
        let (_running, _frames, frame) = pictures("videotestsrc is-live=true ! video/x-raw,format=I420,width=1280,height=720,framerate=30/1 ! openh264enc ! h264parse ! video/x-h264,stream-format=byte-stream,alignment=au,width=1280,height=720,framerate=30/1");
        assert_eq!((frame.width, frame.height), (640, 360));
    }

    #[test]
    fn a_camera_that_says_nothing_is_asked_raw_then_mjpeg() {
        let _settled = crate::teardown::SettleAtEnd;
        init().unwrap();
        // An MJPEG camera behind a source that does not say what it sends (the portal's default, a device without
        // caps): raw is refused, then MJPEG taken.
        let source = CameraSource::Description("videotestsrc is-live=true ! video/x-raw,format=Y42B,width=1280,height=720,framerate=30/1 ! jpegenc ! image/jpeg,width=1280,height=720,framerate=30/1".into());
        let (_running, frames) = capture_camera(&source, None, 640, 360, FIRST_PICTURE).unwrap();
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!((frame.width, frame.height), (640, 360));
    }

    #[test]
    fn a_camera_whose_pictures_cannot_be_read_says_so() {
        let _settled = crate::teardown::SettleAtEnd;
        init().unwrap();
        if gst::ElementFactory::find("pngenc").is_none() {
            return;
        }
        let error = camera(Some("videotestsrc is-live=true ! video/x-raw,width=640,height=360,framerate=30/1 ! pngenc ! image/png,width=640,height=360,framerate=30/1"), 640, 360).err().expect("refused");
        assert!(matches!(error, MediaError::CameraFormat(_)), "{error}");
        assert!(error.to_string().contains("image/png"), "{error}");
    }

    #[test]
    fn a_camera_that_sends_no_picture_says_so_in_time() {
        let _settled = crate::teardown::SettleAtEnd;
        init().unwrap();
        // It negotiates and then sends nothing (a camera another program holds, one that hangs).
        let source = CameraSource::Description("videotestsrc is-live=true ! video/x-raw,format=I420,width=640,height=360,framerate=30/1 ! valve drop=true".into());
        let started = std::time::Instant::now();
        let error = capture_camera(&source, source.offered(), 640, 360, Duration::from_secs(1)).err().expect("no picture");
        assert!(matches!(error, MediaError::NoPicture(_)), "{error}");
        // The GPU's trial and the CPU's wait, at most.
        assert!(started.elapsed() < POSTPROC_TRIAL + Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[test]
    fn a_camera_that_goes_away_says_so() {
        let _settled = crate::teardown::SettleAtEnd;
        // Its stream ends (unplugged), or it fails (taken, an error).
        for source in ["videotestsrc is-live=true num-buffers=10 ! video/x-raw,format=I420,width=640,height=360,framerate=30/1", "videotestsrc is-live=true ! video/x-raw,format=I420,width=640,height=360,framerate=30/1 ! identity error-after=10"] {
            let (running, _frames, _) = pictures(source);
            let started = std::time::Instant::now();
            let trouble = loop {
                if let Some(trouble) = running.trouble() {
                    break trouble;
                }
                assert!(started.elapsed() < Duration::from_secs(5), "{source}: still running");
                std::thread::sleep(Duration::from_millis(50));
            };
            assert!(matches!(trouble, MediaError::Stopped(_)), "{trouble}");
        }
    }
}
