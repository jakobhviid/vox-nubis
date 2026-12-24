//! Spell checking in the composer and in Scheduled Messages' editor (DESIGN.md, "The composer"; ARCHITECTURE.md,
//! "Spell checking"): libspelling, GNOME's spell checker, over a GtkSourceView, the text view it needs. Misspelt words
//! are underlined, and the text view's menu has the corrections, Add to Dictionary, Ignore, the languages and Check
//! Spelling, in libspelling's own words and translations. The language is libspelling's choice, which follows the
//! system's, until one is chosen in a menu; it is kept in the settings, as Check Spelling is, and both text views
//! follow them.
//!
//! Both libraries are looked up when the first composer is made (`dlopen`), not linked: the release tarball then runs
//! as before where the system lacks them (KDE Plasma without GNOME's text editor, say), with a plain text view and no
//! spell checking, and Preferences leaves its switch out. The Flatpak carries libspelling, its runtime GtkSourceView.
//! What is not a word to check (mentions, links, code, emoji shortcodes: `vox_core::composer::unchecked_spans`) is
//! under the tag libspelling skips, the one GtkSourceView's languages give their `no-spell-check` class.

use gtk::glib::translate::{from_glib, from_glib_full, from_glib_none, ToGlibPtr};
use gtk::glib::{self, gobject_ffi};
use gtk::prelude::*;
use gtk::{gio, gio::ffi as gio_ffi};
use std::ffi::{c_char, CStr, CString};
use std::sync::OnceLock;

/// The tag libspelling leaves alone (GtkSourceView's name for its languages' `no-spell-check` class).
const UNCHECKED_TAG: &str = "gtksourceview:context-classes:no-spell-check";
/// libspelling's library by its soname: 0.4 (GNOME 47 on) is `.so.2`, older releases `.so.1`, with the calls used here.
const SONAMES: [&CStr; 2] = [c"libspelling-1.so.2", c"libspelling-1.so.1"];

type Object = *mut gobject_ffi::GObject;

/// The calls used from libspelling and GtkSourceView, found in the loaded library.
struct Library {
    view: glib::Type,
    default_checker: unsafe extern "C" fn() -> Object,
    adapter_new: unsafe extern "C" fn(Object, Object) -> Object,
    set_enabled: unsafe extern "C" fn(Object, glib::ffi::gboolean),
    menu_model: unsafe extern "C" fn(Object) -> *mut gio_ffi::GMenuModel,
    language: unsafe extern "C" fn(Object) -> *const c_char,
    set_language: unsafe extern "C" fn(Object, *const c_char),
    update_corrections: unsafe extern "C" fn(Object),
    invalidate_all: unsafe extern "C" fn(Object),
}

static LIBRARY: OnceLock<Option<Library>> = OnceLock::new();

fn library() -> Option<&'static Library> {
    LIBRARY.get_or_init(load).as_ref()
}

fn load() -> Option<Library> {
    // SAFETY: the library is loaded once and never unloaded; each symbol is cast to its signature in libspelling's
    // and GtkSourceView's headers, and looked up in the library and those it loaded.
    unsafe {
        let handle = SONAMES.iter().map(|name| libc::dlopen(name.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL)).find(|handle| !handle.is_null())?;
        let symbol = |name: &CStr| {
            let found = libc::dlsym(handle, name.as_ptr());
            (!found.is_null()).then_some(found)
        };
        let source_init = symbol(c"gtk_source_init")?;
        let spelling_init = symbol(c"spelling_init");
        let view_type = symbol(c"gtk_source_view_get_type")?;
        let library = Library {
            view: glib::Type::INVALID,
            default_checker: std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn() -> Object>(symbol(c"spelling_checker_get_default")?),
            adapter_new: std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn(Object, Object) -> Object>(symbol(c"spelling_text_buffer_adapter_new")?),
            set_enabled: std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn(Object, glib::ffi::gboolean)>(symbol(c"spelling_text_buffer_adapter_set_enabled")?),
            menu_model: std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn(Object) -> *mut gio_ffi::GMenuModel>(symbol(c"spelling_text_buffer_adapter_get_menu_model")?),
            language: std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn(Object) -> *const c_char>(symbol(c"spelling_text_buffer_adapter_get_language")?),
            set_language: std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn(Object, *const c_char)>(symbol(c"spelling_text_buffer_adapter_set_language")?),
            update_corrections: std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn(Object)>(symbol(c"spelling_text_buffer_adapter_update_corrections")?),
            invalidate_all: std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn(Object)>(symbol(c"spelling_text_buffer_adapter_invalidate_all")?),
        };
        std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn()>(source_init)();
        if let Some(spelling_init) = spelling_init {
            std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn()>(spelling_init)();
        }
        let view: glib::Type = from_glib(std::mem::transmute::<*mut libc::c_void, unsafe extern "C" fn() -> glib::ffi::GType>(view_type)());
        view.is_a(gtk::TextView::static_type()).then_some(Library { view, ..library })
    }
}

/// Whether spelling can be checked here: the system has libspelling. Preferences shows Check Spelling only then.
pub fn available() -> bool {
    library().is_some()
}

/// A text view to check: a GtkSourceView where libspelling is there, set up as plain text (no colour scheme,
/// no brackets lit, Tab never indenting), else GTK's own text view.
pub fn text_view() -> gtk::TextView {
    let Some(library) = library() else { return gtk::TextView::new() };
    let view = glib::Object::with_type(library.view).downcast::<gtk::TextView>().expect("a GtkSourceView is a GtkTextView");
    view.set_property("indent-on-tab", false);
    let buffer = view.buffer();
    buffer.set_property("highlight-syntax", false);
    buffer.set_property("highlight-matching-brackets", false);
    // No colour scheme: the text view's colours stay libadwaita's, light and dark.
    if let Some(scheme) = buffer.find_property("style-scheme") {
        buffer.set_property_from_value("style-scheme", &glib::Value::from_type(scheme.value_type()));
    }
    view
}

/// A text view a message is typed in (the composer, Scheduled Messages' editor): [`text_view`], wrapping at words,
/// Tab moving on, with `margin` pixels inside its edges.
pub fn message_view(margin: i32) -> gtk::TextView {
    let view = text_view();
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_accepts_tab(false);
    view.set_top_margin(margin);
    view.set_bottom_margin(margin);
    view.set_left_margin(margin);
    view.set_right_margin(margin);
    view
}

/// libspelling on a text view made by [`text_view`], as the settings have it: on as Check Spelling is, in the
/// language last chosen in a spelling menu. What its menu changes is kept in the settings; from any text view but the
/// composer (`composer` false: Scheduled Messages' editor), the open conversation's composer follows it at once.
/// `None` without libspelling.
pub fn attach_kept(window: &std::rc::Rc<crate::window::Window>, view: &gtk::TextView, composer: bool) -> Option<Spelling> {
    let settings = window.store.settings();
    let spelling = Spelling::attach(view, settings.check_spelling, &settings.spelling_language)?;
    let weak = std::rc::Rc::downgrade(window);
    spelling.connect_changed(move |spelling, changed| {
        let Some(window) = weak.upgrade() else { return };
        let mut settings = window.store.settings();
        let before = settings.clone();
        match changed {
            "language" => settings.spelling_language = spelling.language(),
            _ => settings.check_spelling = spelling.is_enabled(),
        }
        if settings == before {
            return;
        }
        let _ = window.store.save_settings(&settings);
        if !composer {
            if let Some(open) = window.open_view() {
                open.follow_spelling(&settings);
            }
        }
    });
    view.buffer().connect_changed(mark_unchecked);
    Some(spelling)
}

/// libspelling's checker on a text view made by [`text_view`].
pub struct Spelling {
    adapter: glib::Object,
}

impl Spelling {
    /// The checker on `view`, with its menu and actions, on or off, in `language` (empty: libspelling's own choice).
    /// `None` where the view is GTK's own (no libspelling here).
    pub fn attach(view: &gtk::TextView, enabled: bool, language: &str) -> Option<Spelling> {
        let library = library()?;
        if !view.type_().is_a(library.view) {
            return None;
        }
        let buffer = view.buffer();
        if buffer.tag_table().lookup(UNCHECKED_TAG).is_none() {
            buffer.create_tag(Some(UNCHECKED_TAG), &[]);
        }
        // SAFETY: the buffer is a GtkSourceBuffer (a GtkSourceView's own); the default checker is libspelling's,
        // not owned here; the adapter comes back owned.
        let adapter: glib::Object = unsafe {
            let checker = (library.default_checker)();
            if checker.is_null() {
                return None;
            }
            let buffer_pointer: *mut gtk::ffi::GtkTextBuffer = buffer.to_glib_none().0;
            let adapter = (library.adapter_new)(buffer_pointer.cast(), checker);
            if adapter.is_null() {
                return None;
            }
            from_glib_full(adapter)
        };
        let spelling = Spelling { adapter };
        if !language.is_empty() {
            spelling.set_language(language);
        }
        spelling.set_enabled(enabled);
        // SAFETY: the adapter's menu, owned by it, which lives as long as the view holds its actions.
        let menu: gio::MenuModel = unsafe { from_glib_none((library.menu_model)(spelling.pointer())) };
        view.set_extra_menu(Some(&menu));
        if let Some(actions) = spelling.adapter.dynamic_cast_ref::<gio::ActionGroup>() {
            view.insert_action_group("spelling", Some(actions));
        }
        // A right click puts the caret on the word clicked, unless it is in the selection, so the menu's corrections
        // are that word's: GTK's text view opens its menu where the caret was, as GNOME's Text Editor does here too.
        let click = gtk::GestureClick::builder().button(gtk::gdk::BUTTON_SECONDARY).propagation_phase(gtk::PropagationPhase::Capture).build();
        let adapter = spelling.adapter.downgrade();
        click.connect_pressed(move |click, presses, x, y| {
            let (Some(view), Some(adapter)) = (click.widget().and_downcast::<gtk::TextView>(), adapter.upgrade()) else { return };
            if presses != 1 {
                return;
            }
            let (buffer_x, buffer_y) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
            let Some(clicked) = view.iter_at_location(buffer_x, buffer_y) else { return };
            let buffer = view.buffer();
            let in_selection = buffer.selection_bounds().is_some_and(|(start, end)| clicked.in_range(&start, &end) || clicked == end);
            if !in_selection {
                buffer.place_cursor(&clicked);
            }
            Spelling { adapter }.update_corrections();
        });
        view.add_controller(click);
        mark_unchecked(&buffer);
        Some(spelling)
    }

    fn pointer(&self) -> Object {
        self.adapter.to_glib_none().0
    }

    /// The menu's corrections for the word at the caret, now rather than after libspelling's pause.
    fn update_corrections(&self) {
        if let Some(library) = library() {
            // SAFETY: the adapter is libspelling's, alive while `self` is.
            unsafe { (library.update_corrections)(self.pointer()) }
        }
    }

    /// Spelling checked, or not (Preferences, and Check Spelling in the menu).
    pub fn set_enabled(&self, enabled: bool) {
        if let Some(library) = library() {
            // SAFETY: the adapter is libspelling's, alive while `self` is.
            unsafe { (library.set_enabled)(self.pointer(), enabled.into()) }
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.adapter.property("enabled")
    }

    /// On or off and in `language` (empty: as it is) as another text view's menu chose: only what differs is set.
    pub fn follow(&self, enabled: bool, language: &str) {
        if self.is_enabled() != enabled {
            self.set_enabled(enabled);
        }
        if !language.is_empty() && self.language() != language {
            self.set_language(language);
            self.check_again();
        }
    }

    /// The language checked, as libspelling names it (`en_US`).
    pub fn language(&self) -> String {
        let Some(library) = library() else { return String::new() };
        // SAFETY: a string the adapter owns, copied at once.
        unsafe {
            let language = (library.language)(self.pointer());
            if language.is_null() { String::new() } else { CStr::from_ptr(language).to_string_lossy().into_owned() }
        }
    }

    fn set_language(&self, language: &str) {
        let (Some(library), Ok(language)) = (library(), CString::new(language)) else { return };
        // SAFETY: the adapter copies the string.
        unsafe { (library.set_language)(self.pointer(), language.as_ptr()) }
    }

    /// Calls `changed` with the setting changed, `enabled` or `language`, when Check Spelling or the language is
    /// set, by the text view's menu or by [`Spelling::set_enabled`], to keep the choice. The language is followed by its
    /// action's state: libspelling 0.4.10 (Fedora 44's) tells of no change to its `language` property when the menu
    /// sets it, nor checks the text again, which this does for it (0.4.11 does both).
    pub fn connect_changed(&self, changed: impl Fn(&Spelling, &str) + 'static) {
        let changed = std::rc::Rc::new(changed);
        let on_enabled = changed.clone();
        self.adapter.connect_notify_local(Some("enabled"), move |adapter, _| on_enabled(&Spelling { adapter: adapter.clone() }, "enabled"));
        self.adapter.connect_local("action-state-changed::language", false, move |values| {
            let adapter = values.first()?.get::<glib::Object>().ok()?;
            let spelling = Spelling { adapter };
            spelling.check_again();
            changed(&spelling, "language");
            None
        });
    }

    /// Checks the whole text again.
    fn check_again(&self) {
        if let Some(library) = library() {
            // SAFETY: the adapter is libspelling's, alive while `self` is.
            unsafe { (library.invalidate_all)(self.pointer()) }
        }
    }
}

/// Puts what is not a word to check under the tag libspelling skips: after each change to a checked text view's text. Only
/// the spans that changed are tagged or untagged, as libspelling checks again wherever the tag changes; a tag moves
/// with its text, so typing elsewhere changes none.
pub fn mark_unchecked(buffer: &gtk::TextBuffer) {
    let Some(tag) = buffer.tag_table().lookup(UNCHECKED_TAG) else { return };
    let tagged = tagged_ranges(buffer, &tag);
    // The slice, so each character, an embedded widget's too, counts as the buffer counts it.
    let (start, end) = buffer.bounds();
    let wanted: Vec<std::ops::Range<i32>> = vox_core::composer::unchecked_spans(&buffer.slice(&start, &end, true)).into_iter().map(|span| span.start as i32..span.end as i32).collect();
    for range in tagged.iter().filter(|range| !wanted.contains(range)) {
        buffer.remove_tag(&tag, &buffer.iter_at_offset(range.start), &buffer.iter_at_offset(range.end));
    }
    for range in wanted.iter().filter(|range| !tagged.contains(range)) {
        buffer.apply_tag(&tag, &buffer.iter_at_offset(range.start), &buffer.iter_at_offset(range.end));
    }
}

/// Where `tag` is in the buffer now, as ranges of characters.
fn tagged_ranges(buffer: &gtk::TextBuffer, tag: &gtk::TextTag) -> Vec<std::ops::Range<i32>> {
    let mut ranges = Vec::new();
    let mut iter = buffer.start_iter();
    if !iter.has_tag(tag) && !iter.forward_to_tag_toggle(Some(tag)) {
        return ranges;
    }
    while iter.has_tag(tag) {
        let start = iter.offset();
        iter.forward_to_tag_toggle(Some(tag));
        ranges.push(start..iter.offset());
        if !iter.forward_to_tag_toggle(Some(tag)) {
            break;
        }
    }
    ranges
}
