//! A widget that is as wide as it likes to be where there is room, and narrower where there is not: a link card, a
//! picture or a tile in a bubble asks for its width, never insists on it, so a phone-sized window shrinks it rather
//! than cut it off (DESIGN.md, "The timeline").

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

mod imp {
    use super::*;
    use std::cell::Cell;

    #[derive(Default)]
    pub struct ShrinkBin {
        /// The width it asks for; 0 for its child's natural width.
        pub width: Cell<i32>,
        /// Its height as a share of its width, kept as it shrinks; 0 for its child's own height at that width.
        pub aspect: Cell<f64>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for ShrinkBin {
        const NAME: &'static str = "VoxShrinkBin";
        type Type = super::ShrinkBin;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for ShrinkBin {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for ShrinkBin {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let Some(child) = self.obj().first_child() else { return (0, 0, -1, -1) };
            let width = self.width.get();
            // Its width never depends on a height it is given: a box asking how wide it must be for a height would
            // otherwise get the width of its text in one line.
            if orientation == gtk::Orientation::Horizontal {
                let (minimum, natural, _, _) = child.measure(orientation, -1);
                return (minimum, if width > 0 { width.max(minimum) } else { natural }, -1, -1);
            }
            let aspect = self.aspect.get();
            if aspect > 0.0 {
                let (minimum, _, _, _) = child.measure(orientation, for_size);
                let height = |shown: i32| ((shown as f64 * aspect).round() as i32).max(minimum);
                // With no width given, as short as it can be (at its narrowest) and as tall as it likes: a box asking
                // its width for a height then leaves the text beside it room enough.
                if for_size < 0 {
                    let (narrowest, _, _, _) = child.measure(gtk::Orientation::Horizontal, -1);
                    return (height(narrowest), height(width), -1, -1);
                }
                let shown = height(for_size.min(width.max(1)));
                return (shown, shown, -1, -1);
            }
            let (minimum, natural, _, _) = child.measure(orientation, for_size);
            (minimum, natural, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            if let Some(child) = self.obj().first_child() {
                child.allocate(width, height, baseline, None);
            }
        }
    }
}

glib::wrapper! {
    pub struct ShrinkBin(ObjectSubclass<imp::ShrinkBin>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl ShrinkBin {
    /// `child` asking for `width` (0: its own natural width), its height `aspect` times its width (0: the child's own
    /// height at that width).
    pub fn new(child: &impl IsA<gtk::Widget>, width: i32, aspect: f64) -> Self {
        let bin: Self = glib::Object::new();
        bin.imp().width.set(width);
        bin.imp().aspect.set(aspect);
        child.set_parent(&bin);
        bin
    }

    /// `child` at its natural width (narrower where there is not room), aligned to `align` in what its parent gives
    /// it, its height the child's own at that width.
    ///
    /// Aligning a widget whose height depends on its width (a box with wrapping text) to a side would lay it out at
    /// another width than the one it was measured at: GTK gives a widget that is not `Fill` its natural width *for
    /// the height it is allocated*, and a wrapping label given more height asks for less width. The bubble is then
    /// narrower than measured, its text wraps into more lines, and it draws taller than its row, over the next one.
    /// The bin's width never depends on a height, so the child is laid out at the width it was measured at.
    pub fn aligned(child: &impl IsA<gtk::Widget>, align: gtk::Align) -> Self {
        let bin = Self::new(child, 0, 0.0);
        bin.set_halign(align);
        bin
    }

    /// A new shape for the child, once its picture is in.
    pub fn set_shape(&self, width: i32, aspect: f64) {
        self.imp().width.set(width);
        self.imp().aspect.set(aspect);
        self.queue_resize();
    }
}
