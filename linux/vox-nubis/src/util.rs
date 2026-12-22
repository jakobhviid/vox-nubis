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

/// A message's time: the time of day today, the weekday this week, the date otherwise.
pub fn short_time(timestamp: i64) -> String {
    let Ok(time) = glib::DateTime::from_unix_local(timestamp) else { return String::new() };
    let Ok(now) = glib::DateTime::now_local() else { return String::new() };
    if time.ymd() == now.ymd() {
        return clock_of(&time);
    }
    let format = if now.difference(&time).as_seconds() < 6 * 24 * 3600 { "%a" } else { "%x" };
    time.format(format).map(|text| text.to_string()).unwrap_or_default()
}

/// The time of day, for a message in the timeline, in the desktop's clock format.
pub fn clock(timestamp: i64) -> String {
    glib::DateTime::from_unix_local(timestamp).map(|time| clock_of(&time)).unwrap_or_default()
}

/// A date with its time of day: "24 December 2026, 14:00".
pub fn date_and_time(timestamp: i64) -> String {
    let Ok(time) = glib::DateTime::from_unix_local(timestamp) else { return String::new() };
    let date = time.format("%e %B %Y").map(|text| text.trim().to_string()).unwrap_or_default();
    format!("{date}, {}", clock_of(&time))
}

/// When someone is back, from the time their status message clears: "Back at 14:00" today, "Back tomorrow at 9:00",
/// "Back on Tuesday at 9:00" this week, "Back on 24 December" later.
pub fn back_at(timestamp: i64) -> String {
    let (Ok(time), Ok(now)) = (glib::DateTime::from_unix_local(timestamp), glib::DateTime::now_local()) else { return String::new() };
    if time.ymd() == now.ymd() {
        return format!("Back at {}", clock_of(&time));
    }
    if now.add_days(1).is_ok_and(|tomorrow| tomorrow.ymd() == time.ymd()) {
        return format!("Back tomorrow at {}", clock_of(&time));
    }
    if time.difference(&now).as_seconds() < 6 * 24 * 3600 {
        return format!("Back on {} at {}", time.format("%A").map(|text| text.to_string()).unwrap_or_default(), clock_of(&time));
    }
    format!("Back on {}", time.format("%e %B").map(|text| text.trim().to_string()).unwrap_or_default())
}

fn clock_of(time: &glib::DateTime) -> String {
    let twelve = TWELVE_HOUR.with(std::cell::Cell::get);
    time.format(clock_pattern(twelve)).map(|text| text.trim().to_string()).unwrap_or_default()
}

/// Whether the desktop's clock is 12-hour, for what asks for a time (the lobby's start time, a scheduled message's).
pub fn twelve_hour() -> bool {
    TWELVE_HOUR.with(std::cell::Cell::get)
}

/// An hour of the day (0 to 23) on a 12-hour clock: 1 to 12, and whether it is after noon.
pub fn twelve_hour_of(hour: u32) -> (u32, bool) {
    let shown = match hour % 12 {
        0 => 12,
        other => other,
    };
    (shown, hour >= 12)
}

/// An hour on a 12-hour clock (1 to 12, and whether after noon) as an hour of the day, 0 to 23.
pub fn hour_of_day(twelve_hour: u32, after_noon: bool) -> u32 {
    twelve_hour % 12 + if after_noon { 12 } else { 0 }
}

/// The time of day as GNOME's clock shows it: "14:05", or "2:05 PM".
fn clock_pattern(twelve_hour: bool) -> &'static str {
    if twelve_hour { "%-l:%M %p" } else { "%H:%M" }
}

thread_local! {
    /// The desktop's clock format (`org.gnome.desktop.interface clock-format`): whether times are 12-hour.
    static TWELVE_HOUR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What tells of the clock format's changes, kept for the app's lifetime.
    static CLOCK_SOURCE: std::cell::RefCell<Option<glib::Object>> = const { std::cell::RefCell::new(None) };
}

/// Follows the desktop's clock format (12 or 24 hours) for every time the app shows, calling `changed` when it
/// changes so what shows times draws them again. In a Flatpak the setting is read through the Settings portal, as
/// the sandbox's own GSettings are the app's, not the desktop's; outside one, from GSettings, where the portal may
/// not run. GTK and libadwaita do not expose it. Without either, times stay 24-hour.
pub fn follow_clock_format(changed: impl Fn() + 'static) {
    use gtk::gio;
    use gtk::prelude::*;
    let changed = std::rc::Rc::new(changed);
    let take = move |value: &str| {
        let twelve = value == "12h";
        if TWELVE_HOUR.with(|current| current.replace(twelve)) != twelve {
            changed();
        }
    };
    if vox_linux::autostart::sandboxed() {
        gio::DBusProxy::for_bus(
            gio::BusType::Session,
            gio::DBusProxyFlags::DO_NOT_AUTO_START_AT_CONSTRUCTION,
            None,
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.Settings",
            gio::Cancellable::NONE,
            move |proxy| {
                let Ok(proxy) = proxy else { return };
                let take = std::rc::Rc::new(take);
                proxy.connect_local("g-signal", false, glib::clone!(
                    #[strong]
                    take,
                    move |values| {
                        let name = values.get(2).and_then(|value| value.get::<String>().ok());
                        let parameters = values.get(3).and_then(|value| value.get::<glib::Variant>().ok());
                        if let (Some("SettingChanged"), Some(parameters)) = (name.as_deref(), parameters) {
                            if let Some((namespace, key, value)) = parameters.get::<(String, String, glib::Variant)>() {
                                if namespace == "org.gnome.desktop.interface" && key == "clock-format" {
                                    if let Some(value) = portal_string(&value) {
                                        take(&value);
                                    }
                                }
                            }
                        }
                        None
                    }
                ));
                // ReadOne is the portal's second version; Read, which wraps the value once more, its first.
                let arguments = ("org.gnome.desktop.interface", "clock-format").to_variant();
                let (first, again) = (proxy.clone(), arguments.clone());
                proxy.call("ReadOne", Some(&arguments), gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE, move |answer| {
                    let read = |answer: Result<glib::Variant, glib::Error>| answer.ok().and_then(|answer| answer.child_value(0).get::<glib::Variant>()).and_then(|value| portal_string(&value));
                    match read(answer) {
                        Some(value) => take(&value),
                        None => first.call("Read", Some(&again), gio::DBusCallFlags::NONE, 2000, gio::Cancellable::NONE, move |answer| {
                            if let Some(value) = read(answer) {
                                take(&value);
                            }
                        }),
                    }
                });
                CLOCK_SOURCE.with(|source| *source.borrow_mut() = Some(proxy.upcast()));
            },
        );
        return;
    }
    let Some(schema) = gio::SettingsSchemaSource::default().and_then(|source| source.lookup("org.gnome.desktop.interface", true)) else { return };
    if !schema.has_key("clock-format") {
        return;
    }
    let settings = gio::Settings::new("org.gnome.desktop.interface");
    take(&settings.string("clock-format"));
    settings.connect_changed(Some("clock-format"), move |settings, key| take(&settings.string(key)));
    CLOCK_SOURCE.with(|source| *source.borrow_mut() = Some(settings.upcast()));
}

/// A string from the portal, unwrapping the variants it may be boxed in.
fn portal_string(value: &glib::Variant) -> Option<String> {
    let mut value = value.clone();
    while value.is_type(glib::VariantTy::VARIANT) {
        value = value.as_variant()?;
    }
    value.get::<String>()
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

/// An avatar with a status dot at its lower end, as GNOME's chat apps show who is reachable; the dot follows
/// [`show_status`].
pub fn avatar_with_status(avatar: &adw::Avatar) -> (gtk::Overlay, gtk::Box) {
    let dot = gtk::Box::builder().halign(gtk::Align::End).valign(gtk::Align::End).css_classes(["status-dot"]).visible(false).can_target(false).build();
    let overlay = gtk::Overlay::builder().child(avatar).valign(gtk::Align::Center).build();
    overlay.add_overlay(&dot);
    (overlay, dot)
}

/// Colours a status dot for a status (online, away, busy, do not disturb, each a style class of `style.css`), or
/// hides it for offline and none.
pub fn show_status(dot: &gtk::Box, status: Option<&str>) {
    use gtk::prelude::*;
    const SHOWN: [&str; 4] = ["online", "away", "busy", "dnd"];
    for known in SHOWN {
        dot.remove_css_class(known);
    }
    let status = status.filter(|status| SHOWN.contains(status));
    if let Some(status) = status {
        dot.add_css_class(status);
    }
    dot.set_visible(status.is_some());
}

#[cfg(test)]
mod tests {
    use super::*;
    use glib::prelude::*;

    #[test]
    fn the_clock_follows_the_desktops_format() {
        let time = glib::DateTime::from_utc(2026, 12, 22, 14, 5, 0.0).unwrap();
        assert_eq!(time.format(clock_pattern(false)).unwrap(), "14:05");
        assert!(time.format(clock_pattern(true)).unwrap().starts_with("2:05"));
        let morning = glib::DateTime::from_utc(2026, 12, 22, 9, 5, 0.0).unwrap();
        assert_eq!(morning.format(clock_pattern(false)).unwrap(), "09:05");
        assert!(morning.format(clock_pattern(true)).unwrap().starts_with("9:05"));
    }

    #[test]
    fn hours_go_round_a_twelve_hour_clock_and_back() {
        assert_eq!(twelve_hour_of(0), (12, false));
        assert_eq!(twelve_hour_of(9), (9, false));
        assert_eq!(twelve_hour_of(12), (12, true));
        assert_eq!(twelve_hour_of(23), (11, true));
        for hour in 0..24 {
            let (shown, after_noon) = twelve_hour_of(hour);
            assert_eq!(hour_of_day(shown, after_noon), hour);
        }
    }

    #[test]
    fn a_portal_value_is_unwrapped() {
        let boxed = glib::Variant::from_variant(&glib::Variant::from_variant(&"12h".to_variant()));
        assert_eq!(portal_string(&boxed).as_deref(), Some("12h"));
    }
}
