//! A call's microphone, speakers and camera on Linux, through GStreamer (ARCHITECTURE.md, "Linux", "Media"): what
//! the system plays and records through (PipeWire, or PulseAudio), chosen by GStreamer's `auto` elements, so the
//! system's default devices and its own echo cancellation, when set up, apply.
//!
//! The formats are the call's (`vox-call`): 48 kHz mono `f32` audio in 10 ms frames of 480 samples, and I420 video.

use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::sync::mpsc;

pub const SAMPLE_RATE: i32 = 48_000;
pub const FRAME: usize = 480;

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("GStreamer: {0}")]
    GStreamer(String),
    #[error("none found")]
    NoCamera,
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
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some(kind.class()), None);
    monitor.start().map_err(gst_error)?;
    let devices = monitor.devices().into_iter().collect();
    monitor.stop();
    Ok(devices)
}

/// The devices of a kind, as the system lists them.
pub fn devices(kind: DeviceKind) -> Vec<Device> {
    monitor_devices(kind).unwrap_or_default().into_iter().map(|device| Device { name: device.display_name().to_string() }).collect()
}

/// A device's element by its name, or the system's default (`None`, or a name no longer there).
fn device_element(kind: DeviceKind, name: Option<&str>) -> Option<gst::Element> {
    let name = name?;
    let device = monitor_devices(kind).ok()?.into_iter().find(|device| device.display_name() == name)?;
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
    Ok((Running { pipeline }, receiver))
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
        pipeline.set_state(gst::State::Playing).map_err(gst_error)?;
        Ok(Self { _running: Running { pipeline }, source, played: 0 })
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

/// A camera picture: I420, `width` by `height`.
#[derive(Clone, Debug)]
pub struct CameraFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

/// The camera, scaled to `width` by `height` at up to 30 frames a second. `source` replaces it (`videotestsrc`).
pub fn camera(source: Option<&str>, width: u32, height: u32) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    camera_from(source, None, width, height)
}

/// The camera by name ([`devices`]), or the system's default.
pub fn camera_from(source: Option<&str>, device: Option<&str>, width: u32, height: u32) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    let rest = format!("videoconvert ! videoscale ! videorate ! video/x-raw,format=I420,width={width},height={height},framerate=30/1 ! appsink name=sink sync=false max-buffers=2 drop=true");
    let pipeline = match source {
        Some(source) => pipeline(&format!("{source} ! {rest}"))?,
        None => pipeline_with(DeviceKind::Camera, device, "autovideosrc name=camera", &rest, true)?,
    };
    if source.is_none() && test_picture_instead(&pipeline)? {
        return Err(MediaError::NoCamera);
    }
    let sink = pipeline.by_name("sink").and_then(|element| element.downcast::<gst_app::AppSink>().ok()).ok_or_else(|| MediaError::GStreamer("no sink".into()))?;
    let (sender, receiver) = mpsc::sync_channel::<CameraFrame>(4);
    sink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                let buffer = sample.buffer().ok_or(gst::FlowError::Error)?;
                let map = buffer.map_readable().map_err(|_| gst::FlowError::Error)?;
                let _ = sender.try_send(CameraFrame { width, height, data: map.as_slice().to_vec() });
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
    pipeline.set_state(gst::State::Playing).map_err(gst_error)?;
    Ok((Running { pipeline }, receiver))
}

/// Whether `autovideosrc` (named `camera`) found no camera and fell back to its test picture, which would be sent
/// to everyone as the person's camera. It chooses when it gets ready. A Flatpak, which sees no camera without the
/// Camera portal, always gets the test picture.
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
    let node = response.streams().first().map(|stream| stream.pipe_wire_node_id()).ok_or_else(|| MediaError::GStreamer("no stream chosen".into()))?;
    let fd = proxy.open_pipe_wire_remote(&session, Default::default()).await.map_err(gst_error)?;
    // The portal's session lasts while its task waits; dropping the share ends it.
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    tokio::spawn(async move {
        let _ = stopped.await;
        let _ = session.close().await;
        drop(proxy);
    });
    Ok(ScreenShare { fd, node, stop: Some(stop) })
}

/// The shared screen's pictures, scaled to fit `width` by `height`, at up to 15 a second.
pub fn screen_frames(share: &ScreenShare, width: u32, height: u32) -> Result<(Running, mpsc::Receiver<CameraFrame>), MediaError> {
    use std::os::fd::AsRawFd;
    let fd = share.fd.as_raw_fd();
    camera_from(Some(&format!("pipewiresrc fd={fd} path={} do-timestamp=true keepalive-time=1000", share.node)), None, width, height)
}

/// I420 to RGB (BT.601, limited range), for showing a picture.
pub fn i420_to_rgb(width: u32, height: u32, data: &[u8]) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let luma = width * height;
    let chroma_width = width / 2;
    let mut rgb = vec![0u8; luma * 3];
    for row in 0..height {
        for column in 0..width {
            let y = data[row * width + column] as f32 - 16.0;
            let index = (row / 2) * chroma_width + column / 2;
            let u = data.get(luma + index).copied().unwrap_or(128) as f32 - 128.0;
            let v = data.get(luma + luma / 4 + index).copied().unwrap_or(128) as f32 - 128.0;
            let out = (row * width + column) * 3;
            rgb[out] = (1.164 * y + 1.596 * v).clamp(0.0, 255.0) as u8;
            rgb[out + 1] = (1.164 * y - 0.392 * u - 0.813 * v).clamp(0.0, 255.0) as u8;
            rgb[out + 2] = (1.164 * y + 2.017 * u).clamp(0.0, 255.0) as u8;
        }
    }
    rgb
}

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
        let (_running, frames) = camera(Some("videotestsrc is-live=true"), 320, 240).unwrap();
        let frame = frames.recv_timeout(Duration::from_secs(5)).expect("a picture");
        assert_eq!(frame.data.len(), 320 * 240 * 3 / 2);
        assert_eq!(i420_to_rgb(320, 240, &frame.data).len(), 320 * 240 * 3);
    }
}
