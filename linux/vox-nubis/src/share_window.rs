//! A shared screen in a window of its own (DESIGN.md, "The call window"), beside the call's: the screen fitted to the
//! window, or zoomed (the header's buttons, Ctrl+scroll, a pinch, Ctrl+plus, Ctrl+minus and Ctrl+0 to fit) and moved
//! about by dragging it. Its pictures are the call window's: the same texture is set on both.

use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The zoom's steps, as a share of the screen's own pixels.
const STEPS: [f64; 8] = [0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0];

pub struct ShareWindow {
    window: adw::Window,
    picture: gtk::Picture,
    scroller: gtk::ScrolledWindow,
    /// The zoom as a share of the screen's pixels; `None` fits the window.
    zoom: Cell<Option<f64>>,
    zoom_label: gtk::Button,
    /// Where to keep in view once a zoom is laid out, across and down: the point's share of the picture and its
    /// place in the view, each used once.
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
        let scroller = gtk::ScrolledWindow::builder().child(&picture).hexpand(true).vexpand(true).css_classes(["call-share-view"]).build();
        let zoom_out = gtk::Button::builder().icon_name("zoom-out-symbolic").tooltip_text("Zoom Out (Ctrl+−)").build();
        let zoom_in = gtk::Button::builder().icon_name("zoom-in-symbolic").tooltip_text("Zoom In (Ctrl++)").build();
        let zoom_label = gtk::Button::builder().label("Fit").tooltip_text("Fit to Window (Ctrl+0)").css_classes(["flat", "numeric"]).width_request(64).build();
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
        // Ctrl and the wheel zoom about the pointer; the wheel alone scrolls.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let pointer = Rc::new(Cell::new((0.0, 0.0)));
        let motion = gtk::EventControllerMotion::new();
        motion.connect_motion(glib::clone!(#[strong] pointer, move |_, x, y| pointer.set((x, y))));
        self.scroller.add_controller(motion);
        wheel.connect_scroll(glib::clone!(
            #[strong]
            weak,
            move |controller, _, dy| {
                let Some(this) = weak.upgrade() else { return glib::Propagation::Proceed };
                if !controller.current_event_state().contains(gdk::ModifierType::CONTROL_MASK) || dy == 0.0 {
                    return glib::Propagation::Proceed;
                }
                this.step(dy < 0.0, Some(pointer.get()));
                glib::Propagation::Stop
            }
        ));
        self.scroller.add_controller(wheel);
        // A pinch zooms from where it started.
        let pinch = gtk::GestureZoom::new();
        let pinch_start = Rc::new(Cell::new(1.0));
        pinch.connect_begin(glib::clone!(
            #[strong]
            weak,
            #[strong]
            pinch_start,
            move |_, _| {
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
        // Dragging moves a zoomed screen about.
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
        // Once a zoom is laid out, the point it was about stays where it was.
        for (axis, adjustment) in [self.scroller.hadjustment(), self.scroller.vadjustment()].into_iter().enumerate() {
            adjustment.connect_changed(glib::clone!(
                #[strong]
                weak,
                move |adjustment| {
                    let Some(this) = weak.upgrade() else { return };
                    if let Some((share, view)) = this.anchor[axis].take() {
                        adjustment.set_value(share * adjustment.upper() - view);
                    }
                }
            ));
        }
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
        let (view_x, view_y) = about.unwrap_or((view_width / 2.0, view_height / 2.0));
        let (horizontal, vertical) = (self.scroller.hadjustment(), self.scroller.vadjustment());
        let share = |adjustment: &gtk::Adjustment, view: f64| if adjustment.upper() > 0.0 { (adjustment.value() + view) / adjustment.upper() } else { 0.5 };
        self.anchor[0].set(zoom.map(|_| (share(&horizontal, view_x), view_x)));
        self.anchor[1].set(zoom.map(|_| (share(&vertical, view_y), view_y)));
        self.zoom.set(zoom);
        self.apply();
    }

    /// Lays the picture out for the zoom: fitted and shrinking with the window, or at its zoomed size, scrolling.
    fn apply(&self) {
        match (self.zoom.get(), self.natural()) {
            (Some(zoom), Some((width, height))) => {
                self.picture.set_can_shrink(false);
                self.picture.set_content_fit(gtk::ContentFit::Fill);
                self.picture.set_size_request((width * zoom).round() as i32, (height * zoom).round() as i32);
                self.picture.set_cursor_from_name(Some("grab"));
                self.zoom_label.set_label(&format!("{}%", (zoom * 100.0).round()));
            }
            _ => {
                self.picture.set_can_shrink(true);
                self.picture.set_content_fit(gtk::ContentFit::Contain);
                self.picture.set_size_request(-1, -1);
                self.picture.set_cursor(None);
                self.zoom_label.set_label("Fit");
            }
        }
    }
}
