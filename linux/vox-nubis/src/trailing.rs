//! A message's text with its foot (edited, a pin, the time, the state mark) after its last line where there is room,
//! as most chat apps place the time, so a short message is one line high; under the text where the last line is too
//! long to share, or where the text runs right to left and so ends at the other side (DESIGN.md, "The timeline").
//!
//! The text is a wrapping label, so its last line's length depends on the width it is given: the widget asks a copy
//! of the label's own layout (its text, marks and font) at each width it is measured or laid out at.

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, graphene, gsk, pango};

/// The room between the last line's end and the foot.
const GAP: i32 = 8;
/// The room between the text and the foot under it.
const UNDER: i32 = 2;

mod imp {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    pub struct TrailingFoot {
        pub label: RefCell<Option<gtk::Label>>,
        pub foot: RefCell<Option<gtk::Widget>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TrailingFoot {
        const NAME: &'static str = "VoxTrailingFoot";
        type Type = super::TrailingFoot;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for TrailingFoot {
        fn dispose(&self) {
            while let Some(child) = self.obj().first_child() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for TrailingFoot {
        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (Some(label), Some(foot)) = (self.label.borrow().clone(), self.foot.borrow().clone()) else { return (0, 0, -1, -1) };
            let (foot_minimum, foot_width, _, _) = foot.measure(gtk::Orientation::Horizontal, -1);
            if orientation == gtk::Orientation::Horizontal {
                let (minimum, natural) = super::widths(&label, foot_width);
                return (minimum.max(foot_minimum), natural.max(foot_width), -1, -1);
            }
            let width = if for_size < 0 { super::widths(&label, foot_width).1.max(foot_width) } else { for_size };
            let (_, text_height, _, _) = label.measure(gtk::Orientation::Vertical, width);
            let (_, foot_height, _, _) = foot.measure(gtk::Orientation::Vertical, foot_width.min(width));
            let height = if super::beside(&label, width, foot_width, self.obj().direction()) { text_height.max(foot_height) } else { text_height + UNDER + foot_height };
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            let (Some(label), Some(foot)) = (self.label.borrow().clone(), self.foot.borrow().clone()) else { return };
            let (_, text_height, _, _) = label.measure(gtk::Orientation::Vertical, width);
            label.allocate(width, text_height, -1, None);
            let (_, foot_width, _, _) = foot.measure(gtk::Orientation::Horizontal, -1);
            let foot_width = foot_width.min(width);
            let (_, foot_height, _, _) = foot.measure(gtk::Orientation::Vertical, foot_width);
            let direction = self.obj().direction();
            // Beside the last line, bottoms level; else under the text. At the end edge either way.
            let y = if super::beside(&label, width, foot_width, direction) { (text_height - foot_height).max(0) } else { text_height + UNDER };
            let x = if direction == gtk::TextDirection::Rtl { 0 } else { width - foot_width };
            foot.allocate(foot_width, foot_height, -1, Some(gsk::Transform::new().translate(&graphene::Point::new(x as f32, y as f32))));
        }
    }
}

glib::wrapper! {
    pub struct TrailingFoot(ObjectSubclass<imp::TrailingFoot>) @extends gtk::Widget, @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TrailingFoot {
    /// `label` (a wrapping one) with `foot` after its last line where it fits, else under it.
    pub fn new(label: &gtk::Label, foot: &impl IsA<gtk::Widget>) -> Self {
        let widget: Self = glib::Object::new();
        label.set_parent(&widget);
        foot.set_parent(&widget);
        widget.imp().label.replace(Some(label.clone()));
        widget.imp().foot.replace(Some(foot.clone().upcast()));
        widget
    }
}

/// The label's narrowest and natural widths with the foot: a one-line text widens by the foot where that stays within
/// the label's widest (its `max-width-chars`), so a short message is one line high; a longer one keeps its width, the
/// foot fitting after its last line or going under it.
fn widths(label: &gtk::Label, foot_width: i32) -> (i32, i32) {
    let (minimum, natural, _, _) = label.measure(gtk::Orientation::Horizontal, -1);
    let layout = layout_at(label, natural);
    if room_after_last_line(&layout, natural).is_some_and(|room| room >= GAP + foot_width) {
        return (minimum, natural);
    }
    let one_line = layout.line_count() == 1 && !right_to_left(&layout);
    let widened = natural + GAP + foot_width;
    (minimum, if one_line && widened <= widest(label) { widened } else { natural })
}

/// Whether the foot fits after the label's last line at `width`: never for text that runs right to left (it ends at
/// the left), nor in a right-to-left window, where the foot's end edge is the left.
fn beside(label: &gtk::Label, width: i32, foot_width: i32, direction: gtk::TextDirection) -> bool {
    if direction == gtk::TextDirection::Rtl {
        return false;
    }
    let layout = layout_at(label, width);
    !right_to_left(&layout) && room_after_last_line(&layout, width).is_some_and(|room| room >= GAP + foot_width)
}

/// A copy of the label's layout (its text, marks and font), wrapped at `width`.
fn layout_at(label: &gtk::Label, width: i32) -> pango::Layout {
    let layout = label.layout().copy();
    layout.set_width(width.max(1) * pango::SCALE);
    layout
}

/// The room after the last line, at the layout's width.
fn room_after_last_line(layout: &pango::Layout, width: i32) -> Option<i32> {
    let last = layout.line_readonly(layout.line_count() - 1)?;
    let (_, logical) = last.pixel_extents();
    Some(width - (logical.x() + logical.width()))
}

fn right_to_left(layout: &pango::Layout) -> bool {
    layout.lines_readonly().iter().any(|line| line.resolved_direction() == pango::Direction::Rtl)
}

/// The label's widest, as GTK measures `max-width-chars`: the font's widest average character (a letter's or a
/// digit's) times the number.
fn widest(label: &gtk::Label) -> i32 {
    let chars = label.max_width_chars();
    if chars < 0 {
        return i32::MAX;
    }
    let metrics = label.pango_context().metrics(None, None);
    let char_width = metrics.approximate_char_width().max(metrics.approximate_digit_width());
    (char_width * chars + pango::SCALE / 2) / pango::SCALE
}
