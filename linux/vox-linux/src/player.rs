//! Videos and sound files played in the window (ARCHITECTURE.md, "Playing videos"), through GStreamer's `playbin`:
//! a file streamed from the server as it plays, or a local one.
//!
//! **Streamed in ranges.** A [`RangeSource`] hands the file's bytes from any offset on (the account's files over
//! WebDAV with range requests: [`DavSource`]), and an `appsrc` in seekable mode takes them: GStreamer's demuxer asks
//! for the bytes it needs (an MP4's index at its end, then the pictures from where it plays), and the source starts a
//! new request there. So playing starts after the first bytes whatever the file's size, a seek fetches from where it
//! lands, and what is held is the `appsrc`'s queue ([`QUEUE_BYTES`]), never the file. The credentials stay in the
//! core's client: GStreamer sees bytes, not an address.
//!
//! **Pictures for the window:** an `appsink` hands each picture over at its time ([`Frame`]: I420 or NV12 where the
//! window takes YUV, else RGB), turned as its rotation tag says (`videoflip`, as phones record turned pictures).
//!
//! **No state change on the caller's thread,** as in [`crate::playback`]: a thread of its own makes them. The caller
//! asks where it is ([`Player::status`]) while it shows it.

use crate::media::{init, MediaError};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Condvar, Mutex};
use std::time::Duration;

fn gst_error(error: impl std::fmt::Display) -> MediaError {
    MediaError::GStreamer(error.to_string())
}

/// What the `appsrc` holds at most, read ahead of where it plays: a few seconds of a phone's video.
pub const QUEUE_BYTES: u64 = 8 * 1024 * 1024;

/// A file's bytes from any offset on.
pub trait RangeSource: Send + 'static {
    /// Starts reading at `offset`: the byte the next chunk is at, which is 0 where the source cannot start elsewhere.
    fn open_at(&mut self, offset: u64) -> Result<u64, String>;
    /// The next bytes from where it was opened, or `None` at the end.
    fn chunk(&mut self) -> Result<Option<bytes::Bytes>, String>;
}

/// A file in the account's files, read over WebDAV with range requests on the app's async runtime (blocking the
/// feeding thread, which is its own).
pub struct DavSource {
    client: vox_core::talk_api::Client,
    user: String,
    path: String,
    runtime: tokio::runtime::Handle,
    reader: Option<vox_core::talk_api::files::FileReader>,
    /// Nothing read yet from the first answer, so a seek to its start needs no new request.
    untouched: bool,
}

impl DavSource {
    /// A source whose first request is already answered (`first`, read from byte 0), so playing starts on it.
    pub fn new(client: vox_core::talk_api::Client, user: String, path: String, runtime: tokio::runtime::Handle, first: vox_core::talk_api::files::FileReader) -> Self {
        Self { client, user, path, runtime, reader: Some(first), untouched: true }
    }
}

impl RangeSource for DavSource {
    fn open_at(&mut self, offset: u64) -> Result<u64, String> {
        if self.untouched && self.reader.as_ref().is_some_and(|reader| reader.start == offset) {
            return Ok(offset);
        }
        self.untouched = false;
        self.reader = None;
        let reader = self.runtime.block_on(self.client.read_file_from(&self.user, &self.path, offset)).map_err(|error| error.to_string())?;
        let start = reader.start;
        self.reader = Some(reader);
        Ok(start)
    }

    fn chunk(&mut self) -> Result<Option<bytes::Bytes>, String> {
        self.untouched = false;
        let Some(reader) = self.reader.as_mut() else { return Ok(None) };
        let runtime = self.runtime.clone();
        runtime.block_on(reader.chunk()).map_err(|error| error.to_string())
    }
}

/// Where the player's bytes come from.
pub enum Source {
    /// Streamed: the source and the file's length.
    Stream(Box<dyn RangeSource>, u64),
    /// A file on this computer.
    File(PathBuf),
}

/// What the window draws: YUV where its GTK takes it (4.20 and newer), else RGB.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pictures {
    Yuv,
    Rgb,
    /// Sound alone: pictures are dropped.
    None,
}

/// A picture's layout in memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameFormat {
    I420,
    Nv12,
    Rgbx,
    Bgrx,
}

/// A picture's colours, as CICP numbers (ITU-T H.273), for the window to tell GTK.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cicp {
    pub primaries: u32,
    pub transfer: u32,
    pub matrix: u32,
    pub full_range: bool,
}

/// A decoded picture, ready to hand to GTK as it is.
pub struct Frame {
    pub width: u32,
    pub height: u32,
    pub format: FrameFormat,
    /// Per plane: the bytes from one row to the next, and where the plane starts.
    pub strides: Vec<usize>,
    pub offsets: Vec<usize>,
    pub colour: Option<Cicp>,
    /// How wide one pixel is shown against its height (a widescreen DVD's are wider than tall); 1/1 for most.
    pub pixel_aspect: (u32, u32),
    /// The picture's memory, kept mapped until GTK lets the texture go.
    pub bytes: gst::glib::Bytes,
}

impl Frame {
    fn from_sample(sample: &gst::Sample) -> Option<Self> {
        let info = gst_video::VideoInfo::from_caps(sample.caps()?).ok()?;
        let format = match info.format() {
            gst_video::VideoFormat::I420 => FrameFormat::I420,
            gst_video::VideoFormat::Nv12 => FrameFormat::Nv12,
            gst_video::VideoFormat::Rgbx => FrameFormat::Rgbx,
            gst_video::VideoFormat::Bgrx => FrameFormat::Bgrx,
            _ => return None,
        };
        let buffer = sample.buffer_owned()?;
        // A decoder that pads its rows says how in a meta; without one, the caps' layout is the buffer's.
        let (strides, offsets) = match buffer.meta::<gst_video::VideoMeta>() {
            Some(meta) => (meta.stride().iter().map(|stride| *stride as usize).collect::<Vec<_>>(), meta.offset().to_vec()),
            None => (info.stride().iter().map(|stride| *stride as usize).collect(), info.offset().to_vec()),
        };
        let planes = info.n_planes() as usize;
        let colorimetry = info.colorimetry();
        let colour = (format == FrameFormat::I420 || format == FrameFormat::Nv12).then(|| Cicp {
            primaries: colorimetry.primaries().to_iso(),
            transfer: colorimetry.transfer().to_iso(),
            matrix: colorimetry.matrix().to_iso(),
            full_range: colorimetry.range() == gst_video::VideoColorRange::Range0_255,
        });
        let mapped = buffer.into_mapped_buffer_readable().ok()?;
        Some(Self {
            width: info.width(),
            height: info.height(),
            format,
            strides: strides.into_iter().take(planes).collect(),
            offsets: offsets.into_iter().take(planes).collect(),
            colour,
            pixel_aspect: (info.par().numer().max(1) as u32, info.par().denom().max(1) as u32),
            bytes: gst::glib::Bytes::from_owned(mapped),
        })
    }
}

/// A codec (or other part) this system's GStreamer lacks for the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Missing {
    /// What it is, in words from GStreamer ("H.264 (High Profile) decoder"), in the person's language where
    /// GStreamer's translations have it.
    pub description: String,
    /// For the system's installer of codecs (PackageKit's, through GStreamer).
    pub installer_detail: Option<String>,
}

impl Missing {
    /// Whether it is a video decoder: without it a video shows nothing, so it does not play at all.
    pub fn is_video_decoder(&self) -> bool {
        self.installer_detail.as_deref().is_some_and(|detail| detail.contains("|decoder-video/"))
    }
}

/// Why it does not play.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// Nothing in it can be decoded here: the parts missing.
    Missing(Vec<Missing>),
    /// The file could not be read (from the server, or the disk).
    Read(String),
    /// Anything else GStreamer says.
    Other(String),
}

/// Where a player is.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Status {
    pub position: Duration,
    /// `None` until GStreamer knows it.
    pub duration: Option<Duration>,
    pub playing: bool,
    /// It played to its end, and stays on its last picture.
    pub ended: bool,
    /// Why it stopped, once.
    pub failure: Option<Failure>,
    /// Codecs it lacks for a part of the file that does not stop the rest (a video's sound, say), once each.
    pub missing: Vec<Missing>,
}

/// What a player's thread is told.
enum Command {
    State(gst::State),
    Seek(gst::ClockTime, gst::SeekFlags),
    /// The end: to `Null`, counted until it is there (`crate::teardown`).
    Finish(crate::teardown::Stopping),
}

/// What the feeding thread and the `appsrc`'s callbacks share.
#[derive(Default)]
struct Feed {
    /// The `appsrc` wants bytes.
    hungry: bool,
    /// A seek to this byte, not yet started.
    seek: Option<u64>,
    /// Counts seeks, so bytes read before one are dropped after it.
    generation: u64,
    finished: bool,
}

/// The feed's state, the feeding thread's wake-up, and a lock held around each push. The `appsrc` calls
/// `enough-data` from inside a push, so the feed's own lock is never held across one; a seek waits for the push in
/// progress, so no bytes read before it go in after it.
#[derive(Default)]
struct Feeding {
    feed: Mutex<Feed>,
    wake: Condvar,
    pushing: Mutex<()>,
}

type Shared = Arc<Feeding>;

/// Feeds the `appsrc` from the source on a thread of its own until the player is dropped: it reads while the
/// `appsrc` is hungry, starts again where a seek lands, and says the end. A read that fails is tried once more from
/// where it was (a connection the server closed during a long pause); failing again, it is the player's error.
fn feed(appsrc: gst_app::AppSrc, mut source: Box<dyn RangeSource>, shared: Shared) {
    let (lock, wake) = (&shared.feed, &shared.wake);
    let mut at: u64 = 0;
    let mut ended = false;
    let mut retried = false;
    loop {
        let (generation, seek) = {
            let mut feed = lock.lock().unwrap();
            while !feed.finished && feed.seek.is_none() && (!feed.hungry || ended) {
                feed = wake.wait(feed).unwrap();
            }
            if feed.finished {
                return;
            }
            (feed.generation, feed.seek.take())
        };
        if let Some(offset) = seek {
            ended = false;
            match source.open_at(offset) {
                Ok(start) => at = start,
                Err(error) => {
                    fail(&appsrc, &error);
                    return;
                }
            }
        }
        let chunk = match source.chunk() {
            Ok(chunk) => {
                retried = false;
                chunk
            }
            Err(error) if !retried => {
                log::warn!("player: reading at {at}: {error}; trying again");
                retried = true;
                if let Err(error) = source.open_at(at).map(|start| at = start) {
                    fail(&appsrc, &error);
                    return;
                }
                continue;
            }
            Err(error) => {
                fail(&appsrc, &error);
                return;
            }
        };
        let pushing = shared.pushing.lock().unwrap();
        {
            let feed = lock.lock().unwrap();
            if feed.generation != generation || feed.seek.is_some() {
                // Read for where it was before a seek: dropped.
                continue;
            }
        }
        match chunk {
            Some(bytes) if !bytes.is_empty() => {
                let length = bytes.len() as u64;
                let mut buffer = gst::Buffer::from_slice(bytes);
                buffer.get_mut().expect("a new buffer").set_offset(at);
                at += length;
                // Never blocks (`block` is off): the queue's limit only says when it has enough.
                let _ = appsrc.push_buffer(buffer);
            }
            Some(_) => {}
            None => {
                let _ = appsrc.end_of_stream();
                ended = true;
            }
        }
        drop(pushing);
    }
}

fn fail(appsrc: &gst_app::AppSrc, error: &str) {
    log::warn!("player: {error}");
    appsrc.post_error_message(gst::error_msg!(gst::ResourceError::Read, ("{}", error)));
}

/// The `appsrc` set up for a stream of `size` bytes, its feeding thread started.
fn set_up_stream(appsrc: &gst_app::AppSrc, source: Box<dyn RangeSource>, size: u64, shared: Shared) {
    appsrc.set_stream_type(gst_app::AppStreamType::Seekable);
    appsrc.set_format(gst::Format::Bytes);
    appsrc.set_size(size as i64);
    appsrc.set_block(false);
    appsrc.set_max_bytes(QUEUE_BYTES);
    // Asks again at half full, so reading goes on while it plays rather than after it ran dry.
    appsrc.set_min_percent(50);
    let (hungry, sated, seeking) = (shared.clone(), shared.clone(), shared.clone());
    appsrc.set_callbacks(
        gst_app::AppSrcCallbacks::builder()
            .need_data(move |_, _| {
                hungry.feed.lock().unwrap().hungry = true;
                hungry.wake.notify_all();
            })
            .enough_data(move |_| {
                sated.feed.lock().unwrap().hungry = false;
            })
            .seek_data(move |_, offset| {
                let _pushed = seeking.pushing.lock().unwrap();
                let mut feed = seeking.feed.lock().unwrap();
                feed.seek = Some(offset);
                feed.generation += 1;
                seeking.wake.notify_all();
                true
            })
            .build(),
    );
    let appsrc = appsrc.clone();
    let started = std::thread::Builder::new().name("vox-player-feed".into()).spawn(move || feed(appsrc, source, shared));
    if let Err(error) = started {
        log::warn!("player: no feeding thread: {error}");
    }
}

/// A video or a sound file, ready to play from its start, paused.
pub struct Player {
    playbin: gst::Element,
    commands: mpsc::Sender<Command>,
    frame: Arc<Mutex<Option<Frame>>>,
    shared: Shared,
    playing: std::cell::Cell<bool>,
    ended: std::cell::Cell<bool>,
    /// Missing parts already said, so each is said once.
    said: std::cell::RefCell<Vec<Missing>>,
}

impl Player {
    /// Opens `source`, pausing at its start (its first picture shows). `pictures` says what the window draws;
    /// `audio_sink` replaces the system's speakers (a GStreamer description); `on_frame` is called on GStreamer's
    /// thread when a new picture is ready ([`Player::take_frame`]).
    pub fn open(source: Source, pictures: Pictures, audio_sink: Option<&str>, on_frame: impl Fn() + Send + Sync + 'static) -> Result<Self, MediaError> {
        init()?;
        // SAFETY: GStreamer is initialised; the call only sets up the missing plugins' descriptions and may repeat.
        unsafe { gstreamer_pbutils::ffi::gst_pb_utils_init() };
        let uri = match &source {
            Source::Stream(..) => "appsrc://".to_string(),
            Source::File(path) => gst::glib::filename_to_uri(path, None).map_err(gst_error)?.to_string(),
        };
        let playbin = gst::ElementFactory::make("playbin").property("uri", uri.as_str()).build().map_err(gst_error)?;
        // Only what is played: no subtitles' text overlay or visualisation.
        playbin.set_property_from_str("flags", "video+audio+soft-volume");
        let frame = Arc::new(Mutex::new(None));
        playbin.set_property("video-sink", &video_sink(pictures, frame.clone(), Arc::new(on_frame))?);
        if let Some(sink) = audio_sink {
            playbin.set_property("audio-sink", &gst::parse::bin_from_description(sink, true).map_err(gst_error)?);
        }
        let shared: Shared = Arc::default();
        if let Source::Stream(stream, size) = source {
            let pending = Mutex::new(Some((stream, size)));
            let feeding = shared.clone();
            playbin.connect("source-setup", false, move |values| {
                let appsrc = values.get(1).and_then(|value| value.get::<gst::Element>().ok()).and_then(|element| element.downcast::<gst_app::AppSrc>().ok());
                if let (Some(appsrc), Some((stream, size))) = (appsrc, pending.lock().unwrap().take()) {
                    set_up_stream(&appsrc, stream, size, feeding.clone());
                }
                None
            });
        }
        let commands = spawn(playbin.clone())?;
        let player = Self { playbin, commands, frame, shared, playing: Default::default(), ended: Default::default(), said: Default::default() };
        player.send(Command::State(gst::State::Paused));
        Ok(player)
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// Plays on; from the start again after its end.
    pub fn play(&self) {
        if self.ended.replace(false) {
            self.send(Command::Seek(gst::ClockTime::ZERO, gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT));
        }
        self.playing.set(true);
        self.send(Command::State(gst::State::Playing));
    }

    pub fn pause(&self) {
        self.playing.set(false);
        self.send(Command::State(gst::State::Paused));
    }

    /// Goes to `position`: to the picture there (`exact`, for a step of a few seconds), or to the nearest keyframe,
    /// which is quick (dragging along the timeline).
    pub fn seek(&self, position: Duration, exact: bool) {
        self.ended.set(false);
        let flags = if exact { gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE } else { gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT | gst::SeekFlags::SNAP_NEAREST };
        self.send(Command::Seek(gst::ClockTime::from_nseconds(u64::try_from(position.as_nanos()).unwrap_or(u64::MAX)), flags));
    }

    /// The volume, 0 to 1 as a person hears it (cubic, as GStreamer's `StreamVolume` and GNOME's sliders).
    pub fn set_volume(&self, volume: f64) {
        self.playbin.set_property("volume", volume.clamp(0.0, 1.0).powi(3));
    }

    pub fn set_muted(&self, muted: bool) {
        self.playbin.set_property("mute", muted);
    }

    /// The newest picture not yet taken.
    pub fn take_frame(&self) -> Option<Frame> {
        self.frame.lock().unwrap().take()
    }

    /// Where it is, and what happened since last asked.
    pub fn status(&self) -> Status {
        let mut failure = None;
        let mut missing = Vec::new();
        if let Some(bus) = self.playbin.bus() {
            while let Some(message) = bus.pop_filtered(&[gst::MessageType::Eos, gst::MessageType::Error, gst::MessageType::Element]) {
                match message.view() {
                    gst::MessageView::Eos(_) => {
                        self.ended.set(true);
                        self.playing.set(false);
                        self.send(Command::State(gst::State::Paused));
                    }
                    gst::MessageView::Error(error) => {
                        let reason = error.error();
                        log::warn!("player: {reason} ({:?})", error.debug());
                        self.playing.set(false);
                        failure = Some(if reason.is::<gst::ResourceError>() && reason.kind::<gst::ResourceError>() == Some(gst::ResourceError::Read) {
                            Failure::Read(reason.message().to_string())
                        } else {
                            Failure::Other(reason.message().to_string())
                        });
                    }
                    _ if gstreamer_pbutils::MissingPluginMessage::is(&message) => {
                        let Ok(parsed) = gstreamer_pbutils::MissingPluginMessage::parse(&message) else { continue };
                        let detail = parsed.installer_detail().to_string();
                        let part = Missing { description: parsed.description().to_string(), installer_detail: (!detail.is_empty()).then_some(detail) };
                        if !self.said.borrow().contains(&part) {
                            self.said.borrow_mut().push(part.clone());
                            missing.push(part);
                        }
                    }
                    _ => {}
                }
            }
        }
        // Nothing could be played because a codec is missing: that is the reason, not GStreamer's words for it.
        if let Some(Failure::Other(_)) = &failure {
            if !self.said.borrow().is_empty() {
                failure = Some(Failure::Missing(self.said.borrow().clone()));
                missing.clear();
            }
        }
        let position = self.playbin.query_position::<gst::ClockTime>().map_or(Duration::ZERO, |time| Duration::from_nanos(time.nseconds()));
        let duration = self.playbin.query_duration::<gst::ClockTime>().map(|time| Duration::from_nanos(time.nseconds()));
        Status { position, duration, playing: self.playing.get(), ended: self.ended.get(), failure, missing }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shared.feed.lock().unwrap().finished = true;
        self.shared.wake.notify_all();
        self.send(Command::Finish(crate::teardown::Stopping::new()));
    }
}

/// The pictures' end of the pipeline: turned as the file's rotation tag says, converted where the window needs it,
/// and kept for the window as they come due.
fn video_sink(pictures: Pictures, slot: Arc<Mutex<Option<Frame>>>, on_frame: Arc<dyn Fn() + Send + Sync>) -> Result<gst::Element, MediaError> {
    if pictures == Pictures::None {
        return gst::ElementFactory::make("fakesink").build().map_err(gst_error);
    }
    let formats = if pictures == Pictures::Yuv { "{ NV12, I420 }" } else { "{ RGBx, BGRx }" };
    // Pixels as they are (the window shows them at their aspect): asking for square ones would scale every picture
    // whose aspect is a hair off on the CPU.
    let caps: gst::Caps = format!("video/x-raw, format=(string){formats}").parse().map_err(gst_error)?;
    let appsink = gst_app::AppSink::builder().caps(&caps).max_buffers(2).drop(true).enable_last_sample(false).qos(true).build();
    let keep = move |sample: gst::Sample| {
        if let Some(frame) = Frame::from_sample(&sample) {
            *slot.lock().unwrap() = Some(frame);
            on_frame();
        }
    };
    let preroll = keep.clone();
    appsink.set_callbacks(
        gst_app::AppSinkCallbacks::builder()
            .new_sample(move |sink| {
                keep(sink.pull_sample().map_err(|_| gst::FlowError::Eos)?);
                Ok(gst::FlowSuccess::Ok)
            })
            .new_preroll(move |sink| {
                preroll(sink.pull_preroll().map_err(|_| gst::FlowError::Eos)?);
                Ok(gst::FlowSuccess::Ok)
            })
            .build(),
    );
    let bin = gst::Bin::new();
    let flip = gst::ElementFactory::make("videoflip").property_from_str("video-direction", "auto").build().map_err(gst_error)?;
    let convert = gst::ElementFactory::make("videoconvert").build().map_err(gst_error)?;
    bin.add_many([&flip, &convert, appsink.upcast_ref()]).map_err(gst_error)?;
    gst::Element::link_many([&flip, &convert, appsink.upcast_ref()]).map_err(gst_error)?;
    let pad = flip.static_pad("sink").ok_or_else(|| MediaError::GStreamer("videoflip has no sink pad".into()))?;
    bin.add_pad(&gst::GhostPad::with_target(&pad).map_err(gst_error)?).map_err(gst_error)?;
    Ok(bin.upcast())
}

/// The player's own thread, which makes its state changes and seeks (they can block), and sets it to `Null` at the
/// end.
fn spawn(playbin: gst::Element) -> Result<mpsc::Sender<Command>, MediaError> {
    let (sender, receiver) = mpsc::channel();
    std::thread::Builder::new()
        .name("vox-player".into())
        .spawn(move || {
            for command in receiver {
                match command {
                    Command::State(state) => {
                        if let Err(error) = playbin.set_state(state) {
                            log::warn!("player: to {state:?}: {error}");
                        }
                    }
                    Command::Seek(to, flags) => {
                        let _ = playbin.seek_simple(flags, to);
                    }
                    Command::Finish(stopping) => {
                        let _ = playbin.set_state(gst::State::Null);
                        // Its last reference too, which unloads what its decoders loaded (a VA driver), before the
                        // stop counts as done.
                        drop(playbin);
                        drop(stopping);
                        return;
                    }
                }
            }
            let _ = playbin.set_state(gst::State::Null);
        })
        .map_err(gst_error)?;
    Ok(sender)
}

/// Whether the system has GStreamer's installer of missing codecs (PackageKit's helper, on most desktops; none in a
/// Flatpak).
pub fn can_install_codecs() -> bool {
    init().is_ok() && gstreamer_pbutils::missing_plugins::install_plugins_supported()
}

/// Asks the system's installer for the codecs (`details`, from [`Missing::installer_detail`]); `done` says whether
/// it installed them, on the main loop.
pub fn install_codecs(details: &[String], done: impl FnOnce(bool) + Send + 'static) {
    let done = Arc::new(Mutex::new(Some(done)));
    let answer = done.clone();
    let details: Vec<&str> = details.iter().map(String::as_str).collect();
    let started = gstreamer_pbutils::missing_plugins::install_plugins_async(&details, None, move |result| {
        if let Some(done) = answer.lock().unwrap().take() {
            done(matches!(result, gstreamer_pbutils::InstallPluginsReturn::Success | gstreamer_pbutils::InstallPluginsReturn::PartialSuccess));
        }
    });
    if started != gstreamer_pbutils::InstallPluginsReturn::StartedOk {
        log::warn!("player: the codec installer did not start: {started:?}");
        if let Some(done) = done.lock().unwrap().take() {
            done(false);
        }
    }
}

/// The decoders a video or sound file most often needs, and whether this system's GStreamer has one for each: for
/// the About window's debugging information, so a report says what plays here.
pub fn decoders() -> Vec<(&'static str, bool)> {
    const KINDS: [(&str, &str); 8] = [
        ("H.264", "video/x-h264"),
        ("HEVC", "video/x-h265"),
        ("VP9", "video/x-vp9"),
        ("AV1", "video/x-av1"),
        ("AAC", "audio/mpeg, mpegversion=(int)4"),
        ("Opus", "audio/x-opus"),
        ("MP3", "audio/mpeg, mpegversion=(int)1, layer=(int)3"),
        ("Vorbis", "audio/x-vorbis"),
    ];
    if init().is_err() {
        return KINDS.iter().map(|(name, _)| (*name, false)).collect();
    }
    let decoders = gst::ElementFactory::factories_with_type(gst::ElementFactoryType::DECODER, gst::Rank::MARGINAL);
    KINDS
        .iter()
        .map(|(name, caps)| {
            let caps: gst::Caps = caps.parse().expect("caps");
            let found = decoders.iter().any(|factory| factory.can_sink_any_caps(&caps));
            (*name, found)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// A file in memory, read in ranges as the server would answer them, counting what it was asked.
    struct Ranges {
        bytes: bytes::Bytes,
        at: usize,
        opened: Arc<Mutex<Vec<u64>>>,
        read: Arc<Mutex<u64>>,
    }

    impl RangeSource for Ranges {
        fn open_at(&mut self, offset: u64) -> Result<u64, String> {
            self.opened.lock().unwrap().push(offset);
            self.at = (offset as usize).min(self.bytes.len());
            Ok(self.at as u64)
        }

        fn chunk(&mut self) -> Result<Option<bytes::Bytes>, String> {
            if self.at >= self.bytes.len() {
                return Ok(None);
            }
            let end = (self.at + 64 * 1024).min(self.bytes.len());
            let chunk = self.bytes.slice(self.at..end);
            *self.read.lock().unwrap() += chunk.len() as u64;
            self.at = end;
            Ok(Some(chunk))
        }
    }

    /// An MP4 of `seconds` of noise (larger than the `appsrc`'s queue at 20 seconds), made here, with its index at the
    /// end as phones write it.
    fn test_video(seconds: u32) -> Option<Vec<u8>> {
        init().ok()?;
        let folder = tempfile::tempdir().ok()?;
        let path = folder.path().join("test.mp4");
        let frames = seconds * 10;
        // VP9 (GStreamer's good plugins, everywhere) with a keyframe a second, closer to a phone's than each picture one.
        let description = format!(
            "videotestsrc pattern=snow num-buffers={frames} ! video/x-raw,width=320,height=240,framerate=10/1 ! vp9enc deadline=1 cpu-used=8 keyframe-max-dist=10 target-bitrate=8000000 ! vp9parse ! mp4mux ! filesink location={}",
            path.display()
        );
        let pipeline = gst::parse::launch(&description).ok()?;
        pipeline.set_state(gst::State::Playing).ok()?;
        let bus = pipeline.bus()?;
        let done = bus.timed_pop_filtered(gst::ClockTime::from_seconds(30), &[gst::MessageType::Eos, gst::MessageType::Error]);
        let _ = pipeline.set_state(gst::State::Null);
        matches!(done.map(|message| message.type_()), Some(gst::MessageType::Eos)).then(|| std::fs::read(&path).ok()).flatten()
    }

    fn wait_for(player: &Player, limit: Duration, done: impl Fn(&Status) -> bool) -> Status {
        let started = Instant::now();
        loop {
            let status = player.status();
            if done(&status) || started.elapsed() > limit {
                return status;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_video_streams_in_ranges_seeks_by_a_new_range_and_plays_to_its_end() {
        let _settled = crate::teardown::SettleAtEnd;
        let Some(video) = test_video(20) else {
            eprintln!("no VP9 encoder or GStreamer here: skipped");
            return;
        };
        let size = video.len() as u64;
        let (opened, read) = (Arc::new(Mutex::new(Vec::new())), Arc::new(Mutex::new(0)));
        let source = Ranges { bytes: bytes::Bytes::from(video), at: 0, opened: opened.clone(), read: read.clone() };
        let frames = Arc::new(Mutex::new(0u32));
        let counted = frames.clone();
        let player = match Player::open(Source::Stream(Box::new(source), size), Pictures::Yuv, Some("fakesink sync=false"), move || *counted.lock().unwrap() += 1) {
            Ok(player) => player,
            Err(error) => {
                eprintln!("no player here ({error}): skipped");
                return;
            }
        };
        let status = wait_for(&player, Duration::from_secs(10), |status| status.duration.is_some() || status.failure.is_some());
        if let Some(Failure::Missing(missing)) = &status.failure {
            eprintln!("no VP9 decoder here ({missing:?}): skipped");
            return;
        }
        assert_eq!(status.failure, None);
        // About 20 seconds: a real-time encoder may drop a picture or two.
        assert!(status.duration.is_some_and(|duration| duration > Duration::from_secs(16)), "{:?}", status.duration);
        let frame = wait_for(&player, Duration::from_secs(5), |_| frames.lock().unwrap().gt(&0));
        assert_eq!(frame.failure, None);
        let first = player.take_frame().expect("the first picture, paused");
        assert_eq!((first.width, first.height), (320, 240));
        assert!(matches!(first.format, FrameFormat::I420 | FrameFormat::Nv12));
        // The index is at the end: the demuxer asked for it there, so it read far less than the whole file.
        assert!(opened.lock().unwrap().iter().any(|offset| *offset > size / 2), "read the index at the end: {:?}", opened.lock().unwrap());
        let before = opened.lock().unwrap().len();
        player.seek(Duration::from_secs(15), true);
        let landed = wait_for(&player, Duration::from_secs(10), |status| status.position >= Duration::from_secs(14));
        assert!(landed.position >= Duration::from_secs(14), "at {:?}", landed.position);
        assert!(opened.lock().unwrap().len() > before, "a seek starts a new range");
        player.play();
        let ended = wait_for(&player, Duration::from_secs(20), |status| status.ended || status.failure.is_some());
        assert!(ended.ended, "played to its end: {ended:?}");
        assert!(*read.lock().unwrap() < size * 2, "no part read over and over");
    }

    #[test]
    fn a_source_that_fails_says_so_as_a_read_failure() {
        let _settled = crate::teardown::SettleAtEnd;
        struct Broken;
        impl RangeSource for Broken {
            fn open_at(&mut self, _: u64) -> Result<u64, String> {
                Err("the server answered 404".into())
            }
            fn chunk(&mut self) -> Result<Option<bytes::Bytes>, String> {
                Err("the server answered 404".into())
            }
        }
        let Ok(player) = Player::open(Source::Stream(Box::new(Broken), 1000), Pictures::Rgb, Some("fakesink"), || {}) else {
            eprintln!("no GStreamer here: skipped");
            return;
        };
        let status = wait_for(&player, Duration::from_secs(10), |status| status.failure.is_some());
        assert_eq!(status.failure, Some(Failure::Read("the server answered 404".into())));
    }

    #[test]
    fn a_missing_video_decoder_is_told_from_a_missing_sound_decoder() {
        let _settled = crate::teardown::SettleAtEnd;
        let video = Missing { description: "H.264 decoder".into(), installer_detail: Some("gstreamer|1.0|vox-nubis|H.264 decoder|decoder-video/x-h264, profile=(string)high".into()) };
        let sound = Missing { description: "AAC decoder".into(), installer_detail: Some("gstreamer|1.0|vox-nubis|AAC decoder|decoder-audio/mpeg, mpegversion=(int)4".into()) };
        assert!(video.is_video_decoder());
        assert!(!sound.is_video_decoder());
    }

    #[test]
    fn the_decoders_are_named_whether_found_or_not() {
        let _settled = crate::teardown::SettleAtEnd;
        let found = decoders();
        assert_eq!(found.len(), 8);
        assert_eq!(found[0].0, "H.264");
    }
}
