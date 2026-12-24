//! Pictures made smaller before they are sent (SPEC.md, "Attachments"): a large photo is scaled to fit
//! [`LONGEST_EDGE`] pixels and sent as a JPEG, turned the way its camera meant, without its metadata (the place it
//! was taken among it). A picture with transparency stays a PNG. Anything else, or a picture that would not come out
//! clearly smaller, is sent as it is.
//!
//! A HEIF picture (HEIC, a phone camera's) is always sent as a JPEG, as many clients and servers cannot show HEIC.
//! This crate does not decode it (HEVC is no pure, portable crate's): the platform does, through its
//! [`PictureDecoder`], and hands over the pixels as [`Decoded`] (ARCHITECTURE.md, "Pictures in HEIF"). A platform
//! with a decoder of its own for every format (the Mac's ImageIO) may take them all; the rules of what is sent stay
//! here.
//!
//! A conversation's picture is made square before it is uploaded, because Talk refuses any other shape
//! ([`square_avatar`]). Talk draws an emoji picture as an SVG with the emoji as text, which SVG renderers that draw
//! text as outlines (librsvg) show without the emoji: [`EmojiAvatar::from_svg`] reads it back, so an app draws it
//! with its own text renderer.

use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};

/// The longest edge a picture is sent with, in pixels.
pub const LONGEST_EDGE: u32 = 1600;
/// JPEG's quality, of 100.
const QUALITY: u8 = 82;
/// Pictures smaller than this, and within [`LONGEST_EDGE`], are left alone: shrinking them gains little and may blur a
/// screenshot's text.
const WORTH_SHRINKING: usize = 500 * 1024;
/// What is kept must be at most this share of the original's size.
const MUST_SAVE: f64 = 0.9;

/// A smaller picture to send in place of the original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Smaller {
    pub bytes: Vec<u8>,
    /// The original's name with the new format's extension.
    pub name: String,
}

/// A picture's pixels as a platform decoded them, for a format this crate does not read (HEIF): 8-bit RGBA, not
/// premultiplied, rows packed (`width * 4` bytes each), already turned the way the picture is meant to be seen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The platform's picture decoder: the formats it reads, as pixels at full size, upright. Linux's reads HEIF through
/// GdkPixbuf's loaders (`vox-nubis`'s `heif`); the Mac's reads every format with ImageIO. A closure is one too.
pub trait PictureDecoder: Send + Sync {
    /// Whether the platform decodes this picture rather than this crate: HEIF by default, which this crate cannot.
    fn decodes(&self, bytes: &[u8]) -> bool {
        is_heif(bytes)
    }

    /// The picture's pixels; `None` when it cannot read it.
    fn decode(&self, bytes: &[u8]) -> Option<Decoded>;
}

impl<Decode: Fn(&[u8]) -> Option<Decoded> + Send + Sync> PictureDecoder for Decode {
    fn decode(&self, bytes: &[u8]) -> Option<Decoded> {
        self(bytes)
    }
}

/// The picture in `bytes` (its file name `name`) made smaller, or `None` to send it as it is: it is no picture this
/// can shrink (a GIF may move; SVG is not read), it is small already, or shrinking would not save enough. A HEIF
/// still picture ([`is_heif`]) is decoded by the platform's `decoder` and always becomes a JPEG (a PNG with
/// transparency); one the decoder cannot read is sent as it is.
pub fn smaller(bytes: &[u8], name: &str, decoder: &dyn PictureDecoder) -> Option<Smaller> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let heif = is_heif(bytes);
    let mut picture = match reader.format() {
        _ if decoder.decodes(bytes) => {
            let decoded = decoder.decode(bytes)?;
            DynamicImage::ImageRgba8(image::RgbaImage::from_raw(decoded.width, decoded.height, decoded.rgba)?)
        }
        Some(ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Bmp) => {
            let mut decoder = reader.into_decoder().ok()?;
            let orientation = decoder.orientation().ok();
            let mut picture = DynamicImage::from_decoder(decoder).ok()?;
            if let Some(orientation) = orientation {
                picture.apply_orientation(orientation);
            }
            picture
        }
        _ => return None,
    };
    let too_large = picture.width().max(picture.height()) > LONGEST_EDGE;
    if !heif && !too_large && bytes.len() < WORTH_SHRINKING {
        return None;
    }
    if too_large {
        picture = picture.resize(LONGEST_EDGE, LONGEST_EDGE, FilterType::Lanczos3);
    }
    let transparent = picture.color().has_alpha() && picture.to_rgba8().pixels().any(|pixel| pixel.0[3] < 255);
    let mut out = Vec::new();
    let extension = if transparent {
        picture.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).ok()?;
        "png"
    } else {
        JpegEncoder::new_with_quality(&mut out, QUALITY).encode_image(&picture.to_rgb8()).ok()?;
        "jpg"
    };
    // A HEIF picture is converted for those who cannot show it, even where its JPEG is larger.
    if !heif && out.len() as f64 > bytes.len() as f64 * MUST_SAVE {
        return None;
    }
    let stem = std::path::Path::new(name).file_stem().map(|stem| stem.to_string_lossy().to_string()).filter(|stem| !stem.is_empty()).unwrap_or_else(|| "picture".into());
    Some(Smaller { bytes: out, name: format!("{stem}.{extension}") })
}

/// Whether `bytes` are a HEIF still picture (HEIC from a phone's camera, or AVIF): an ISO media file whose `ftyp`
/// box names a still-image brand as its major brand. Image sequences (`msf1`, `hevc`, `avis`) may move, and are not.
pub fn is_heif(bytes: &[u8]) -> bool {
    const STILL: [&[u8; 4]; 7] = [b"heic", b"heix", b"heim", b"heis", b"mif1", b"mif2", b"avif"];
    bytes.len() >= 12 && &bytes[4..8] == b"ftyp" && STILL.iter().any(|brand| bytes[8..12] == brand[..])
}

/// Whether a file's MIME type is HEIF's (`image/heic`, `image/heif`, as Nextcloud names them), sequences aside.
pub fn is_heif_type(mimetype: &str) -> bool {
    matches!(mimetype.to_ascii_lowercase().as_str(), "image/heic" | "image/heif")
}

/// A HEIF picture larger than this is not fetched to be shown: it stays a file card.
pub const HEIF_LARGEST: u64 = 40 * 1024 * 1024;

/// Whether a file is a HEIF picture by its MIME type or its name's extension.
pub fn is_heif_file(file: &talk_api::rich::FileRef) -> bool {
    is_heif_type(&file.mimetype) || [".heic", ".heif"].iter().any(|extension| file.name.to_ascii_lowercase().ends_with(extension))
}

/// Whether a file is a HEIF picture without the server's preview, small enough to fetch ([`HEIF_LARGEST`]): it shows
/// as a picture where the platform decodes HEIF (ARCHITECTURE.md, "Pictures in HEIF"), fetched and decoded there.
pub fn heif_without_preview(file: &talk_api::rich::FileRef) -> bool {
    !file.preview_available && is_heif_file(file) && file.size.is_none_or(|size| size <= HEIF_LARGEST)
}

/// The largest side a conversation's picture is uploaded with, in pixels.
pub const AVATAR_SIDE: u32 = 512;

/// A picture as a conversation's picture: turned the way its camera meant, its middle square, at most
/// [`AVATAR_SIDE`] wide, as a PNG. `None` for what this cannot read (JPEG, PNG, WebP and BMP are read).
pub fn square_avatar(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut decoder = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    let side = picture.width().min(picture.height());
    if side == 0 {
        return None;
    }
    let mut square = picture.crop_imm((picture.width() - side) / 2, (picture.height() - side) / 2, side, side);
    if side > AVATAR_SIDE {
        square = square.resize_exact(AVATAR_SIDE, AVATAR_SIDE, FilterType::Lanczos3);
    }
    let mut out = Vec::new();
    square.write_to(&mut Cursor::new(&mut out), ImageFormat::Png).ok()?;
    Some(out)
}

/// An emoji picture as Talk draws it: the emoji, on a background colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmojiAvatar {
    pub emoji: String,
    /// Six hex digits, without `#`.
    pub color: String,
}

impl EmojiAvatar {
    /// Reads Talk's SVG for an emoji picture (a `rect` filled with the colour, a `text` with the emoji); `None` for
    /// any other picture.
    pub fn from_svg(bytes: &[u8]) -> Option<Self> {
        let svg = std::str::from_utf8(bytes).ok()?;
        if !svg.contains("<svg") {
            return None;
        }
        let rect = &svg[svg.find("<rect")?..];
        let fill = &rect[rect.find("fill=\"#")? + 7..];
        let color = fill.get(..6).filter(|hex| hex.chars().all(|digit| digit.is_ascii_hexdigit()))?.to_ascii_lowercase();
        let text = &svg[svg.find("<text")?..];
        let inner = &text[text.find('>')? + 1..];
        let emoji = inner[..inner.find("</text>")?].trim().to_string();
        (!emoji.is_empty() && !emoji.contains('<')).then_some(EmojiAvatar { emoji, color })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

    #[test]
    fn a_heif_without_the_servers_preview_is_fetched_when_small_enough() {
        use talk_api::rich::FileRef;
        let photo = FileRef { name: "IMG_0001.HEIC".into(), mimetype: "application/octet-stream".into(), size: Some(3_000_000), ..FileRef::default() };
        assert!(heif_without_preview(&photo), "known by its extension");
        let typed = FileRef { name: "photo".into(), mimetype: "image/heic".into(), ..FileRef::default() };
        assert!(heif_without_preview(&typed), "known by its type, its size unknown");
        assert!(!heif_without_preview(&FileRef { preview_available: true, ..photo.clone() }), "the server's preview wins");
        assert!(!heif_without_preview(&FileRef { size: Some(HEIF_LARGEST + 1), ..photo.clone() }), "too large stays a card");
        assert!(!heif_without_preview(&FileRef { name: "IMG_0001.jpg".into(), ..photo }));
    }

    #[test]
    fn an_avatar_is_the_middle_square_at_most_512_wide() {
        let wide = square_avatar(&photo(1200, 800)).expect("a picture");
        let picture = image::load_from_memory(&wide).unwrap();
        assert_eq!((picture.width(), picture.height()), (512, 512));
        assert_eq!(image::guess_format(&wide).unwrap(), ImageFormat::Png);
        let small = image::load_from_memory(&square_avatar(&photo(100, 300)).unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (100, 100), "a small picture keeps its size");
        assert_eq!(square_avatar(b"%PDF-1.7"), None);
    }

    #[test]
    fn talks_emoji_picture_is_read_back() {
        let svg = r##"<?xml version="1.0" encoding="UTF-8" standalone="no"?>
		<svg width="512" height="512" version="1.1" viewBox="0 0 500 500" xmlns="http://www.w3.org/2000/svg">
			<rect width="100%" height="100%" fill="#9141AC"></rect>
			<text x="50%" y="330" style="font-size:240px;font-family:'Segoe UI',sans-serif;text-anchor:middle;">🤩</text>
		</svg>"##;
        assert_eq!(EmojiAvatar::from_svg(svg.as_bytes()), Some(EmojiAvatar { emoji: "🤩".into(), color: "9141ac".into() }));
        assert_eq!(EmojiAvatar::from_svg(b"<svg><rect fill=\"#ffffff\"/><text>AB</text></svg>").map(|avatar| avatar.emoji), Some("AB".into()));
        assert_eq!(EmojiAvatar::from_svg(b"\x89PNG"), None);
        assert_eq!(EmojiAvatar::from_svg(b"<svg><circle fill=\"#ffffff\"/></svg>"), None);
    }

    /// A noisy picture, so that it does not compress to nothing as a PNG.
    fn photo(width: u32, height: u32) -> Vec<u8> {
        let mut seed = 7u32;
        let picture = RgbImage::from_fn(width, height, |x, y| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            Rgb([(x % 256) as u8, (y % 256) as u8, (seed >> 24) as u8])
        });
        let mut out = Vec::new();
        DynamicImage::ImageRgb8(picture).write_to(&mut Cursor::new(&mut out), ImageFormat::Png).unwrap();
        out
    }

    #[test]
    fn a_large_photo_is_scaled_and_sent_as_a_jpeg() {
        let original = photo(3000, 2000);
        let smaller = smaller(&original, "holiday.png", &no_heif).expect("made smaller");
        assert_eq!(smaller.name, "holiday.jpg");
        assert!(smaller.bytes.len() < original.len());
        let sent = image::load_from_memory(&smaller.bytes).unwrap();
        assert_eq!((sent.width(), sent.height()), (1600, 1067));
        assert_eq!(image::guess_format(&smaller.bytes).unwrap(), ImageFormat::Jpeg);
    }

    #[test]
    fn transparency_stays_a_png() {
        let picture = RgbaImage::from_fn(2400, 1200, |x, y| Rgba([(x % 256) as u8, (y % 256) as u8, ((x * y) % 251) as u8, if x < 100 { 0 } else { 255 }]));
        let mut original = Vec::new();
        DynamicImage::ImageRgba8(picture).write_to(&mut Cursor::new(&mut original), ImageFormat::Png).unwrap();
        let smaller = smaller(&original, "logo.png", &no_heif).expect("made smaller");
        assert_eq!(smaller.name, "logo.png");
        let sent = image::load_from_memory(&smaller.bytes).unwrap();
        assert_eq!(sent.width(), 1600);
        assert!(sent.color().has_alpha());
    }

    #[test]
    fn a_small_picture_and_what_is_no_picture_are_sent_as_they_are() {
        assert_eq!(smaller(&photo(300, 200), "small.png", &no_heif), None);
        assert_eq!(smaller(b"GIF89a not really", "moving.gif", &no_heif), None);
        assert_eq!(smaller(b"%PDF-1.7", "paper.pdf", &no_heif), None);
    }

    fn no_heif(_: &[u8]) -> Option<Decoded> {
        panic!("only a HEIF picture is handed to the platform")
    }

    /// The start of a HEIC file as a phone writes it: its `ftyp` box, major brand `heic`.
    fn heic(major: &[u8; 4]) -> Vec<u8> {
        let mut bytes = vec![0, 0, 0, 24];
        bytes.extend_from_slice(b"ftyp");
        bytes.extend_from_slice(major);
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(b"mif1heic");
        bytes.extend_from_slice(&[0; 64]);
        bytes
    }

    #[test]
    fn heif_is_known_by_its_brand() {
        assert!(is_heif(&heic(b"heic")) && is_heif(&heic(b"mif1")) && is_heif(&heic(b"avif")));
        assert!(!is_heif(&heic(b"msf1")), "an image sequence may move");
        assert!(!is_heif(&heic(b"isom")), "an MP4 video is no picture");
        assert!(!is_heif(b"\x89PNG\r\n"));
        assert!(is_heif_type("image/heic") && is_heif_type("image/HEIF") && !is_heif_type("image/jpeg"));
    }

    #[test]
    fn heic_becomes_a_jpeg_through_the_platform() {
        // Small and already within the longest edge: a HEIC is converted all the same, turned as decoded.
        let decode = |_: &[u8]| Some(Decoded { width: 300, height: 400, rgba: [200, 120, 40, 255].repeat(300 * 400) });
        let sent = smaller(&heic(b"heic"), "IMG_0001.HEIC", &decode).expect("converted");
        assert_eq!(sent.name, "IMG_0001.jpg");
        assert_eq!(image::guess_format(&sent.bytes).unwrap(), ImageFormat::Jpeg);
        let picture = image::load_from_memory(&sent.bytes).unwrap();
        assert_eq!((picture.width(), picture.height()), (300, 400));
        // A large one is scaled to fit, as other pictures are.
        let decode = |_: &[u8]| Some(Decoded { width: 3200, height: 2400, rgba: [90, 90, 90, 255].repeat(3200 * 2400) });
        let picture = image::load_from_memory(&smaller(&heic(b"heic"), "big.heic", &decode).unwrap().bytes).unwrap();
        assert_eq!((picture.width(), picture.height()), (1600, 1200));
        // Where the platform cannot decode it, it goes as it is; pixels of the wrong length are refused.
        assert_eq!(smaller(&heic(b"heic"), "a.heic", &|_: &[u8]| None), None);
        assert_eq!(smaller(&heic(b"heic"), "a.heic", &|_: &[u8]| Some(Decoded { width: 10, height: 10, rgba: vec![0; 3] })), None);
    }
}
