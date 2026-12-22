//! Received video on Linux (ARCHITECTURE.md, "Video efficiency"): VP8 decoded by the GPU through GStreamer where the
//! probe (`probe`) found a decoder that works and hands over dmabufs, and pictures turned to RGB on the CPU, with
//! SIMD, where nothing better can draw them.
//!
//! The window draws a [`DmabufFrame`] as a GDK dmabuf texture, so a decoded picture never comes back to the CPU.
//! Nothing here loads GTK: the window passes in the dmabuf formats GTK can import, and builds the texture itself.

use crate::media::MediaError;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use std::os::fd::RawFd;
use std::time::Duration;

/// One plane of a dmabuf picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DmabufPlane {
    pub fd: RawFd,
    pub offset: u32,
    pub stride: u32,
}

/// A decoded picture in GPU memory: its DRM format and planes. The planes' file descriptors stay open while this
/// lives (it keeps GStreamer's buffer), so a texture made from it keeps it until GTK lets go.
pub struct DmabufFrame {
    pub width: u32,
    pub height: u32,
    pub fourcc: u32,
    pub modifier: u64,
    pub planes: Vec<DmabufPlane>,
    _sample: gst::Sample,
}

impl std::fmt::Debug for DmabufFrame {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DmabufFrame")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("format", &drm_format_name(self.fourcc, self.modifier).unwrap_or_default())
            .field("planes", &self.planes)
            .finish()
    }
}

impl DmabufFrame {
    /// The planes of a sample whose caps are DMA_DRM and whose buffer has video meta, or `None` for anything else.
    pub fn from_sample(sample: gst::Sample) -> Option<Self> {
        let caps = sample.caps()?;
        let info = gstreamer_video::VideoInfoDmaDrm::from_caps(caps).ok()?;
        let buffer = sample.buffer()?;
        let meta = buffer.meta::<gstreamer_video::VideoMeta>()?;
        let mut planes = Vec::new();
        for plane in 0..meta.n_planes() as usize {
            let offset = meta.offset()[plane];
            let (memories, skip) = buffer.find_memory(offset..offset + 1)?;
            let memory = buffer.peek_memory(memories.start);
            let dmabuf = memory.downcast_memory_ref::<gstreamer_allocators::DmaBufMemory>()?;
            planes.push(DmabufPlane { fd: dmabuf.fd(), offset: (memory.offset() + skip) as u32, stride: u32::try_from(meta.stride()[plane]).ok()? });
        }
        Some(Self { width: meta.width(), height: meta.height(), fourcc: info.fourcc(), modifier: info.modifier(), planes, _sample: sample })
    }
}

/// DRM's "no explicit modifier", which GTK lists beside the formats it imports with an implicit layout.
pub const DRM_FORMAT_MOD_INVALID: u64 = 0x00ff_ffff_ffff_ffff;

/// A DRM format as GStreamer writes it: `NV12:0x0100000000000009` (the modifier left out when linear), or `None`
/// for an implicit modifier, which GStreamer's caps cannot say.
pub fn drm_format_name(fourcc: u32, modifier: u64) -> Option<String> {
    (modifier != DRM_FORMAT_MOD_INVALID).then(|| gstreamer_video::dma_drm_fourcc_to_string(fourcc, modifier).to_string())
}

/// A DRM format from GStreamer's name for it (`probe::Path::dmabuf`).
pub fn drm_format_from_name(name: &str) -> Option<(u32, u64)> {
    gstreamer_video::dma_drm_fourcc_from_str(name).ok()
}

/// How long to wait for the decoder's picture after a frame: it takes a few milliseconds; the first, which starts
/// the decoder, a few tens.
const PICTURE_WAIT: Duration = Duration::from_millis(150);

/// Frames in a row that gave no picture before the decoder counts as failed (a corrupt frame is dropped silently).
const SILENT_FRAMES: u32 = 3;

/// VP8 decoded on the GPU by a GStreamer element (`vavp8dec`), to dmabufs in one of the formats given.
///
/// Decoding is synchronous: the frame goes in and its picture is waited for, so a failure is known at once and the
/// caller can ask the sender for a keyframe. A failed pipeline is made again on the next keyframe.
pub struct Vp8HardwareDecoder {
    element: String,
    sink_caps: gst::Caps,
    running: Option<Pipeline>,
    silent: u32,
}

struct Pipeline {
    pipeline: gst::Pipeline,
    source: gst_app::AppSrc,
    sink: gst_app::AppSink,
    size: (u32, u32),
    frames: u64,
}

impl Drop for Pipeline {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(gst::State::Null);
    }
}

impl Vp8HardwareDecoder {
    /// A decoder through `element` handing over dmabufs in `formats` (fourcc and modifier, what the window can
    /// draw); empty takes any.
    pub fn new(element: &str, formats: &[(u32, u64)]) -> Result<Self, MediaError> {
        crate::media::init()?;
        if gst::ElementFactory::find(element).is_none() {
            return Err(MediaError::GStreamer(format!("no {element}")));
        }
        let mut caps = gst::Caps::builder("video/x-raw").features([gstreamer_allocators::CAPS_FEATURE_MEMORY_DMABUF]).field("format", "DMA_DRM");
        if !formats.is_empty() {
            let names: Vec<String> = formats.iter().filter_map(|(fourcc, modifier)| drm_format_name(*fourcc, *modifier)).collect();
            caps = caps.field("drm-format", gst::List::new(names));
        }
        Ok(Self { element: element.to_string(), sink_caps: caps.build(), running: None, silent: 0 })
    }

    pub fn element(&self) -> &str {
        &self.element
    }

    fn start(&self, size: (u32, u32)) -> Result<Pipeline, MediaError> {
        let pipeline = gst::Pipeline::new();
        let source = gst_app::AppSrc::builder().caps(&vp8_caps(size)).format(gst::Format::Time).is_live(true).build();
        let decoder = gst::ElementFactory::make(&self.element).build().map_err(|error| MediaError::GStreamer(error.to_string()))?;
        let sink = gst_app::AppSink::builder().caps(&self.sink_caps).sync(false).max_buffers(4).build();
        crate::probe::accept_video_meta(&sink);
        pipeline.add_many([source.upcast_ref(), &decoder, sink.upcast_ref()]).map_err(|error| MediaError::GStreamer(error.to_string()))?;
        gst::Element::link_many([source.upcast_ref(), &decoder, sink.upcast_ref()]).map_err(|error| MediaError::GStreamer(error.to_string()))?;
        pipeline.set_state(gst::State::Playing).map_err(|error| MediaError::GStreamer(error.to_string()))?;
        Ok(Pipeline { pipeline, source, sink, size, frames: 0 })
    }

    /// Decodes one VP8 frame into its picture (none for a frame that is not shown).
    pub fn decode(&mut self, frame: &[u8]) -> Result<Vec<DmabufFrame>, MediaError> {
        let header = Vp8Header::parse(frame).ok_or_else(|| MediaError::GStreamer("not a VP8 frame".into()))?;
        if let Some(size) = header.size {
            // A keyframe: it sets the size, and starts a decoder that failed or has another size.
            let current = self.running.as_ref().map(|running| running.size);
            if current != Some(size) {
                match &self.running {
                    Some(running) => running.source.set_caps(Some(&vp8_caps(size))),
                    None => self.running = Some(self.start(size)?),
                }
                if let Some(running) = self.running.as_mut() {
                    running.size = size;
                }
            }
        }
        let Some(running) = self.running.as_mut() else {
            return Err(MediaError::GStreamer("waiting for a keyframe".into()));
        };
        let mut buffer = gst::Buffer::from_slice(frame.to_vec());
        if let Some(buffer) = buffer.get_mut() {
            buffer.set_pts(gst::ClockTime::from_mseconds(running.frames * 33));
        }
        running.frames += 1;
        let pushed = running.source.push_buffer(buffer);
        if let Some(error) = bus_error(&running.pipeline) {
            self.running = None;
            return Err(MediaError::GStreamer(error));
        }
        pushed.map_err(|error| MediaError::GStreamer(error.to_string()))?;
        if !header.shown {
            return Ok(Vec::new());
        }
        let mut pictures = Vec::new();
        let mut wait = PICTURE_WAIT;
        while let Some(sample) = running.sink.try_pull_sample(gst::ClockTime::from_nseconds(wait.as_nanos() as u64)) {
            pictures.extend(DmabufFrame::from_sample(sample));
            wait = Duration::ZERO;
        }
        if let Some(error) = bus_error(&running.pipeline) {
            self.running = None;
            return Err(MediaError::GStreamer(error));
        }
        if pictures.is_empty() {
            self.silent += 1;
            if self.silent >= SILENT_FRAMES {
                self.silent = 0;
                self.running = None;
                return Err(MediaError::GStreamer(format!("{} gave no picture for {SILENT_FRAMES} frames", self.element)));
            }
        } else {
            self.silent = 0;
        }
        Ok(pictures)
    }
}

fn vp8_caps((width, height): (u32, u32)) -> gst::Caps {
    gst::Caps::builder("video/x-vp8").field("width", width as i32).field("height", height as i32).field("framerate", gst::Fraction::new(0, 1)).build()
}

fn bus_error(pipeline: &gst::Pipeline) -> Option<String> {
    let message = pipeline.bus()?.pop_filtered(&[gst::MessageType::Error])?;
    match message.view() {
        gst::MessageView::Error(error) => Some(error.error().to_string()),
        _ => None,
    }
}

/// What a VP8 frame's first bytes say (RFC 6386, 9.1): whether it is shown, and a keyframe's size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vp8Header {
    pub shown: bool,
    /// A keyframe's width and height; `None` for an interframe.
    pub size: Option<(u32, u32)>,
}

impl Vp8Header {
    pub fn parse(frame: &[u8]) -> Option<Self> {
        let first = *frame.first()?;
        let keyframe = first & 0x01 == 0;
        let shown = first & 0x10 != 0;
        if !keyframe {
            return Some(Self { shown, size: None });
        }
        if frame.len() < 10 || frame[3..6] != [0x9d, 0x01, 0x2a] {
            return None;
        }
        let width = u16::from_le_bytes([frame[6], frame[7]]) & 0x3fff;
        let height = u16::from_le_bytes([frame[8], frame[9]]) & 0x3fff;
        Some(Self { shown, size: Some((width as u32, height as u32)) })
    }
}

/// I420 to RGBX (BT.601, limited range, as VP8 is): 4 bytes a pixel, the fourth 255, for GDK's `R8G8B8X8`. SIMD
/// through `yuvutils-rs`, which picks AVX2, SSE4.1 or NEON at run time; each pixel as [`i420_to_rgbx_scalar`] has
/// it, within rounding.
pub fn i420_to_rgbx(width: u32, height: u32, data: &[u8]) -> Vec<u8> {
    let mut rgbx = vec![0u8; (width * height * 4) as usize];
    let luma = (width * height) as usize;
    let chroma = ((width / 2) * (height / 2)) as usize;
    if data.len() < luma + 2 * chroma {
        return rgbx;
    }
    let image = yuvutils_rs::YuvPlanarImage {
        y_plane: &data[..luma],
        y_stride: width,
        u_plane: &data[luma..luma + chroma],
        u_stride: width / 2,
        v_plane: &data[luma + chroma..luma + 2 * chroma],
        v_stride: width / 2,
        width,
        height,
    };
    if yuvutils_rs::yuv420_to_rgba(&image, &mut rgbx, width * 4, yuvutils_rs::YuvRange::Limited, yuvutils_rs::YuvStandardMatrix::Bt601).is_err() {
        return i420_to_rgbx_scalar(width, height, data);
    }
    rgbx
}

/// The same, a pixel at a time: the reference the SIMD conversion is tested against.
pub fn i420_to_rgbx_scalar(width: u32, height: u32, data: &[u8]) -> Vec<u8> {
    let (width, height) = (width as usize, height as usize);
    let luma = width * height;
    let chroma_width = width / 2;
    let mut rgbx = vec![255u8; luma * 4];
    for row in 0..height {
        for column in 0..width {
            let y = data[row * width + column] as f32 - 16.0;
            let index = (row / 2) * chroma_width + column / 2;
            let u = data.get(luma + index).copied().unwrap_or(128) as f32 - 128.0;
            let v = data.get(luma + luma / 4 + index).copied().unwrap_or(128) as f32 - 128.0;
            let out = (row * width + column) * 4;
            rgbx[out] = (1.164 * y + 1.596 * v).round().clamp(0.0, 255.0) as u8;
            rgbx[out + 1] = (1.164 * y - 0.392 * u - 0.813 * v).round().clamp(0.0, 255.0) as u8;
            rgbx[out + 2] = (1.164 * y + 2.017 * u).round().clamp(0.0, 255.0) as u8;
        }
    }
    rgbx
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A picture of every value in limited range (Y 16 to 235, U and V 16 to 240): a gradient in Y, and U and V
    /// sweeping their range in opposite directions. Below 16 (footroom), the SIMD conversion takes black, as limited
    /// range has it, where the reference goes on below.
    fn test_picture(width: u32, height: u32) -> Vec<u8> {
        let (luma, chroma) = ((width * height) as usize, ((width / 2) * (height / 2)) as usize);
        let mut data = vec![0u8; luma + 2 * chroma];
        for (index, value) in data[..luma].iter_mut().enumerate() {
            *value = (16 + index * 7 % 220) as u8;
        }
        for index in 0..chroma {
            data[luma + index] = (16 + index * 13 % 225) as u8;
            data[luma + chroma + index] = (240 - index * 5 % 225) as u8;
        }
        data
    }

    #[test]
    fn the_simd_conversion_matches_the_reference() {
        for (width, height) in [(64, 48), (640, 360), (98, 34)] {
            let data = test_picture(width, height);
            let fast = i420_to_rgbx(width, height, &data);
            let reference = i420_to_rgbx_scalar(width, height, &data);
            assert_eq!(fast.len(), reference.len());
            let worst = fast.iter().zip(&reference).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
            assert!(worst <= 3, "{width}x{height}: off by {worst}");
            assert!(fast.chunks(4).all(|pixel| pixel[3] == 255), "the fourth byte is 255");
        }
    }

    #[test]
    fn the_reference_has_the_known_colours() {
        // Limited range: Y 16 is black, Y 235 white, neutral chroma; Y 81, U 90, V 240 is BT.601's red.
        for ((y, u, v), rgb) in [((16, 128, 128), [0, 0, 0]), ((235, 128, 128), [255, 255, 255]), ((81, 90, 240), [255, 0, 0])] {
            let mut data = vec![y; 4];
            data.extend([u, v]);
            let rgbx = i420_to_rgbx_scalar(2, 2, &data);
            for (got, want) in rgbx[..3].iter().zip(rgb) {
                assert!(got.abs_diff(want) <= 2, "{:?} for {:?}", &rgbx[..3], (y, u, v));
            }
            let fast = i420_to_rgbx(2, 2, &data);
            for (got, want) in fast[..3].iter().zip(rgb) {
                assert!(got.abs_diff(want) <= 3, "SIMD: {:?} for {:?}", &fast[..3], (y, u, v));
            }
        }
    }

    #[test]
    fn a_vp8_header_says_its_size_and_whether_it_is_shown() {
        let keyframe = [0xb0, 0x04, 0x00, 0x9d, 0x01, 0x2a, 0x80, 0x00, 0x60, 0x00, 0x00];
        assert_eq!(Vp8Header::parse(&keyframe), Some(Vp8Header { shown: true, size: Some((128, 96)) }));
        assert_eq!(Vp8Header::parse(&[0x31, 0x00, 0x00]), Some(Vp8Header { shown: true, size: None }));
        assert_eq!(Vp8Header::parse(&[0x21, 0x00, 0x00]), Some(Vp8Header { shown: false, size: None }));
        assert_eq!(Vp8Header::parse(&[0xb0, 0x04]), None);
        assert_eq!(Vp8Header::parse(&[]), None);
    }

    #[test]
    fn drm_formats_go_both_ways() {
        let _ = crate::media::init();
        let name = drm_format_name(u32::from_le_bytes(*b"NV12"), 0x0100000000000009);
        assert_eq!(name.as_deref(), Some("NV12:0x0100000000000009"));
        assert_eq!(drm_format_name(u32::from_le_bytes(*b"NV12"), DRM_FORMAT_MOD_INVALID), None);
        assert_eq!(drm_format_from_name(&name.unwrap()), Some((u32::from_le_bytes(*b"NV12"), 0x0100000000000009)));
    }

    /// Where the probe found a hardware VP8 decoder that hands over dmabufs (the maintainer's workstation, not CI),
    /// frames from libvpx decode to dmabufs of their size.
    #[test]
    fn the_hardware_decoder_gives_dmabufs_where_there_is_one() {
        let probe = crate::probe::run(false);
        let Some(path) = probe.best(crate::probe::Codec::Vp8, crate::probe::Direction::Decode).filter(|path| path.dmabuf.is_some()) else { return };
        let mut decoder = Vp8HardwareDecoder::new(&path.element, &[]).unwrap();
        let keyframe = crate::probe::test_keyframe(crate::probe::Codec::Vp8);
        let pictures = decoder.decode(keyframe).unwrap();
        assert_eq!(pictures.len(), 1, "a picture for the keyframe");
        let picture = &pictures[0];
        assert_eq!((picture.width, picture.height), (128, 96));
        assert!(!picture.planes.is_empty() && picture.planes.iter().all(|plane| plane.fd >= 0 && plane.stride >= 128));
        assert_eq!(drm_format_name(picture.fourcc, picture.modifier), path.dmabuf);
    }
}
