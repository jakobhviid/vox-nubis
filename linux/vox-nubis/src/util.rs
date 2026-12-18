//! Small helpers the pages share: textures from bytes, times as people read them, file sizes.

use gtk::{gdk, glib};

/// A texture from image bytes (PNG, JPEG, SVG as GdkPixbuf reads them). Talk's emoji pictures are drawn here
/// (`vox_core::pictures::EmojiAvatar`): librsvg draws their text as outlines, which loses a colour emoji.
pub fn texture(bytes: &[u8]) -> Option<gdk::Texture> {
    if let Some(emoji) = vox_core::pictures::EmojiAvatar::from_svg(bytes) {
        if let Some(texture) = emoji_texture(&emoji) {
            return Some(texture);
        }
    }
    gdk::Texture::from_bytes(&glib::Bytes::from(bytes)).ok()
}

/// An emoji picture drawn by GTK's own text renderer: the emoji, centred, on its colour.
fn emoji_texture(avatar: &vox_core::pictures::EmojiAvatar) -> Option<gdk::Texture> {
    use gtk::prelude::*;
    const SIDE: f32 = 256.0;
    let display = gdk::Display::default()?;
    let background = gdk::RGBA::parse(format!("#{}", avatar.color)).ok()?;
    let snapshot = gtk::Snapshot::new();
    let bounds = gtk::graphene::Rect::new(0.0, 0.0, SIDE, SIDE);
    snapshot.append_color(&background, &bounds);
    let layout = gtk::Label::new(None).create_pango_layout(Some(&avatar.emoji));
    let mut font = gtk::pango::FontDescription::new();
    font.set_absolute_size(f64::from(SIDE) * 0.5 * f64::from(gtk::pango::SCALE));
    layout.set_font_description(Some(&font));
    let (width, height) = layout.pixel_size();
    snapshot.translate(&gtk::graphene::Point::new((SIDE - width as f32) / 2.0, (SIDE - height as f32) / 2.0));
    snapshot.append_layout(&layout, &gdk::RGBA::BLACK);
    let node = snapshot.to_node()?;
    let renderer = gtk::gsk::CairoRenderer::new();
    renderer.realize_for_display(&display).ok()?;
    let texture = renderer.render_texture(node, Some(&bounds));
    renderer.unrealize();
    Some(texture)
}

/// A texture from RGB pixels.
pub fn rgb_texture(width: u32, height: u32, rgb: Vec<u8>) -> gdk::Texture {
    gdk::MemoryTexture::new(width as i32, height as i32, gdk::MemoryFormat::R8g8b8, &glib::Bytes::from_owned(rgb), (width * 3) as usize).upcast()
}

use gtk::prelude::Cast;

/// A message's time: the time of day today, the weekday this week, the date otherwise.
pub fn short_time(timestamp: i64) -> String {
    let Ok(time) = glib::DateTime::from_unix_local(timestamp) else { return String::new() };
    let Ok(now) = glib::DateTime::now_local() else { return String::new() };
    let format = if time.ymd() == now.ymd() {
        "%H:%M"
    } else if now.difference(&time).as_seconds() < 6 * 24 * 3600 {
        "%a"
    } else {
        "%x"
    };
    time.format(format).map(|text| text.to_string()).unwrap_or_default()
}

/// The time of day, for a message in the timeline.
pub fn clock(timestamp: i64) -> String {
    glib::DateTime::from_unix_local(timestamp).and_then(|time| time.format("%H:%M")).map(|text| text.to_string()).unwrap_or_default()
}

/// A day's heading in the timeline.
pub fn day(timestamp: i64) -> String {
    let Ok(time) = glib::DateTime::from_unix_local(timestamp) else { return String::new() };
    let Ok(now) = glib::DateTime::now_local() else { return String::new() };
    if time.ymd() == now.ymd() {
        return "Today".into();
    }
    if let Ok(yesterday) = now.add_days(-1) {
        if time.ymd() == yesterday.ymd() {
            return "Yesterday".into();
        }
    }
    time.format("%A, %e %B %Y").map(|text| text.trim().to_string()).unwrap_or_default()
}

pub fn day_key(timestamp: i64) -> (i32, i32, i32) {
    glib::DateTime::from_unix_local(timestamp).map(|time| time.ymd()).unwrap_or((0, 0, 0))
}

pub fn file_size(bytes: u64) -> String {
    glib::format_size(bytes).to_string()
}

/// Opens a web, mail or phone address in the system's app for it. Other schemes (from server-sent links) are
/// refused: a message could otherwise start any handler on the computer.
pub fn open_uri(uri: &str) {
    let scheme = uri.split(':').next().unwrap_or_default().to_ascii_lowercase();
    if !matches!(scheme.as_str(), "http" | "https" | "mailto" | "tel") {
        return;
    }
    let _ = gtk::gio::AppInfo::launch_default_for_uri(uri, None::<&gtk::gio::AppLaunchContext>);
}

/// A button row with a style added: set through the builder, `css-classes` would replace the row's own `button` class,
/// and it would lose its look.
pub fn button_row(row: adw::ButtonRow, style: &str) -> adw::ButtonRow {
    gtk::prelude::WidgetExt::add_css_class(&row, style);
    row
}
