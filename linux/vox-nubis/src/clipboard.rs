//! Whether the clipboard holds an image, for Paste from Clipboard in the composer's Add menu and the conversation's
//! picture menu (DESIGN.md, "The main window" and "The conversation details"): a picture as image data (a screenshot,
//! an image copied in a browser) or files with an image among them (copied in Files). Items offered only then are
//! enabled while it holds one and hidden otherwise (`hidden-when`).
//!
//! One watch for the app, on the clipboard's own `changed` signal (no polling): it reads the formats, and for a list
//! of files their names, never a picture's data until one is pasted.

use crate::conversation::{copied_files, GNOME_COPIED_FILES};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;

/// An image on the clipboard, as pasted.
pub enum Image {
    Picture(gdk::Texture),
    File(PathBuf),
}

#[derive(Default)]
struct Watch {
    connected: bool,
    holds: bool,
    /// Counts the checks, so an answer read after the clipboard changed again is dropped.
    generation: u64,
    /// Told each change; each says `false` once what it changes is gone, and is dropped.
    followers: Vec<Box<dyn Fn(bool) -> bool>>,
}

thread_local! {
    static WATCH: RefCell<Watch> = RefCell::default();
}

fn clipboard() -> Option<gdk::Clipboard> {
    gdk::Display::default().map(|display| display.clipboard())
}

/// Whether the clipboard holds an image, as last read.
pub fn holds_image() -> bool {
    WATCH.with_borrow(|watch| watch.holds)
}

/// Calls `on_change` with whether the clipboard holds an image, now and at each change, until it returns `false`.
pub fn follow(on_change: impl Fn(bool) -> bool + 'static) {
    let holds = holds_image();
    if !on_change(holds) {
        return;
    }
    let connect = WATCH.with_borrow_mut(|watch| {
        watch.followers.push(Box::new(on_change));
        !std::mem::replace(&mut watch.connected, true)
    });
    if connect {
        if let Some(clipboard) = clipboard() {
            clipboard.connect_changed(check);
            check(&clipboard);
        }
    }
}

fn tell(generation: u64, holds: bool) {
    let followers = WATCH.with_borrow_mut(|watch| {
        if watch.generation != generation {
            return None;
        }
        watch.holds = holds;
        Some(std::mem::take(&mut watch.followers))
    });
    let Some(followers) = followers else { return };
    let kept: Vec<_> = followers.into_iter().filter(|follower| follower(holds)).collect();
    WATCH.with_borrow_mut(|watch| {
        let added = std::mem::take(&mut watch.followers);
        watch.followers = kept;
        watch.followers.extend(added);
    });
}

fn check(clipboard: &gdk::Clipboard) {
    let generation = WATCH.with_borrow_mut(|watch| {
        watch.generation += 1;
        watch.generation
    });
    let formats = clipboard.formats();
    let types = formats.clone().union_deserialize_types();
    if types.contains_type(gdk::Texture::static_type()) {
        return tell(generation, true);
    }
    let file_list = types.contains_type(gdk::FileList::static_type());
    if !file_list && !formats.contain_mime_type(GNOME_COPIED_FILES) {
        return tell(generation, false);
    }
    let clipboard = clipboard.clone();
    glib::spawn_future_local(async move {
        let holds = files(&clipboard, file_list).await.iter().any(is_image);
        tell(generation, holds);
    });
}

async fn files(clipboard: &gdk::Clipboard, file_list: bool) -> Vec<gio::File> {
    if file_list {
        let value = clipboard.read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT).await.ok();
        return value.and_then(|value| value.get::<gdk::FileList>().ok()).map(|list| list.files()).unwrap_or_default();
    }
    copied_files(clipboard).await
}

/// A local file whose name says it is an image.
fn is_image(file: &gio::File) -> bool {
    let Some(path) = file.path() else { return false };
    let (kind, _) = gio::content_type_guess(Some(&path), None);
    gio::content_type_get_mime_type(&kind).is_some_and(|mime| mime.starts_with("image/"))
}

/// The image on the clipboard, for a conversation's picture: a picture's data, else the first image among its files.
pub async fn read_image() -> Option<Image> {
    let clipboard = clipboard()?;
    let formats = clipboard.formats();
    let types = formats.clone().union_deserialize_types();
    if types.contains_type(gdk::Texture::static_type()) {
        if let Ok(Some(texture)) = clipboard.read_texture_future().await {
            return Some(Image::Picture(texture));
        }
    }
    let file_list = types.contains_type(gdk::FileList::static_type());
    if !file_list && !formats.contain_mime_type(GNOME_COPIED_FILES) {
        return None;
    }
    files(&clipboard, file_list).await.into_iter().find(is_image).and_then(|file| file.path()).map(Image::File)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_image_is_known_by_its_name() {
        assert!(is_image(&gio::File::for_path("/home/anna/Pictures/Screenshot.png")));
        assert!(is_image(&gio::File::for_path("/home/anna/photo.JPG")));
        assert!(!is_image(&gio::File::for_path("/home/anna/notes.txt")));
        assert!(!is_image(&gio::File::for_uri("https://example.com/picture.png")), "a web address is a link, not a file");
    }
}
