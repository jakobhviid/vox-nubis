//! Pictures made smaller before they are sent (SPEC.md, "Sending files"): a large photo is scaled to fit
//! [`LONGEST_EDGE`] pixels and sent as a JPEG, turned the way its camera meant, without its metadata (the place it
//! was taken among it). A picture with transparency stays a PNG. Anything else, or a picture that would not come out
//! clearly smaller, is sent as it is.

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

/// The picture in `bytes` (its file name `name`) made smaller, or `None` to send it as it is: it is no picture this
/// can shrink (a GIF may move; HEIC and SVG are not read), it is small already, or shrinking would not save enough.
pub fn smaller(bytes: &[u8], name: &str) -> Option<Smaller> {
    let reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let format = reader.format()?;
    if !matches!(format, ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::WebP | ImageFormat::Bmp) {
        return None;
    }
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).ok()?;
    if let Some(orientation) = orientation {
        picture.apply_orientation(orientation);
    }
    let too_large = picture.width().max(picture.height()) > LONGEST_EDGE;
    if !too_large && bytes.len() < WORTH_SHRINKING {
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
    if out.len() as f64 > bytes.len() as f64 * MUST_SAVE {
        return None;
    }
    let stem = std::path::Path::new(name).file_stem().map(|stem| stem.to_string_lossy().to_string()).filter(|stem| !stem.is_empty()).unwrap_or_else(|| "picture".into());
    Some(Smaller { bytes: out, name: format!("{stem}.{extension}") })
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage, Rgba, RgbaImage};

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
        let smaller = smaller(&original, "holiday.png").expect("made smaller");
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
        let smaller = smaller(&original, "logo.png").expect("made smaller");
        assert_eq!(smaller.name, "logo.png");
        let sent = image::load_from_memory(&smaller.bytes).unwrap();
        assert_eq!(sent.width(), 1600);
        assert!(sent.color().has_alpha());
    }

    #[test]
    fn a_small_picture_and_what_is_no_picture_are_sent_as_they_are() {
        assert_eq!(smaller(&photo(300, 200), "small.png"), None);
        assert_eq!(smaller(b"GIF89a not really", "moving.gif"), None);
        assert_eq!(smaller(b"%PDF-1.7", "paper.pdf"), None);
    }
}
