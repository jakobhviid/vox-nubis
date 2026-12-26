//! Small helpers the pages share: textures from bytes, times as people read them, file sizes.

use gtk::{gdk, glib};
use vox_core::i18n::{fill, tr};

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
    // Translators: a date, as GLib formats one with strftime's codes: %e the day of the month, %B the month's name,
    // %Y the year. Keep the codes; reorder them and add the language's own marks (Danish: %-d. %B %Y). The month's
    // name comes from the system.
    let date = time.format(tr("%e %B %Y")).map(|text| text.trim().to_string()).unwrap_or_default();
    // Translators: a date with its time of day: "24 December 2026, 14:00".
    fill(tr("{date}, {clock}"), &[("date", &date), ("clock", &clock_of(&time))])
}

/// How a scheduled message is confirmed, in the core's words ("Scheduled for today at 11:00", "Scheduled for
/// tomorrow at 9:00", else the date and time), in the system's time zone and the desktop's clock format.
pub fn scheduled_for(at: i64) -> String {
    vox_core::send_later::scheduled_for(at, vox_core::now_seconds(), local_offset, &clock(at), &date_and_time(at))
}

/// 9:00 (`vox_core::send_later::MORNING`) on a day to come, `days` from today in the system's time zone, in seconds
/// since the epoch: Send Later's and Remind Me's Tomorrow at 9:00, and where Send Later's custom time starts.
pub fn morning_in(days: i32) -> i64 {
    vox_core::send_later::morning_in(days, vox_core::now_seconds(), local_offset)
}

/// Remind Me's Next Week: next Monday at 9:00 in the system's time zone (`vox_core::send_later`).
pub fn next_monday_morning() -> i64 {
    vox_core::send_later::next_monday_morning(vox_core::now_seconds(), local_offset)
}

/// The system's offset from UTC at `at`, in seconds, as `vox_core::send_later` asks for it.
fn local_offset(at: i64) -> i64 {
    glib::DateTime::from_unix_local(at).map(|time| time.utc_offset().as_seconds()).unwrap_or(0)
}

/// When someone is back, from the time their status message clears: "Back at 14:00" today, "Back tomorrow at 9:00",
/// "Back on Tuesday at 9:00" this week, "Back on 24 December" later.
pub fn back_at(timestamp: i64) -> String {
    let (Ok(time), Ok(now)) = (glib::DateTime::from_unix_local(timestamp), glib::DateTime::now_local()) else { return String::new() };
    if time.ymd() == now.ymd() {
        // Translators: when someone is back, under their status: {clock} is a time of day today (14:00).
        return fill(tr("Back at {clock}"), &[("clock", &clock_of(&time))]);
    }
    if now.add_days(1).is_ok_and(|tomorrow| tomorrow.ymd() == time.ymd()) {
        return fill(tr("Back tomorrow at {clock}"), &[("clock", &clock_of(&time))]);
    }
    if time.difference(&now).as_seconds() < 6 * 24 * 3600 {
        // Translators: when someone is back, under their status: {weekday} is a day of this week, its name from the
        // system (Tuesday).
        return fill(tr("Back on {weekday} at {clock}"), &[("weekday", &time.format("%A").map(|text| text.to_string()).unwrap_or_default()), ("clock", &clock_of(&time))]);
    }
    // Translators: a day and month, as GLib formats them with strftime's codes: %e the day of the month, %B the month's
    // name, from the system. Keep the codes; reorder them and add the language's own marks (Danish: %-d. %B).
    let date = time.format(tr("%e %B")).map(|text| text.trim().to_string()).unwrap_or_default();
    // Translators: when someone is back, under their status: {date} is a day and month (24 December).
    fill(tr("Back on {date}"), &[("date", &date)])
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
    /// The desktop's clock format (`follow_clock_format`): whether times are 12-hour.
    static TWELVE_HOUR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// What tells of the clock format's changes, kept for the app's lifetime.
    static CLOCK_SOURCE: std::cell::RefCell<Option<glib::Object>> = const { std::cell::RefCell::new(None) };
}

/// Whether the session is KDE Plasma's, as `XDG_CURRENT_DESKTOP` says (a Flatpak is given it too).
pub fn on_plasma() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|desktops| desktops.split(':').any(|desktop| desktop.eq_ignore_ascii_case("KDE")))
}

/// Whether the time locale (`LC_TIME`) writes the time of day with a 12-hour clock: whether 13:00 in its own format
/// (`%X`) says 1 rather than 13. Plasma's Region & Language sets the session's `LC_TIME`, and Plasma's clock and KDE's
/// apps follow it.
fn locale_twelve_hour() -> bool {
    glib::DateTime::from_utc(2026, 1, 1, 13, 0, 0.0).ok().and_then(|time| time.format("%X").ok()).is_some_and(|text| says_one_for_thirteen(&text))
}

/// Whether a time of day written for 13:00 says 1 rather than 13.
fn says_one_for_thirteen(text: &str) -> bool {
    !text.contains("13")
}

/// Whether the C library writes times in the locale the environment names (`LC_ALL`, `LC_TIME` or `LANG`): false where
/// that locale's data is missing, as in a Flatpak whose runtime lacks the language, and times would come out in C's
/// 24-hour format whatever the region.
fn time_locale_in_effect() -> bool {
    // SAFETY: setlocale with a null locale only reads the current one; GTK set it as it started.
    let current = unsafe { libc::setlocale(libc::LC_TIME, std::ptr::null()) };
    let current = if current.is_null() { String::new() } else { unsafe { std::ffi::CStr::from_ptr(current) }.to_string_lossy().into_owned() };
    let named = ["LC_ALL", "LC_TIME", "LANG"].iter().find_map(|name| std::env::var(name).ok().filter(|value| !value.is_empty())).unwrap_or_default();
    let plain = |locale: &str| locale.is_empty() || locale == "C" || locale == "POSIX" || locale.starts_with("C.");
    plain(&named) || !plain(&current)
}

/// Plasma's layout file, where each of its widgets keeps its settings (`plasmashell` writes it).
fn plasma_layout_file() -> std::path::PathBuf {
    glib::user_config_dir().join("plasma-org.kde.plasma.desktop-appletsrc")
}

/// The 12 or 24-hour choice of Plasma's digital clocks, from the layout file's text: each clock's `use24hFormat`
/// (Appearance, "Use 24-hour clock"), 0 for 12 hours, 2 for 24, 1 (its default) to follow the region. Some when the
/// clocks that choose agree (true for 12 hours); None when none chooses, or they differ.
fn plasma_clock_choice(layout: &str) -> Option<bool> {
    const CLOCK: &str = "org.kde.plasma.digitalclock";
    let mut clocks = Vec::new();
    let mut choices = Vec::new();
    let mut group = String::new();
    for line in layout.lines().map(str::trim) {
        if line.starts_with('[') && line.ends_with(']') {
            group = line.to_owned();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else { continue };
        // A key may carry a KConfig mark, `use24hFormat[$i]`.
        let key = key.split('[').next().unwrap_or_default().trim();
        if key == "plugin" && value.trim() == CLOCK {
            clocks.push(group.clone());
        } else if key == "use24hFormat" {
            choices.push((group.clone(), value.trim().to_owned()));
        }
    }
    let mut chosen = None;
    for (group, value) in choices {
        let Some(clock) = group.strip_suffix("[Configuration][Appearance]") else { continue };
        if !clocks.iter().any(|known| known == clock) {
            continue;
        }
        let twelve = match value.as_str() {
            "0" => true,
            "2" => false,
            _ => continue,
        };
        if chosen.is_some_and(|earlier| earlier != twelve) {
            return None;
        }
        chosen = Some(twelve);
    }
    chosen
}

/// Whether times are 12-hour on Plasma: as its clock in the panel shows them, which follows the region unless the
/// clock's own settings choose (`plasma_clock_choice`).
fn plasma_twelve_hour() -> bool {
    std::fs::read_to_string(plasma_layout_file()).ok().and_then(|layout| plasma_clock_choice(&layout)).unwrap_or_else(locale_twelve_hour)
}

/// Follows the desktop's clock format (12 or 24 hours) for every time the app shows, calling `changed` when it
/// changes so what shows times draws them again. On KDE Plasma, as its clock in the panel shows times
/// (`plasma_twelve_hour`): the clock's own choice where it makes one, followed as Plasma saves it, else the time
/// locale's (`locale_twelve_hour`; a new login takes a change of region). Plasma sets no `clock-format`, and
/// GSettings' default for it is 12-hour only where gsettings-desktop-schemas translates it so (American English, not
/// Canadian or Indian). A Flatpak cannot read the clock's file, so it follows the region alone there, and the portal
/// where the sandbox lacks the region's locale. Elsewhere, in a Flatpak, the setting is read through the Settings
/// portal, as the sandbox's own GSettings are the app's, not the desktop's; outside one, GNOME's `clock-format` from
/// GSettings, where the portal may not run. GTK and libadwaita do not expose it. Without either, times stay 24-hour.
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
    if on_plasma() && (!vox_linux::autostart::sandboxed() || time_locale_in_effect()) {
        let format = || if plasma_twelve_hour() { "12h" } else { "24h" };
        take(format());
        let Ok(monitor) = gio::File::for_path(plasma_layout_file()).monitor_file(gio::FileMonitorFlags::WATCH_MOVES, gio::Cancellable::NONE) else { return };
        monitor.connect_changed(move |_, _, _, event| {
            if matches!(event, gio::FileMonitorEvent::ChangesDoneHint | gio::FileMonitorEvent::Created | gio::FileMonitorEvent::MovedIn | gio::FileMonitorEvent::Renamed) {
                take(format());
            }
        });
        CLOCK_SOURCE.with(|source| *source.borrow_mut() = Some(monitor.upcast()));
        return;
    }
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
        // Translators: a day's heading in a conversation's messages.
        return tr("Today").into();
    }
    if let Ok(yesterday) = now.add_days(-1) {
        if time.ymd() == yesterday.ymd() {
            return tr("Yesterday").into();
        }
    }
    // Translators: a day's heading in a conversation's messages, as GLib formats one with strftime's codes: %A the
    // day of the week, %e the day of the month, %B the month's name, %Y the year. Keep the codes; reorder them and
    // add the language's own marks (Danish: %A den %-d. %B %Y).
    time.format(tr("%A, %e %B %Y")).map(|text| text.trim().to_string()).unwrap_or_default()
}

pub fn day_key(timestamp: i64) -> (i32, i32, i32) {
    glib::DateTime::from_unix_local(timestamp).map(|time| time.ymd()).unwrap_or((0, 0, 0))
}

/// A file's name as it was saved at `path` (the chooser's name, perhaps not the one offered), else `offered`.
pub fn saved_name(path: &std::path::Path, offered: &str) -> String {
    path.file_name().map_or_else(|| offered.to_string(), |name| name.to_string_lossy().into_owned())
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
    let dot = status_dot();
    let overlay = gtk::Overlay::builder().child(avatar).valign(gtk::Align::Center).build();
    overlay.add_overlay(&dot);
    (overlay, dot)
}

/// A status dot, hidden until [`show_dot`] colours it: put over an avatar's lower end.
/// An account's label as a small tinted pill (`vox_core::accounts::LabelColour`), hidden until
/// [`show_account_pill`] gives it a colour.
pub fn account_pill() -> gtk::Label {
    gtk::Label::builder().css_classes(["account-pill", "caption"]).valign(gtk::Align::Center).visible(false).build()
}

/// Shows an account's label in its pill, tinted with its colour, or hides the pill (`None`: no colour, or no label).
pub fn show_account_pill(pill: &gtk::Label, label: Option<(&str, vox_core::accounts::LabelColour)>) {
    use gtk::prelude::*;
    let Some((text, colour)) = label else {
        pill.set_visible(false);
        return;
    };
    pill.set_label(text);
    let mut classes = vec!["account-pill", "caption", colour.key()];
    classes.dedup();
    pill.set_css_classes(&classes);
    pill.set_visible(true);
}

pub fn status_dot() -> gtk::Box {
    gtk::Box::builder().halign(gtk::Align::End).valign(gtk::Align::End).css_classes(["status-dot"]).visible(false).can_target(false).build()
}

/// Colours someone else's status dot for their status, Talk's word for it (`vox_core::statuses::dot`), or hides it
/// for offline, invisible and none.
pub fn show_status(dot: &gtk::Box, status: Option<&str>) {
    show_dot(dot, vox_core::statuses::dot(status));
}

/// Shows a conversation's unread capsule (`vox_core::sidebar::Capsule`), or hides it while nothing is unread: its
/// text, the accent while it alerts, and the count in words for a screen reader and the tooltip.
pub fn show_capsule(badge: &gtk::Label, capsule: Option<&vox_core::sidebar::Capsule>, unread: u32, mentioned: bool) {
    use gtk::prelude::*;
    badge.set_visible(capsule.is_some());
    let Some(capsule) = capsule else { return };
    badge.set_label(&capsule.text);
    if capsule.accent {
        badge.add_css_class("alerting");
    } else {
        badge.remove_css_class("alerting");
    }
    let words = vox_core::conversations::unread_words(unread, mentioned);
    badge.update_property(&[gtk::accessible::Property::Label(&words)]);
    badge.set_tooltip_text(Some(&words));
}

/// Colours a status dot by the core's colour role (a style class of `style.css`), or hides it.
pub fn show_dot(dot: &gtk::Box, colour: Option<vox_core::statuses::Colour>) {
    use gtk::prelude::*;
    for known in vox_core::statuses::Colour::ALL {
        dot.remove_css_class(known.key());
    }
    if let Some(colour) = colour {
        dot.add_css_class(colour.key());
    }
    dot.set_visible(colour.is_some());
}

/// Whether desktop notifications go through GLib's freedesktop.org backend (`org.freedesktop.Notifications`), as GLib
/// chooses it: outside a sandbox where no `org.gtk.Notifications` server runs, which is KDE Plasma and every desktop
/// but GNOME. Asked once, as GLib asks once.
fn freedesktop_notifications() -> bool {
    use gtk::gio;
    use gtk::prelude::*;
    thread_local! {
        static FREEDESKTOP: std::cell::OnceCell<bool> = const { std::cell::OnceCell::new() };
    }
    FREEDESKTOP.with(|freedesktop| {
        *freedesktop.get_or_init(|| {
            if let Ok(backend) = std::env::var("GNOTIFICATION_BACKEND") {
                return backend == "freedesktop";
            }
            if vox_linux::autostart::sandboxed() || std::env::var("GIO_USE_PORTALS").is_ok_and(|value| value == "1") {
                return false;
            }
            let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE) else { return false };
            let arguments = ("org.gtk.Notifications",).to_variant();
            let owned = bus.call_sync(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", "org.freedesktop.DBus", "NameHasOwner", Some(&arguments), Some(glib::VariantTy::new("(b)").expect("a valid type")), gio::DBusCallFlags::NONE, 1000, gio::Cancellable::NONE);
            owned.ok().and_then(|answer| answer.child_value(0).get::<bool>()).is_some_and(|owned| !owned)
        })
    })
}

/// A picture for a desktop notification, `key` naming it (a conversation's token and picture version). GNOME's server
/// and the portal take the image itself; GLib's freedesktop.org backend passes on only a file or an icon name and
/// drops an image in memory, so there it is written to the cache folder and given as that file, which Plasma shows
/// beside the app's own icon and name.
pub fn notification_icon(texture: &gdk::Texture, key: &str) -> gtk::gio::Icon {
    use gtk::gio;
    use gtk::prelude::*;
    let bytes = texture.save_to_png_bytes();
    if freedesktop_notifications() {
        let name: String = key.chars().map(|character| if character.is_ascii_alphanumeric() || character == '-' { character } else { '_' }).collect();
        let folder = glib::user_cache_dir().join("vox-nubis").join("notifications");
        let path = folder.join(format!("{name}.png"));
        let written = path.is_file() || (std::fs::create_dir_all(&folder).is_ok() && std::fs::write(&path, &bytes).is_ok());
        if written {
            return gio::FileIcon::new(&gio::File::for_path(&path)).upcast();
        }
    }
    gio::BytesIcon::new(&bytes).upcast()
}

/// Whether the focus in `window` is in a text field: a window's one-key shortcuts leave the letters to it.
pub fn text_has_focus(window: &impl glib::prelude::IsA<gtk::Window>) -> bool {
    use gtk::prelude::*;
    GtkWindowExt::focus(window.as_ref()).is_some_and(|focus| focus.is::<gtk::Text>() || focus.is::<gtk::TextView>())
}

/// How long after the last key press someone counts as typing.
const TYPING_PAUSE: std::time::Duration = std::time::Duration::from_secs(3);

thread_local! {
    /// When someone last typed in one of the app's windows ([`track_keys`]).
    static LAST_KEY: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

fn note_typing() {
    LAST_KEY.with(|last| last.set(Some(std::time::Instant::now())));
}

/// Notes each key pressed in `window`, before anything in it takes the key, and each change to the text field that
/// has its focus, for [`typing_now`]. Letters typed through an input method (GNOME's, on Wayland) reach a field as
/// text it is given, not as key presses, so the field's changes count too.
pub fn track_keys(window: &impl glib::prelude::IsA<gtk::Window>) {
    use gtk::prelude::*;
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed(|_, _, _, _| {
        note_typing();
        glib::Propagation::Proceed
    });
    window.as_ref().add_controller(keys);
    let watched: std::cell::RefCell<Option<(glib::WeakRef<glib::Object>, glib::SignalHandlerId)>> = Default::default();
    window.as_ref().connect_notify_local(Some("focus-widget"), move |window, _| {
        if let Some((object, handler)) = watched.borrow_mut().take() {
            if let Some(object) = object.upgrade() {
                object.disconnect(handler);
            }
        }
        let Some(focus) = GtkWindowExt::focus(window) else { return };
        let watch = if let Some(text) = focus.downcast_ref::<gtk::Text>() {
            Some((text.clone().upcast::<glib::Object>(), text.connect_changed(|_| note_typing())))
        } else if let Some(view) = focus.downcast_ref::<gtk::TextView>() {
            let buffer = view.buffer();
            Some((buffer.clone().upcast::<glib::Object>(), buffer.connect_changed(|_| note_typing())))
        } else {
            None
        };
        *watched.borrow_mut() = watch.map(|(object, handler)| (object.downgrade(), handler));
    });
}

/// Whether someone is typing in a text field of `window`: it has the focus, and they typed in the last few seconds.
/// What comes up then (a call that rings) waits for a pause, so it does not take a Return meant for the field.
pub fn typing_now(window: &impl glib::prelude::IsA<gtk::Window>) -> bool {
    text_has_focus(window) && LAST_KEY.with(|last| last.get()).is_some_and(|at| at.elapsed() < TYPING_PAUSE)
}

/// Escape in a search field goes back where its page was pushed onto a navigation view (the details panel's Add
/// People, New Conversation's Join Open Conversation), as Escape does elsewhere on such a page, and otherwise closes
/// the dialog it is in, as it does anywhere else in it: GTK's search field takes Escape for itself (`stop-search`), so
/// without this nothing happens.
pub fn back_or_close_on_escape(entry: &gtk::SearchEntry) {
    use adw::prelude::*;
    entry.connect_stop_search(|entry| {
        if let Some(navigation) = entry.ancestor(adw::NavigationView::static_type()).and_downcast::<adw::NavigationView>() {
            let on_top = navigation.visible_page().is_some_and(|page| entry.is_ancestor(&page));
            if on_top && navigation.pop() {
                return;
            }
        }
        if let Some(dialog) = entry.ancestor(adw::Dialog::static_type()).and_downcast::<adw::Dialog>() {
            dialog.close();
        }
    });
}

/// The highlight of a picker's list below its search (docs/palette.md, rule 7): the row Enter takes, drawn as the
/// selection while the focus stays in the search. `row` none takes it away, Enter then being the dialog's own button.
/// The row is scrolled into view and said to a screen reader, whose focus stays in the search.
pub fn highlight(list: &gtk::ListBox, row: Option<&gtk::ListBoxRow>, said_by: &impl glib::prelude::IsA<gtk::Widget>) {
    use adw::prelude::*;
    list.select_row(row);
    let Some(row) = row else { return };
    if let Some(name) = row.downcast_ref::<adw::PreferencesRow>().map(|row| row.title()) {
        said_by.as_ref().announce(&name, gtk::AccessibleAnnouncementPriority::Medium);
    }
    let Some(scrolled) = row.ancestor(gtk::ScrolledWindow::static_type()).and_downcast::<gtk::ScrolledWindow>() else { return };
    let content = match scrolled.child() {
        Some(child) => child.downcast_ref::<gtk::Viewport>().and_then(|viewport| viewport.child()).unwrap_or(child),
        None => return,
    };
    let Some(bounds) = row.compute_bounds(&content) else { return };
    let adjustment = scrolled.vadjustment();
    let (top, bottom) = (bounds.y() as f64, (bounds.y() + bounds.height()) as f64);
    if top < adjustment.value() {
        adjustment.set_value(top);
    } else if bottom > adjustment.value() + adjustment.page_size() {
        adjustment.set_value(bottom - adjustment.page_size());
    }
}

/// Moves a picker's highlight by `by` rows (Up and Down in its search). Up from the first row takes the highlight
/// away where `may_leave` (nothing typed: Enter is the dialog's button again); otherwise the highlight stays at the
/// ends. Says whether the key was used.
pub fn move_highlight(list: &gtk::ListBox, by: i32, may_leave: bool, said_by: &impl glib::prelude::IsA<gtk::Widget>) -> bool {
    use gtk::prelude::*;
    let Some(first) = list.row_at_index(0).filter(|row| row.is_visible() && list.is_visible()) else { return false };
    let next = match list.selected_row() {
        None if by > 0 => Some(first),
        None => return false,
        Some(row) if row.index() == 0 && by < 0 => {
            if may_leave {
                list.unselect_all();
            }
            return true;
        }
        Some(row) => list.row_at_index((row.index() + by).max(0)).or(Some(row)),
    };
    highlight(list, next.as_ref(), said_by);
    true
}

/// Gives a field of a dialog just opened the keyboard's focus, and again once the dialog shows: taken before the
/// dialog's accessible is there (a dialog opened from a menu), the focus is not told to a screen reader, which then
/// says nothing of the dialog. GTK tells accessibility of a state change once per turn of its loop, so the focus is
/// let go of and taken again a moment apart, or nothing changed.
pub fn focus_once_shown(widget: &impl glib::prelude::IsA<gtk::Widget>) {
    use gtk::prelude::*;
    let widget = widget.as_ref().clone();
    widget.grab_focus();
    let weak = widget.downgrade();
    glib::timeout_add_local_once(std::time::Duration::from_millis(300), move || {
        let Some(widget) = weak.upgrade() else { return };
        let Some(root) = widget.root() else { return };
        if !root.focus().is_some_and(|focus| focus == widget || focus.is_ancestor(&widget)) {
            return;
        }
        root.set_focus(None::<&gtk::Widget>);
        let weak = widget.downgrade();
        glib::timeout_add_local_once(std::time::Duration::from_millis(50), move || {
            if let Some(widget) = weak.upgrade() {
                widget.grab_focus();
            }
        });
    });
}

/// Lets the next window shown or raised take the focus with `token`, an activation token from the click that asked for
/// it (the top bar icon's menu, through StatusNotifierItem's `ProvideXdgActivationToken`): on Wayland a window takes
/// the focus only with one, and GNOME otherwise shows "'…' is ready" instead. The token goes where GTK keeps a D-Bus
/// activation's (`gdk_wayland_display_set_startup_notification_id`, as GtkApplication does), so the next `present`
/// uses it, whether its window is shown already or not; a window's own `set_startup_id` comes after `present` has
/// asked the compositor for a token of its own. Looked up at run time: it is GDK Wayland's, deprecated since 4.10
/// though still there. Elsewhere (X11) nothing happens.
pub fn focus_next_with(token: &str) {
    use glib::prelude::ObjectExt;
    use glib::translate::ToGlibPtr;
    type SetId = unsafe extern "C" fn(*mut gdk::ffi::GdkDisplay, *const libc::c_char);
    let Some(display) = gdk::Display::default() else { return };
    if display.type_().name() != "GdkWaylandDisplay" {
        return;
    }
    let Ok(token) = std::ffi::CString::new(token) else { return };
    // SAFETY: looked up by name in the libraries already loaded, with GDK's signature; the display is a Wayland one,
    // and GDK copies the string.
    unsafe {
        let set = libc::dlsym(libc::RTLD_DEFAULT, c"gdk_wayland_display_set_startup_notification_id".as_ptr());
        if set.is_null() {
            return;
        }
        let set = std::mem::transmute::<*mut libc::c_void, SetId>(set);
        set(display.to_glib_none().0, token.as_ptr());
    }
}

/// Asks whether a screen reader runs, and answers on the main loop: AT-SPI's `ScreenReaderEnabled` on the session
/// bus (`org.a11y.Bus`), which GNOME sets with its screen reader switch (Orca started from GNOME's settings or Super+Alt+S).
/// No answer within a second, or no accessibility bus, reads as none.
pub fn ask_screen_reader(answer: impl FnOnce(bool) + 'static) {
    use gtk::gio;
    use gtk::prelude::*;
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else {
        answer(false);
        return;
    };
    bus.call(
        Some("org.a11y.Bus"),
        "/org/a11y/bus",
        "org.freedesktop.DBus.Properties",
        "Get",
        Some(&("org.a11y.Status", "ScreenReaderEnabled").to_variant()),
        Some(glib::VariantTy::new("(v)").expect("a valid type")),
        gio::DBusCallFlags::NO_AUTO_START,
        1_000,
        None::<&gio::Cancellable>,
        move |result| {
            let on = result.ok().and_then(|reply| reply.child_value(0).as_variant()).and_then(|value| value.get::<bool>()).unwrap_or(false);
            answer(on);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use glib::prelude::*;

    #[test]
    fn a_saved_file_is_named_as_it_was_saved() {
        assert_eq!(saved_name(std::path::Path::new("/home/me/Documents/minutes renamed.txt"), "kde-note.txt"), "minutes renamed.txt");
        assert_eq!(saved_name(std::path::Path::new("/run/user/1000/doc/a1b2c3/photo.jpg"), "IMG_0001.jpg"), "photo.jpg", "a portal's path");
        assert_eq!(saved_name(std::path::Path::new("/"), "kde-note.txt"), "kde-note.txt");
    }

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
    fn a_locale_that_writes_1_pm_for_13_00_has_a_12_hour_clock() {
        // %X for 13:00 in glibc's en_DK, ja_JP, nb_NO, en_CA and hi_IN.
        assert!(!says_one_for_thirteen("13:00:00"));
        assert!(!says_one_for_thirteen("13時00分00秒"));
        assert!(!says_one_for_thirteen("kl. 13.00 +0000"));
        assert!(says_one_for_thirteen("01:00:00 PM"));
        assert!(says_one_for_thirteen("01:00:00 अपराह्न UTC"));
    }

    #[test]
    fn plasmas_clocks_choice_is_read_from_its_layout() {
        let layout = |choice: &str| {
            format!(
                "[Containments][2][Applets][23]\nimmutability=1\nplugin=org.kde.plasma.digitalclock\n\n\
                 [Containments][2][Applets][23][Configuration][Appearance]\n{choice}\n\n\
                 [Containments][2][Applets][5]\nplugin=org.kde.plasma.systemtray\n\n\
                 [Containments][2][Applets][5][Configuration][Appearance]\nuse24hFormat=0\n"
            )
        };
        assert_eq!(plasma_clock_choice(&layout("use24hFormat=2")), Some(false), "24 hours");
        assert_eq!(plasma_clock_choice(&layout("use24hFormat=0")), Some(true), "12 hours");
        assert_eq!(plasma_clock_choice(&layout("use24hFormat[$i]=2")), Some(false), "a locked choice");
        assert_eq!(plasma_clock_choice(&layout("use24hFormat=1")), None, "the region's");
        assert_eq!(plasma_clock_choice(&layout("showDate=false")), None, "no choice, the region's");
        let two = format!("{}\n[Containments][9][Applets][40]\nplugin=org.kde.plasma.digitalclock\n[Containments][9][Applets][40][Configuration][Appearance]\nuse24hFormat=0\n", layout("use24hFormat=2"));
        assert_eq!(plasma_clock_choice(&two), None, "two clocks that differ");
        assert_eq!(plasma_clock_choice(""), None);
    }

    #[test]
    fn a_portal_value_is_unwrapped() {
        let boxed = glib::Variant::from_variant(&glib::Variant::from_variant(&"12h".to_variant()));
        assert_eq!(portal_string(&boxed).as_deref(), Some("12h"));
    }
}
