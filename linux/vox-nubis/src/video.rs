//! Drawing a call's video (ARCHITECTURE.md, "Video efficiency"): each picture takes the best rung this GTK and this
//! machine allow, without the person noticing which.
//!
//! 1. **A dmabuf texture:** a picture the GPU decoded (`vox_linux::video::DmabufFrame`) is handed to GTK as it is,
//!    so it never comes back to the CPU. The hardware decoder is used only where GTK can import its format.
//! 2. **A YUV texture** (GTK 4.20 and newer): an I420 picture (libvpx's, or the camera's) goes to GTK as YUV, which
//!    GTK converts to RGB on the GPU. GTK 4.18, the tarball's floor, has no YUV memory formats, so the two calls
//!    this needs are looked up when the window runs rather than linked.
//! 3. **RGB from the CPU:** the conversion with SIMD (`vox_linux::video::i420_to_rgbx`), to four bytes a pixel,
//!    which every renderer uploads without converting again.
//!
//! `VOX_NUBIS_VIDEO=cpu` takes the last rung for everything (and libvpx), to check it on a machine that has better.

use gtk::glib::translate::ToGlibPtr;
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::sync::Arc;
use vox_call::video::{DecoderFactory, I420Frame, NativePicture, Picture, VideoError, Vp8Decode};
use vox_linux::probe::{Codec, Direction};
use vox_linux::video::{DmabufFrame, Vp8HardwareDecoder};

/// Which rung drew a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rung {
    Dmabuf,
    YuvTexture,
    CpuRgb,
}

impl Rung {
    pub fn describe(self) -> &'static str {
        match self {
            Rung::Dmabuf => "dmabuf textures from the hardware decoder (zero copy)",
            Rung::YuvTexture => "YUV textures, converted to RGB by GTK on the GPU",
            Rung::CpuRgb => "RGB converted on the CPU (SIMD)",
        }
    }
}

/// GDK's `GDK_MEMORY_G8_B8_R8_420` (GTK 4.20): three planes, Y then U then V, the chroma halved both ways: I420.
const MEMORY_G8_B8_R8_420: i32 = 46;

type SetPlane = unsafe extern "C" fn(*mut gdk::ffi::GdkMemoryTextureBuilder, u32, usize);

/// GTK 4.20's per-plane layout calls, found at run time.
#[derive(Clone, Copy)]
struct YuvUpload {
    set_stride_for_plane: SetPlane,
    set_offset: SetPlane,
}

impl YuvUpload {
    fn find() -> Option<Self> {
        if gtk::check_version(4, 20, 0).is_some() {
            return None;
        }
        // SAFETY: looked up by name in the libraries already loaded; the signatures are GTK 4.20's.
        unsafe {
            let stride = libc::dlsym(libc::RTLD_DEFAULT, c"gdk_memory_texture_builder_set_stride_for_plane".as_ptr());
            let offset = libc::dlsym(libc::RTLD_DEFAULT, c"gdk_memory_texture_builder_set_offset".as_ptr());
            if stride.is_null() || offset.is_null() {
                return None;
            }
            Some(Self { set_stride_for_plane: std::mem::transmute::<*mut libc::c_void, SetPlane>(stride), set_offset: std::mem::transmute::<*mut libc::c_void, SetPlane>(offset) })
        }
    }
}

/// How this window draws video: what GTK can import and upload here.
pub struct VideoDisplay {
    display: gdk::Display,
    /// The dmabuf formats GTK can import (fourcc, modifier).
    dmabuf_formats: Vec<(u32, u64)>,
    yuv: Option<YuvUpload>,
    /// BT.601, limited range: VP8's colours (RFC 6386, 9.2), and what the camera gives.
    color_state: Option<gdk::ColorState>,
    cpu_only: bool,
}

impl VideoDisplay {
    pub fn new(display: &gdk::Display) -> Self {
        let cpu_only = std::env::var("VOX_NUBIS_VIDEO").is_ok_and(|value| value == "cpu");
        let formats = display.dmabuf_formats();
        let dmabuf_formats = (0..formats.n_formats()).map(|index| formats.format(index)).collect();
        let params = gdk::CicpParams::new();
        params.set_color_primaries(1);
        params.set_transfer_function(13);
        params.set_matrix_coefficients(6);
        params.set_range(gdk::CicpRange::Narrow);
        Self { display: display.clone(), dmabuf_formats, yuv: if cpu_only { None } else { YuvUpload::find() }, color_state: params.build_color_state().ok(), cpu_only }
    }

    /// What choosing the decoder needs from the window, to choose it off the window's thread ([`DecoderPlan::factory`]
    /// waits for the probe).
    pub fn decoder_plan(&self) -> DecoderPlan {
        DecoderPlan { dmabuf_formats: self.dmabuf_formats.clone(), cpu_only: self.cpu_only }
    }

    /// A texture for a picture, and the rung that made it.
    pub fn texture(&self, picture: Picture) -> Option<(gdk::Texture, Rung)> {
        match picture {
            Picture::Native(native) => {
                let frame = native.inner.downcast::<DmabufFrame>().ok()?;
                self.dmabuf_texture(frame).map(|texture| (texture, Rung::Dmabuf))
            }
            Picture::I420(frame) => Some(self.i420_texture(frame)),
        }
    }

    /// An I420 picture: as YUV where GTK takes it, else as RGB from the CPU.
    pub fn i420_texture(&self, frame: I420Frame) -> (gdk::Texture, Rung) {
        let frame = match self.yuv_texture(frame) {
            Ok(texture) => return (texture, Rung::YuvTexture),
            Err(frame) => frame,
        };
        let rgbx = vox_linux::video::i420_to_rgbx(frame.width, frame.height, &frame.data);
        let texture = gdk::MemoryTexture::new(frame.width as i32, frame.height as i32, gdk::MemoryFormat::R8g8b8x8, &glib::Bytes::from_owned(rgbx), (frame.width * 4) as usize);
        (texture.upcast(), Rung::CpuRgb)
    }

    /// The picture as a YUV texture, or back where GTK cannot take one.
    fn yuv_texture(&self, frame: I420Frame) -> Result<gdk::Texture, I420Frame> {
        let (Some(yuv), Some(color_state)) = (self.yuv, self.color_state.as_ref()) else { return Err(frame) };
        let (width, height) = (frame.width as usize, frame.height as usize);
        let builder = gdk::MemoryTextureBuilder::new()
            .set_bytes(Some(&glib::Bytes::from_owned(frame.data)))
            .set_width(frame.width as i32)
            .set_height(frame.height as i32)
            .set_format(gdk::MemoryFormat::__Unknown(MEMORY_G8_B8_R8_420))
            .set_color_state(color_state)
            .set_stride(width);
        let raw = builder.to_glib_none().0;
        // SAFETY: GTK 4.20's calls (YuvUpload::find), on a live builder; planes 1 and 2 exist in this format.
        unsafe {
            (yuv.set_stride_for_plane)(raw, 1, width / 2);
            (yuv.set_stride_for_plane)(raw, 2, width / 2);
            (yuv.set_offset)(raw, 1, width * height);
            (yuv.set_offset)(raw, 2, width * height + (width / 2) * (height / 2));
        }
        Ok(builder.build())
    }

    fn dmabuf_texture(&self, frame: Arc<DmabufFrame>) -> Option<gdk::Texture> {
        let mut builder = gdk::DmabufTextureBuilder::new()
            .set_display(&self.display)
            .set_width(frame.width)
            .set_height(frame.height)
            .set_fourcc(frame.fourcc)
            .set_modifier(frame.modifier)
            .set_n_planes(frame.planes.len() as u32)
            .set_color_state(self.color_state.as_ref());
        for (index, plane) in frame.planes.iter().enumerate() {
            // SAFETY: the descriptor stays open while the frame lives, and the frame lives until GTK releases the
            // texture (the release function holds it).
            builder = unsafe { builder.set_fd(index as u32, plane.fd) }.set_offset(index as u32, plane.offset).set_stride(index as u32, plane.stride);
        }
        // SAFETY: as above.
        unsafe { builder.build_with_release_func(move || drop(frame)) }.ok()
    }
}

/// The window's side of choosing the VP8 decoder: the dmabuf formats GTK imports.
pub struct DecoderPlan {
    dmabuf_formats: Vec<(u32, u64)>,
    cpu_only: bool,
}

impl DecoderPlan {
    /// The hardware VP8 decoder for received streams, where the probe found one handing over dmabufs that GTK can
    /// import; `None` leaves decoding to libvpx.
    pub fn factory(self) -> Option<DecoderFactory> {
        if self.cpu_only {
            return None;
        }
        let path = vox_linux::probe::probe().best(Codec::Vp8, Direction::Decode)?;
        let format = vox_linux::video::drm_format_from_name(path.dmabuf.as_deref()?)?;
        if !path.backend.is_hardware() || !self.dmabuf_formats.contains(&format) {
            return None;
        }
        let element = path.element.clone();
        let formats = self.dmabuf_formats;
        Some(DecoderFactory::new(move || Vp8HardwareDecoder::new(&element, &formats).ok().map(|decoder| Box::new(HardwareVp8(decoder)) as Box<dyn Vp8Decode>)))
    }
}

/// `vox_linux`'s hardware decoder as a call's VP8 decoder: its pictures stay dmabufs.
struct HardwareVp8(Vp8HardwareDecoder);

impl Vp8Decode for HardwareVp8 {
    fn name(&self) -> &str {
        self.0.element()
    }

    fn decode(&mut self, data: &[u8]) -> Result<Vec<Picture>, VideoError> {
        let frames = self.0.decode(data).map_err(|error| VideoError::Codec(error.to_string()))?;
        Ok(frames.into_iter().map(|frame| Picture::Native(NativePicture { width: frame.width, height: frame.height, inner: Arc::new(frame) })).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::{graphene, gsk};
    use vox_call::video::{Vp8Decoder, Vp8Encoder};

    /// Eight bars in limited-range BT.601: white, yellow, cyan, green, magenta, red, blue, black, as (Y, U, V), with
    /// the sRGB each should come out as.
    const BARS: [((u8, u8, u8), [u8; 3]); 8] = [
        ((235, 128, 128), [255, 255, 255]),
        ((210, 16, 146), [255, 255, 0]),
        ((170, 166, 16), [0, 255, 255]),
        ((145, 54, 34), [0, 255, 0]),
        ((106, 202, 222), [255, 0, 255]),
        ((81, 90, 240), [255, 0, 0]),
        ((41, 240, 110), [0, 0, 255]),
        ((16, 128, 128), [0, 0, 0]),
    ];

    fn bars(width: u32, height: u32) -> I420Frame {
        let (luma, chroma) = ((width * height) as usize, ((width / 2) * (height / 2)) as usize);
        let mut data = vec![0u8; luma + 2 * chroma];
        let bar = |column: u32, across: u32| BARS[(column * 8 / across) as usize].0;
        for row in 0..height {
            for column in 0..width {
                data[(row * width + column) as usize] = bar(column, width).0;
            }
        }
        for row in 0..height / 2 {
            for column in 0..width / 2 {
                let index = (row * (width / 2) + column) as usize;
                data[luma + index] = bar(column, width / 2).1;
                data[luma + chroma + index] = bar(column, width / 2).2;
            }
        }
        I420Frame { width, height, data }
    }

    /// The texture drawn by GTK's GL renderer, as the window would, and read back: each bar's middle.
    fn drawn_bars(display: &gdk::Display, texture: &gdk::Texture) -> Vec<[u8; 3]> {
        let renderer = gsk::GLRenderer::new();
        renderer.realize_for_display(display).expect("a GL renderer");
        let (width, height) = (texture.width(), texture.height());
        let bounds = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
        let drawn = renderer.render_texture(gsk::TextureNode::new(texture, &bounds), Some(&bounds));
        renderer.unrealize();
        let mut downloader = gdk::TextureDownloader::new(&drawn);
        downloader.set_format(gdk::MemoryFormat::R8g8b8a8);
        let (bytes, stride) = downloader.download_bytes();
        (0..8)
            .map(|bar| {
                let (column, row) = ((bar * 2 + 1) * width as usize / 16, height as usize / 2);
                let at = row * stride + column * 4;
                [bytes[at], bytes[at + 1], bytes[at + 2]]
            })
            .collect()
    }

    fn assert_close(what: &str, got: &[[u8; 3]], want: &[[u8; 3]], tolerance: u8) {
        for (bar, (got, want)) in got.iter().zip(want).enumerate() {
            assert!(got.iter().zip(want).all(|(a, b)| a.abs_diff(*b) <= tolerance), "{what}: bar {bar} is {got:?}, not {want:?}");
        }
    }

    /// Each rung GTK and this machine have draws the same colours as the CPU's conversion, and those are the bars'.
    /// Needs a display (skipped without one, as in CI's container).
    #[test]
    fn every_rung_draws_the_same_colours() {
        if gtk::init().is_err() {
            return;
        }
        let Some(display) = gdk::Display::default() else { return };
        let video = VideoDisplay::new(&display);
        let (width, height) = (320, 240);
        let mut encoder = Vp8Encoder::new(width, height, 4000, 30).unwrap();
        let keyframe = encoder.encode(&bars(width, height), true).unwrap().remove(0).data;
        let decoded = Vp8Decoder::new().unwrap().decode(&keyframe).unwrap().remove(0);
        let cpu = VideoDisplay { yuv: None, ..VideoDisplay::new(&display) };
        let (texture, rung) = cpu.i420_texture(decoded.clone());
        assert_eq!(rung, Rung::CpuRgb);
        let reference = drawn_bars(&display, &texture);
        assert_close("the CPU's conversion", &reference, &BARS.map(|(_, rgb)| rgb), 12);
        let mut checked = vec![Rung::CpuRgb];
        let (texture, rung) = video.i420_texture(decoded);
        if rung == Rung::YuvTexture {
            assert_close("a YUV texture", &drawn_bars(&display, &texture), &reference, 6);
            checked.push(rung);
        }
        let Some(factory) = video.decoder_plan().factory() else {
            eprintln!("rungs checked: {checked:?}");
            return;
        };
        let mut decoder = factory.make().expect("the hardware decoder");
        let pictures = decoder.decode(&keyframe).unwrap();
        let (texture, rung) = video.texture(pictures.into_iter().next().expect("a picture")).expect("a texture");
        assert_eq!(rung, Rung::Dmabuf);
        assert_close("a dmabuf texture", &drawn_bars(&display, &texture), &reference, 6);
        checked.push(rung);
        eprintln!("rungs checked: {checked:?}");
    }
}
