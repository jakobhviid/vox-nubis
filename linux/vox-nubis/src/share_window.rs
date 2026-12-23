//! A shared screen in a window of its own (DESIGN.md, "The call window"), beside the call's: the screen fitted to the
//! window, or zoomed (the header's buttons, Ctrl+scroll, a pinch, Ctrl+plus, Ctrl+minus and Ctrl+0 to fit) and moved
//! about by dragging it. Its pictures are the call window's: the same texture is set on both.

use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use vox_core::i18n::tr;

/// The zoom's steps, as a share of the screen's own pixels.
const STEPS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];

pub struct ShareWindow {
    window: adw::Window,
    picture: gtk::Picture,
    scroller: gtk::ScrolledWindow,
    /// The zoom as a share of the screen's pixels; `None` fits the window.
    zoom: Cell<Option<f64>>,
    zoom_label: gtk::Button,
    /// Where to scroll once a zoom is laid out, across and down: the scroll position and the size the scrolled area
    /// will have then, each used once, when the area has that size.
    anchor: [Cell<Option<(f64, f64)>>; 2],
    on_close: RefCell<Option<Box<dyn Fn()>>>,
}

impl ShareWindow {
    /// The window for a share named `title`, of `parent`'s application; `on_close` runs once, when it closes.
    pub fn open(parent: &impl IsA<gtk::Window>, title: &str, on_close: impl Fn() + 'static) -> Rc<Self> {
        // Not transient for the call's window: a window of its own, to put anywhere (another screen, say).
        let window = adw::Window::builder().title(title).default_width(1024).default_height(640).build();
        if let Some(app) = parent.application() {
            window.set_application(Some(&app));
        }
        let picture = gtk::Picture::builder().content_fit(gtk::ContentFit::Contain).can_shrink(true).hexpand(true).vexpand(true).build();
        let scroller = gtk::ScrolledWindow::builder().child(&picture).hexpand(true).vexpand(true).kinetic_scrolling(false).css_classes(["call-share-view"]).build();
        // Translators: tooltips of the buttons that zoom a shared screen in its own window, with their keys.
        let zoom_out = gtk::Button::builder().icon_name("zoom-out-symbolic").tooltip_text(tr("Zoom Out (Ctrl+−)")).build();
        let zoom_in = gtk::Button::builder().icon_name("zoom-in-symbolic").tooltip_text(tr("Zoom In (Ctrl++)")).build();
        // Translators: a button that fits a shared screen to its window; it shows the zoom's percentage otherwise.
        let zoom_label = gtk::Button::builder().label(tr("Fit")).tooltip_text(tr("Fit to Window (Ctrl+0)")).css_classes(["flat", "numeric"]).width_request(64).build();
        let zoom = gtk::Box::builder().css_classes(["linked"]).build();
        zoom.append(&zoom_out);
        zoom.append(&zoom_label);
        zoom.append(&zoom_in);
        let header = adw::HeaderBar::builder().title_widget(&adw::WindowTitle::new(title, "")).build();
        header.pack_end(&zoom);
        let view = adw::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&scroller));
        window.set_content(Some(&view));
        let this = Rc::new(ShareWindow { window, picture, scroller, zoom: Cell::new(None), zoom_label, anchor: [Cell::new(None), Cell::new(None)], on_close: RefCell::new(Some(Box::new(on_close))) });
        let weak = Rc::downgrade(&this);
        zoom_out.connect_clicked(glib::clone!(#[strong] weak, move |_| if let Some(this) = weak.upgrade() { this.step(false, None) }));
        zoom_in.connect_clicked(glib::clone!(#[strong] weak, move |_| if let Some(this) = weak.upgrade() { this.step(true, None) }));
        this.zoom_label.connect_clicked(glib::clone!(#[strong] weak, move |_| if let Some(this) = weak.upgrade() { this.set_zoom(None, None) }));
        this.controls(&weak);
        this.window.connect_close_request(glib::clone!(
            #[strong]
            weak,
            move |_| {
                if let Some(on_close) = weak.upgrade().and_then(|this| this.on_close.borrow_mut().take()) {
                    on_close();
                }
                glib::Propagation::Proceed
            }
        ));
        this.window.present();
        this
    }

    /// The share's newest picture.
    pub fn show(&self, paintable: &impl IsA<gdk::Paintable>) {
        let first = self.picture.paintable().is_none();
        self.picture.set_paintable(Some(paintable));
        // The screen's size is known with its first picture: a zoom chosen before is laid out again.
        if first && self.zoom.get().is_some() {
            self.apply();
        }
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// Closes the window (the share ended): `on_close` does not run.
    pub fn close(&self) {
        self.on_close.borrow_mut().take();
        self.window.close();
    }

    /// The keys, the wheel, a pinch and dragging.
    fn controls(&self, weak: &std::rc::Weak<Self>) {
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[strong]
            weak,
            move |_, key, _, modifiers| {
                let Some(this) = weak.upgrade() else { return glib::Propagation::Proceed };
                if !modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
                    if key == gdk::Key::F11 {
                        this.window.set_fullscreened(!this.window.is_fullscreen());
                        return glib::Propagation::Stop;
                    }
                    return glib::Propagation::Proceed;
                }
                match key {
                    gdk::Key::plus | gdk::Key::equal | gdk::Key::KP_Add => this.step(true, None),
                    gdk::Key::minus | gdk::Key::KP_Subtract => this.step(false, None),
                    gdk::Key::_0 | gdk::Key::KP_0 => this.set_zoom(None, None),
                    gdk::Key::w => this.window.close(),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        ));
        self.window.add_controller(keys);
        // Ctrl and the wheel zoom about the pointer; the wheel alone scrolls. Where the pointer is: the wheel's own
        // event where it says, else the last motion over the view.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let pointer = Rc::new(Cell::new(None));
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(#[strong] pointer, move |_, x, y| pointer.set(Some((x, y)))));
        self.scroller.add_controller(motion);
        wheel.connect_scroll(glib::clone!(
            #[strong]
            weak,
            move |controller, _, dy| {
                let Some(this) = weak.upgrade() else { return glib::Propagation::Proceed };
                if !controller.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) || dy == 0.0 {
                    return glib::Propagation::Proceed;
                }
                let about = controller.current_event().and_then(|event| this.in_view(&event)).or(pointer.get());
                this.step(dy < 0.0, about);
                glib::Propagation::Stop
            }
        ));
        self.scroller.add_controller(wheel);
        // A pinch zooms about where it is. It takes the two fingers before the drag below can pan with the first (in the
        // capture phase, claimed as the second touches down).
        let pinch = gtk::GestureZoom::builder().propagation_phase(gtk::PropagationPhase::Capture).build();
        let pinch_start = Rc::new(Cell::new(1.0));
        pinch.connect_begin(glib::clone!(
            #[strong]
            weak,
            #[strong]
            pinch_start,
            move |gesture, _| {
                gesture.set_state(gtk::EventSequenceState::Claimed);
                if let Some(this) = weak.upgrade() {
                    pinch_start.set(this.scale());
                }
            }
        ));
        pinch.connect_scale_changed(glib::clone!(
            #[strong]
            weak,
            move |gesture, delta| {
                let Some(this) = weak.upgrade() else { return };
                let centre = gesture.bounding_box_center().unwrap_or((0.0, 0.0));
                let scale = (pinch_start.get() * delta).clamp(this.fit_scale(), *STEPS.last().expect("steps"));
                this.set_zoom(Some(scale).filter(|scale| *scale > this.fit_scale() * 1.01), Some(centre));
            }
        ));
        self.scroller.add_controller(pinch);
        // Dragging moves a zoomed screen about, with the mouse or a finger. The scrolled window's own touch panning is
        // off (kinetic scrolling), or a finger would move it twice as far.
        let drag = gtk::GestureDrag::new();
        let start = Rc::new(Cell::new((0.0, 0.0)));
        drag.connect_drag_begin(glib::clone!(
            #[strong]
            weak,
            #[strong]
            start,
            move |_, _, _| {
                if let Some(this) = weak.upgrade() {
                    start.set((this.scroller.hadjustment().value(), this.scroller.vadjustment().value()));
                }
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[strong]
            weak,
            move |_, dx, dy| {
                if let Some(this) = weak.upgrade() {
                    let (x, y) = start.get();
                    this.scroller.hadjustment().set_value(x - dx);
                    this.scroller.vadjustment().set_value(y - dy);
                }
            }
        ));
        self.scroller.add_controller(drag);
        // Once a zoom is laid out, the point it was about stays where it was. The area may change size in more than
        // one step, so the scroll waits for the size the zoom gives it; and that size comes while the view lays out its
        // picture, which takes no scroll set meanwhile, so the scroll is set just after.
        for (axis, adjustment) in [self.scroller.hadjustment(), self.scroller.vadjustment()].into_iter().enumerate() {
            adjustment.connect_changed(glib::clone!(
                #[strong]
                weak,
                move |adjustment| {
                    let Some(this) = weak.upgrade() else { return };
                    if let Some((value, upper)) = this.anchor[axis].get() {
                        if (adjustment.upper() - upper).abs() < 1.0 {
                            // Kept till set, so that a zoom step meanwhile counts from it.
                            glib::idle_add_local_once(glib::clone!(
                                #[weak]
                                this,
                                #[weak]
                                adjustment,
                                move || {
                                    adjustment.set_value(value);
                                    if this.anchor[axis].get() == Some((value, upper)) {
                                        this.anchor[axis].set(None);
                                    }
                                }
                            ));
                        }
                    }
                }
            ));
        }
    }

    /// Where an event happened, in the view's own points.
    fn in_view(&self, event: &gdk::Event) -> Option<(f64, f64)> {
        let (x, y) = event.position()?;
        let native = self.scroller.native()?;
        let (left, top) = native.surface_transform();
        let point = native.compute_point(&self.scroller, &gtk::graphene::Point::new((x - left) as f32, (y - top) as f32))?;
        Some((f64::from(point.x()), f64::from(point.y())))
    }

    /// The screen's size in its own pixels, once a picture came.
    fn natural(&self) -> Option<(f64, f64)> {
        let paintable = self.picture.paintable()?;
        let (width, height) = (paintable.intrinsic_width(), paintable.intrinsic_height());
        (width > 0 && height > 0).then(|| (f64::from(width), f64::from(height)))
    }

    /// The scale at which the screen fits the window.
    fn fit_scale(&self) -> f64 {
        let Some((width, height)) = self.natural() else { return 1.0 };
        let (view_width, view_height) = (f64::from(self.scroller.width().max(1)), f64::from(self.scroller.height().max(1)));
        (view_width / width).min(view_height / height)
    }

    /// The scale now.
    fn scale(&self) -> f64 {
        self.zoom.get().unwrap_or_else(|| self.fit_scale())
    }

    /// One step in or out, about a point of the view (else its centre); out past the fit is the fit.
    fn step(&self, inwards: bool, about: Option<(f64, f64)>) {
        let (now, fit) = (self.scale(), self.fit_scale());
        let next = match inwards {
            true => STEPS.iter().copied().find(|step| *step > now * 1.01).or(self.zoom.get()),
            false => STEPS.iter().rev().copied().find(|step| *step < now * 0.99).filter(|step| *step > fit * 1.01),
        };
        self.set_zoom(next, about);
    }

    /// Zooms to `zoom` (`None` fits), keeping the point `about` (in the view; else its centre) where it is.
    fn set_zoom(&self, zoom: Option<f64>, about: Option<(f64, f64)>) {
        let (view_width, view_height) = (f64::from(self.scroller.width()), f64::from(self.scroller.height()));
        let about = about.unwrap_or((view_width / 2.0, view_height / 2.0));
        let (old, new) = (self.scale(), zoom.unwrap_or_else(|| self.fit_scale()));
        self.zoom.set(zoom);
        for (axis, adjustment) in [self.scroller.hadjustment(), self.scroller.vadjustment()].into_iter().enumerate() {
            let target = match (zoom, self.natural()) {
                (Some(_), Some(natural)) => {
                    let (screen, view, point) = if axis == 0 { (natural.0, view_width, about.0) } else { (natural.1, view_height, about.1) };
                    // A zoom not laid out yet (quick wheel steps, a pinch) counts from where it will be.
                    let value = self.anchor[axis].get().map_or_else(|| adjustment.value(), |(value, _)| value);
                    Some(scroll_for_zoom(screen, view, value, point, old, new))
                }
                _ => None,
            };
            self.anchor[axis].set(None);
            match target {
                // Laid out at that size already (the screen fits this way at both zooms): scroll at once.
                Some((value, upper)) if (adjustment.upper() - upper).abs() < 1.0 => adjustment.set_value(value),
                target => self.anchor[axis].set(target),
            }
        }
        self.apply();
    }

    /// Lays the picture out for the zoom: fitted and shrinking with the window, or at its zoomed size, scrolling (and
    /// centred, never stretched, along a side that is smaller than the window).
    fn apply(&self) {
        match (self.zoom.get(), self.natural()) {
            (Some(zoom), Some((width, height))) => {
                self.picture.set_can_shrink(false);
                self.picture.set_content_fit(gtk::ContentFit::Contain);
                self.picture.set_size_request((width * zoom).round() as i32, (height * zoom).round() as i32);
                self.picture.set_cursor_from_name(Some("grab"));
                self.zoom_label.set_label(&format!("{}%", (zoom * 100.0).round()));
            }
            _ => {
                self.picture.set_can_shrink(true);
                self.picture.set_content_fit(gtk::ContentFit::Contain);
                self.picture.set_size_request(-1, -1);
                self.picture.set_cursor(None);
                self.zoom_label.set_label(tr("Fit"));
            }
        }
    }
}

/// Along one side: the scroll position and the scrolled area's size that keep the screen's point under `point` (in the
/// view) where it is, when the zoom goes from `old` to `new`. The screen is `screen` pixels long and the view `view`
/// points; the scrolled area is as long as the view or the zoomed screen, whichever is longer, with the screen centred
/// in it.
fn scroll_for_zoom(screen: f64, view: f64, value: f64, point: f64, old: f64, new: f64) -> (f64, f64) {
    let area = |scale: f64| (screen * scale).max(view);
    let margin = |scale: f64| (area(scale) - screen * scale) / 2.0;
    let pixel = ((value + point - margin(old)) / old).clamp(0.0, screen);
    let upper = area(new);
    ((pixel * new + margin(new) - point).clamp(0.0, (upper - view).max(0.0)), upper)
}

#[cfg(test)]
mod tests {
    use super::scroll_for_zoom;

    #[test]
    fn the_point_under_the_pointer_stays_put() {
        // A 1280-pixel screen fitted to a 1024-point view (0.8), zoomed to 1.5 about the view's point 672.
        let (value, upper) = scroll_for_zoom(1280.0, 1024.0, 0.0, 672.0, 0.8, 1.5);
        assert_eq!(upper, 1920.0);
        assert!((value - (672.0 / 0.8 * 1.5 - 672.0)).abs() < 1e-9);
        // Then to 2.0 about another point: the pixel there (value plus point, over 1.5) stays under it.
        let (next, upper) = scroll_for_zoom(1280.0, 1024.0, value, 560.0, 1.5, 2.0);
        assert_eq!(upper, 2560.0);
        assert!(((value + 560.0) / 1.5 * 2.0 - 560.0 - next).abs() < 1e-9);
        // A side shorter than the view, letterboxed: centred, nothing to scroll.
        assert_eq!(scroll_for_zoom(720.0, 900.0, 0.0, 450.0, 0.8, 1.0), (0.0, 900.0));
        // Out at the edge: clamped to what can be scrolled.
        assert_eq!(scroll_for_zoom(1280.0, 1024.0, 0.0, 0.0, 0.8, 2.0).0, 0.0);
    }
}
