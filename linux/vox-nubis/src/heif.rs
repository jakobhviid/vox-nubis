//! HEIF pictures (HEIC, a phone camera's) where the server has no preview of them (ARCHITECTURE.md, "Pictures in
//! HEIF"): Nextcloud previews HEIC only with an Imagick that reads HEIF. They are decoded here through the system's
//! image loading, GdkPixbuf (glycin and libheif underneath, as the system has them), which GTK links anyway; where
//! it cannot decode HEVC, a HEIC stays a file card that opens in the browser. The same decoding turns a HEIC into a
//! JPEG before it is sent, where pictures are sent smaller (`vox_core::pictures::smaller`).

use crate::conversation::ConversationView;
use crate::{tasks, util};
use gtk::{gdk, gdk_pixbuf, glib};
use gtk::prelude::*;
use std::sync::OnceLock;
use vox_core::pictures::{is_heif_type, Decoded};
use vox_core::talk_api::rich::FileRef;

/// A HEIC larger than this is not fetched to be shown: it stays a file card.
const LARGEST: u64 = 40 * 1024 * 1024;

/// A 64-pixel HEIC (HEVC, as phones write them), made for this, to learn whether the system decodes HEIC.
const PROBE: &[u8] = include_bytes!("probe.heic");

/// Whether the system decodes HEIC (HEVC in HEIF): Fedora's own packages do not (HEVC is in RPM Fusion's
/// `libheif-freeworld` or `libavcodec-freeworld`), GNOME's Flatpak runtime does with its codecs extension, Debian and
/// Ubuntu do with `libheif-plugin-libde265`. Learned once, by decoding [`PROBE`]; a caller on the main loop waits
/// for a probe already on its way ([`start_probe`]).
pub fn decodes() -> bool {
    static DECODES: OnceLock<bool> = OnceLock::new();
    *DECODES.get_or_init(|| decode(PROBE, Some(64)).is_some_and(|decoded| decoded.width == 64 && decoded.height == 64))
}

/// Learns [`decodes`] off the main loop, at low cost, before the first HEIC needs it.
pub fn start_probe() {
    tasks::runtime().spawn_blocking(decodes);
}

/// Whether a file shows as a picture or video in the timeline: the server has a preview of it, or it is a HEIF
/// picture this system decodes.
pub fn shows_as_picture(file: &FileRef) -> bool {
    (file.preview_available && (file.is_image() || file.is_video())) || decoded_here(file)
}

/// A HEIF picture without the server's preview, small enough to fetch, on a system that decodes HEIC.
fn decoded_here(file: &FileRef) -> bool {
    !file.preview_available && is_heif(file) && file.size.is_none_or(|size| size <= LARGEST) && decodes()
}

fn is_heif(file: &FileRef) -> bool {
    is_heif_type(&file.mimetype) || [".heic", ".heif"].iter().any(|extension| file.name.to_ascii_lowercase().ends_with(extension))
}

/// A file's picture at about `width` by `height` pixels, handed to `done` on the main loop: the server's preview, or
/// for a HEIF picture without one (or whose preview fails), the file fetched into the cache and decoded here.
pub fn load(view: &ConversationView, file: &FileRef, width: u32, height: u32, done: impl FnOnce(Option<gdk::Texture>) + 'static) {
    let client = view.session.client.clone();
    let heif = is_heif(file) && file.size.is_none_or(|size| size <= LARGEST);
    // Where the files of a conversation are fetched to, so a drag out finds it there too.
    let local = view.store.dragged_folder().join(&file.id).join(&file.name);
    let (preview, id, user, path) = (file.preview_available, file.id.clone(), view.own_user().to_string(), file.path.clone());
    let longest = width.max(height);
    tasks::run(
        async move {
            if preview {
                if let Ok(bytes) = client.file_preview(&id, width, height).await {
                    return Some(Picture::Encoded(bytes));
                }
            }
            if !heif {
                return None;
            }
            if !tokio::task::spawn_blocking(decodes).await.unwrap_or(false) {
                return None;
            }
            if !local.exists() {
                let folder = local.parent()?.to_path_buf();
                tokio::fs::create_dir_all(&folder).await.ok()?;
                // A name of its own while it arrives: a drag out may be fetching the same file.
                let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
                let partial = folder.join(format!(".{stamp:x}.partial"));
                let mut writer = tokio::fs::File::create(&partial).await.ok()?;
                let fetched = client.download_to(&user, &path, &mut writer, |_| {}).await;
                drop(writer);
                if fetched.is_err() || tokio::fs::rename(&partial, &local).await.is_err() {
                    let _ = tokio::fs::remove_file(&partial).await;
                    return None;
                }
            }
            let bytes = tokio::fs::read(&local).await.ok()?;
            tokio::task::spawn_blocking(move || decode(&bytes, Some(longest))).await.ok().flatten().map(Picture::Decoded)
        },
        move |picture: Option<Picture>| {
            done(match picture {
                Some(Picture::Encoded(bytes)) => util::texture(&bytes),
                Some(Picture::Decoded(decoded)) => Some(texture(decoded)),
                None => None,
            })
        },
    );
}

/// A picture as it comes back from [`load`]'s work: the server's preview to read, or pixels decoded here.
enum Picture {
    Encoded(Vec<u8>),
    Decoded(Decoded),
}

/// A picture of any format GdkPixbuf reads (HEIF among them where the system has a loader for it), turned the way it
/// is meant (HEIF's own rotation and mirroring, or EXIF's orientation), made to fit `longest` pixels where it is
/// larger. Blocks: call it off the main loop.
pub fn decode(bytes: &[u8], longest: Option<u32>) -> Option<Decoded> {
    let loader = gdk_pixbuf::PixbufLoader::new();
    if let Some(longest) = longest.and_then(|longest| i32::try_from(longest).ok()) {
        loader.connect_size_prepared(move |loader, width, height| {
            let largest = width.max(height);
            if largest > longest {
                let scale = f64::from(longest) / f64::from(largest);
                loader.set_size(((f64::from(width) * scale).round() as i32).max(1), ((f64::from(height) * scale).round() as i32).max(1));
            }
        });
    }
    let written = loader.write(bytes).is_ok();
    // Closed in any case, or GdkPixbuf warns of a loader dropped while open.
    if !(loader.close().is_ok() && written) {
        return None;
    }
    let pixbuf = loader.pixbuf()?;
    let pixbuf = pixbuf.apply_embedded_orientation().unwrap_or(pixbuf);
    let pixbuf = if pixbuf.has_alpha() { pixbuf } else { pixbuf.add_alpha(false, 0, 0, 0).ok()? };
    if pixbuf.bits_per_sample() != 8 || pixbuf.n_channels() != 4 {
        return None;
    }
    let (width, height, stride) = (usize::try_from(pixbuf.width()).ok()?, usize::try_from(pixbuf.height()).ok()?, usize::try_from(pixbuf.rowstride()).ok()?);
    let pixels = pixbuf.read_pixel_bytes();
    let mut rgba = Vec::with_capacity(width * height * 4);
    for row in 0..height {
        rgba.extend_from_slice(pixels.get(row * stride..row * stride + width * 4)?);
    }
    Some(Decoded { width: width as u32, height: height as u32, rgba })
}

/// Linux's picture decoder for the core (`vox_core::pictures::PictureDecoder`): HEIF through GdkPixbuf's loaders.
pub struct Decoder;

impl vox_core::pictures::PictureDecoder for Decoder {
    fn decode(&self, bytes: &[u8]) -> Option<Decoded> {
        decode(bytes, None)
    }
}

/// A picture file decoded, for a thumbnail before it is sent; `None` for anything larger than a HEIC is fetched at.
pub fn decode_file(path: &std::path::Path, longest: u32) -> Option<Decoded> {
    if std::fs::metadata(path).ok()?.len() > LARGEST {
        return None;
    }
    decode(&std::fs::read(path).ok()?, Some(longest))
}

/// Pixels as a texture GTK draws.
pub fn texture(decoded: Decoded) -> gdk::Texture {
    let stride = decoded.width as usize * 4;
    gdk::MemoryTexture::new(decoded.width as i32, decoded.height as i32, gdk::MemoryFormat::R8g8b8a8, &glib::Bytes::from_owned(decoded.rgba), stride).upcast()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_png_is_decoded_turned_and_fitted() {
        // GdkPixbuf reads PNG itself, on every system: the decoding and fitting are checked without HEVC.
        let mut png = Vec::new();
        let picture = gdk_pixbuf::Pixbuf::new(gdk_pixbuf::Colorspace::Rgb, false, 8, 300, 200).unwrap();
        picture.fill(0x2060a0ff);
        png.extend_from_slice(&picture.save_to_bufferv("png", &[]).unwrap());
        let decoded = decode(&png, Some(150)).expect("decoded");
        assert_eq!((decoded.width, decoded.height), (150, 100));
        assert_eq!(decoded.rgba.len(), 150 * 100 * 4);
        assert_eq!(&decoded.rgba[..4], &[0x20, 0x60, 0xa0, 0xff]);
        let whole = decode(&png, Some(2048)).expect("decoded");
        assert_eq!((whole.width, whole.height), (300, 200), "a small picture is not made larger");
        assert!(decode(b"not a picture", None).is_none());
    }

    #[test]
    fn heif_is_known_by_type_or_name() {
        let file = |name: &str, mimetype: &str| FileRef {
            id: "1".into(),
            name: name.into(),
            path: format!("Talk/{name}"),
            link: None,
            mimetype: mimetype.into(),
            size: None,
            preview_available: false,
            width: None,
            height: None,
            blurhash: None,
            etag: None,
        };
        assert!(is_heif(&file("IMG_0001.HEIC", "application/octet-stream")));
        assert!(is_heif(&file("photo", "image/heif")));
        assert!(!is_heif(&file("photo.jpg", "image/jpeg")));
    }
}
