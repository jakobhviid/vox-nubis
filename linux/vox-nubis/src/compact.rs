//! The call window's Compact View (DESIGN.md, "Compact View"): the call kept in reach in a small window while its
//! person works in another. GNOME lets no app keep a window on top or place it, and Mutter has no picture-in-picture
//! protocol, so it is the call's own window made small: one tile from the core's stage choice
//! (`call_layout::LayoutState::mini_stage`), its header hidden so the whole window drags, `.osd` controls over the
//! tile's foot while the pointer is over it (or the keyboard is in them), and one's own state always shown at its top:
//! muted, raised hands, recording, and a line for sharing, reconnecting and the end (`vox_core::mini_call`). While
//! one's own screen is shared, a small preview of it sits in the upper right corner (`mini_call::own_share_size`).
//!
//! These are its widgets; the call window wires them to the call (`call_window`).

use adw::prelude::*;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use vox_core::i18n::tr;
use vox_core::mini_call::{self, Badges, Line};

/// The Compact View's window at first: 16:9, large enough for a face and the controls.
pub const WIDTH: i32 = 384;
pub const HEIGHT: i32 = 216;

/// The Compact View's own widgets, over the call window's stage.
pub struct CompactView {
    /// One's own state at the top start: the badges and the line, each an `.osd` pill.
    pub top: gtk::Box,
    muted: gtk::Box,
    hands: gtk::Box,
    hands_label: gtk::Label,
    recording: gtk::Box,
    line: gtk::Label,
    /// The call's chat has unread messages: a pill with their count, whose click opens the chat.
    pub unread: gtk::Button,
    unread_label: gtk::Label,
    /// The controls at the foot, shown while the pointer is over the window or the keyboard is in them.
    pub revealer: gtk::Revealer,
    pub mute: gtk::ToggleButton,
    pub camera: gtk::ToggleButton,
    pub hand: gtk::ToggleButton,
    pub stop: gtk::Button,
    pub back: gtk::Button,
    pub leave: gtk::Button,
    hide_after: RefCell<Option<glib::SourceId>>,
    /// The keyboard is in the controls: they stay.
    focus_inside: Cell<bool>,
    /// One's own share as the others see it, in the upper right corner while sharing.
    pub own_share: gtk::Overlay,
    own_share_picture: gtk::Picture,
    /// The preview's size for the share's shape: the stage places it (`own_share_place`), as a picture asks for its
    /// texture's own size.
    own_share_aspect: Cell<f64>,
    /// The Compact View shows: the share's thread hands over pictures for the preview only then.
    pub preview_wanted: Arc<AtomicBool>,
}

fn pill(child: &impl IsA<gtk::Widget>, class: &str) -> gtk::Box {
    let pill = gtk::Box::builder().spacing(4).css_classes(["osd", "call-compact-pill", class]).visible(false).build();
    pill.append(child);
    pill
}

fn round(icon: &str, tooltip: &str) -> gtk::Button {
    gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).css_classes(["circular", "flat"]).build()
}

fn toggle(icon: &str) -> gtk::ToggleButton {
    gtk::ToggleButton::builder().icon_name(icon).css_classes(["circular", "flat"]).build()
}

impl CompactView {
    pub fn new() -> Rc<Self> {
        let muted_icon = gtk::Image::from_icon_name("vox-microphone-off-symbolic");
        let muted = pill(&muted_icon, "call-compact-muted");
        muted.set_tooltip_text(Some(mini_call::muted_label()));
        muted.update_property(&[gtk::accessible::Property::Label(mini_call::muted_label())]);
        let hands_label = gtk::Label::builder().css_classes(["numeric"]).build();
        let hands = pill(&gtk::Image::from_icon_name("vox-raise-hand-symbolic"), "call-compact-hands");
        hands.append(&hands_label);
        let recording = pill(&gtk::Image::from_icon_name("media-record-symbolic"), "call-compact-recording");
        // Translators: the badge on a call's Compact View while the call is recorded.
        recording.set_tooltip_text(Some(tr("Recording")));
        let line = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).css_classes(["osd", "call-compact-pill", "call-compact-line"]).visible(false).build();
        let unread_label = gtk::Label::builder().css_classes(["numeric"]).build();
        let unread_content = gtk::Box::builder().spacing(4).build();
        unread_content.append(&gtk::Image::from_icon_name("mail-unread-symbolic"));
        unread_content.append(&unread_label);
        let unread = gtk::Button::builder().child(&unread_content).css_classes(["osd", "call-compact-pill", "call-compact-unread"]).visible(false).build();
        let top = gtk::Box::builder().spacing(6).halign(gtk::Align::Start).valign(gtk::Align::Start).margin_start(8).margin_top(8).margin_end(8).visible(false).build();
        for part in [muted.upcast_ref::<gtk::Widget>(), hands.upcast_ref(), recording.upcast_ref(), unread.upcast_ref(), line.upcast_ref()] {
            top.append(part);
        }
        let mute = toggle("audio-input-microphone-symbolic");
        let camera = toggle("camera-video-symbolic");
        let hand = toggle("vox-raise-hand-symbolic");
        // Translators: the button of a call's Compact View that stops sharing one's screen.
        let stop = gtk::Button::builder().label(tr("Stop")).tooltip_text(tr("Stop Sharing")).css_classes(["pill", "destructive-action", "call-compact-stop"]).visible(false).build();
        // Translators: the button of a call's Compact View that brings back the call window's full size and controls.
        let back = round("view-fullscreen-symbolic", tr("Back to Full View"));
        let leave = gtk::Button::builder().icon_name("call-stop-symbolic").tooltip_text(tr("Leave Call")).css_classes(["circular", "destructive-action"]).build();
        let controls = gtk::Box::builder().spacing(4).css_classes(["osd", "toolbar", "call-compact-controls"]).build();
        for control in [mute.upcast_ref::<gtk::Widget>(), camera.upcast_ref(), hand.upcast_ref(), stop.upcast_ref(), back.upcast_ref(), leave.upcast_ref()] {
            controls.append(control);
        }
        let revealer = gtk::Revealer::builder()
            .child(&controls)
            .transition_type(gtk::RevealerTransitionType::Crossfade)
            .halign(gtk::Align::Center)
            .valign(gtk::Align::End)
            .margin_bottom(8)
            .visible(false)
            .build();
        let own_share_picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).build();
        own_share_picture.set_accessible_role(gtk::AccessibleRole::Img);
        own_share_picture.update_property(&[gtk::accessible::Property::Label(mini_call::own_share_label())]);
        let own_share = gtk::Overlay::builder()
            .child(&own_share_picture)
            .overflow(gtk::Overflow::Hidden)
            .css_classes(["call-compact-own-share"])
            .tooltip_text(mini_call::own_share_label())
            .visible(false)
            .build();
        let view = Rc::new(CompactView {
            top,
            muted,
            hands,
            hands_label,
            recording,
            line,
            unread,
            unread_label,
            revealer,
            mute,
            camera,
            hand,
            stop,
            back,
            leave,
            hide_after: RefCell::new(None),
            focus_inside: Cell::new(false),
            own_share,
            own_share_picture,
            own_share_aspect: Cell::new(16.0 / 9.0),
            preview_wanted: Arc::new(AtomicBool::new(false)),
        });
        // While the keyboard is in the controls they stay; they hide again a while after it leaves.
        let focus = gtk::EventControllerFocus::new();
        focus.connect_enter(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.focus_inside.set(true);
                view.show_controls();
            }
        ));
        focus.connect_leave(glib::clone!(
            #[weak]
            view,
            move |_| {
                view.focus_inside.set(false);
                view.hide_later();
            }
        ));
        controls.add_controller(focus);
        view
    }

    /// Shown or not, with the call window's Compact View.
    pub fn set_shown(&self, shown: bool) {
        self.top.set_visible(shown);
        self.revealer.set_visible(shown);
        self.preview_wanted.store(shown, Ordering::Relaxed);
        if !shown {
            self.reveal(false);
            self.show_own_share(None);
        }
    }

    /// One's own share's latest picture, `aspect` its width over its height; `None` hides the preview (the share
    /// ended, or the Compact View went).
    pub fn show_own_share(&self, picture: Option<(&gtk::gdk::Texture, f64)>) {
        let Some((texture, aspect)) = picture.filter(|_| self.preview_wanted.load(Ordering::Relaxed)) else {
            self.own_share.set_visible(false);
            self.own_share_picture.set_paintable(None::<&gtk::gdk::Paintable>);
            return;
        };
        if (self.own_share_aspect.replace(aspect) - aspect).abs() > 0.01 {
            self.own_share.queue_resize();
        }
        self.own_share_picture.set_paintable(Some(texture));
        self.own_share.set_visible(true);
    }

    /// Where the preview goes on a stage `stage_width` wide: its upper right corner, 8 pixels in, the core's size.
    pub fn own_share_place(&self, stage_width: i32) -> gtk::gdk::Rectangle {
        let (width, height) = mini_call::own_share_size(f64::from(stage_width), self.own_share_aspect.get());
        let (width, height) = (width as i32, height as i32);
        gtk::gdk::Rectangle::new((stage_width - width - 8).max(0), 8, width, height)
    }

    /// The call is over: no controls any more, only the state's line until the window goes.
    pub fn call_over(&self) {
        if let Some(source) = self.hide_after.take() {
            source.remove();
        }
        self.reveal(false);
        self.revealer.set_visible(false);
    }

    /// The pointer moved, a key was pressed, or the window came forward: the controls show, and hide a while after.
    pub fn show_controls(self: &Rc<Self>) {
        self.reveal(true);
        self.hide_later();
    }

    /// The controls in or out; while in, the tile's name steps aside (the window's class hides it).
    fn reveal(&self, shown: bool) {
        self.revealer.set_reveal_child(shown);
        if let Some(root) = self.revealer.root() {
            if shown {
                root.add_css_class("call-compact-controls-up");
            } else {
                root.remove_css_class("call-compact-controls-up");
            }
        }
    }

    /// The keyboard is in the controls: focus is there and the window shows keyboard focus (not focus that merely
    /// landed on a button when the header hid).
    fn keyboard_inside(&self) -> bool {
        self.focus_inside.get()
            && self.revealer.root().and_then(|root| root.downcast::<gtk::Window>().ok()).is_some_and(|window| window.gets_focus_visible())
    }

    /// The pointer left: the controls go, unless the keyboard is in them.
    pub fn hide_now(&self) {
        if self.keyboard_inside() {
            return;
        }
        if let Some(source) = self.hide_after.take() {
            source.remove();
        }
        self.reveal(false);
    }

    fn hide_later(self: &Rc<Self>) {
        if let Some(source) = self.hide_after.take() {
            source.remove();
        }
        let source = glib::timeout_add_local_once(
            std::time::Duration::from_millis(mini_call::CONTROLS_HIDE_MS),
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                move || {
                    view.hide_after.take();
                    if !view.keyboard_inside() {
                        view.reveal(false);
                    }
                }
            ),
        );
        *self.hide_after.borrow_mut() = Some(source);
    }

    /// One's own state: the badges, and the line where it says a state (not the stage's name, which its tile shows).
    pub fn show_state(&self, badges: &Badges, line: Option<&Line>) {
        self.muted.set_visible(badges.muted);
        self.hands.set_visible(badges.hands > 0);
        self.hands_label.set_label(&badges.hands.to_string());
        let hands = mini_call::hands_label(badges.hands);
        self.hands.set_tooltip_text(Some(&hands));
        self.hands.update_property(&[gtk::accessible::Property::Label(&hands)]);
        self.recording.set_visible(badges.recording);
        self.recording.update_property(&[gtk::accessible::Property::Label(tr("Recording"))]);
        self.unread.set_visible(badges.unread > 0);
        self.unread_label.set_label(&badges.unread.to_string());
        let unread = mini_call::unread_label(badges.unread);
        self.unread.set_tooltip_text(Some(&unread));
        self.unread.update_property(&[gtk::accessible::Property::Label(&unread)]);
        match line.filter(|line| !line.text.is_empty()) {
            Some(line) => {
                self.line.set_label(&line.text);
                if line.alert {
                    self.line.add_css_class("call-compact-alert");
                } else {
                    self.line.remove_css_class("call-compact-alert");
                }
                self.line.set_visible(true);
            }
            None => self.line.set_visible(false),
        }
    }
}
