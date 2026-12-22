//! Context menus the GNOME way (DESIGN.md, "Menus"): a menu model in a `GtkPopoverMenu`, at the pointer without an
//! arrow, opened by a right click, a long press, the Menu key or Shift+F10.

use adw::prelude::*;
use gtk::{gdk, gio, glib};

/// The action group every widget with a context menu has, so the keyboard can open it from an ancestor.
const CONTEXT: &str = "context";

/// A menu over `parent`, its actions under `prefix`, not yet shown: custom items (`custom` in the model) are added
/// with `add_child` before [`show`].
pub fn popover(parent: &impl IsA<gtk::Widget>, model: &gio::Menu, prefix: &str, actions: &gio::SimpleActionGroup) -> gtk::PopoverMenu {
    let popover = gtk::PopoverMenu::from_model(Some(model));
    popover.insert_action_group(prefix, Some(actions));
    popover.set_parent(parent);
    // Unparented once closed, after the item's action has run.
    popover.connect_closed(|popover| {
        let popover = popover.clone();
        glib::idle_add_local_once(move || popover.unparent());
    });
    popover
}

/// Shows a menu: at a point in its parent's coordinates, as a context menu does (no arrow, opening to the lower
/// right of the pointer), or, opened from the keyboard or a button, under its parent.
pub fn show(popover: &gtk::PopoverMenu, at: Option<(f64, f64)>) {
    if let Some((x, y)) = at {
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    }
    popover.popup();
}

/// Points a menu opened from the keyboard at the part of its parent that shows (a bubble in a scrolled timeline may
/// be cut at the view's edges), below it, or above it where there is no room below. Where that part is taller than
/// half the window, there may be room on neither side: it points at that part's top edge, the menu just under it, as
/// pointing at the whole would leave GTK to squeeze the menu in at the window's edge, its arrow the wrong way.
pub fn point_at_visible(popover: &gtk::PopoverMenu) {
    let Some(parent) = popover.parent() else { return };
    let Some(root) = parent.root().map(|root| root.upcast::<gtk::Widget>()) else { return };
    let Some(bounds) = parent.compute_bounds(&root) else { return };
    let (mut top, mut bottom) = (bounds.y(), bounds.y() + bounds.height());
    if let Some(view) = parent.ancestor(gtk::ScrolledWindow::static_type()).and_then(|view| view.compute_bounds(&root)) {
        top = top.max(view.y());
        bottom = bottom.min(view.y() + view.height());
    }
    if bottom <= top {
        return;
    }
    // A menu's height is not known before it shows (its model's items are built then): half the window is room
    // enough for one on the larger side of the part that shows.
    let fits = bottom - top <= root.height() as f32 / 2.0;
    let (y, height) = if fits { (top - bounds.y(), bottom - top) } else { (top - bounds.y(), 1.0) };
    popover.set_position(gtk::PositionType::Bottom);
    popover.set_pointing_to(Some(&gdk::Rectangle::new(0, y as i32, bounds.width() as i32, height.max(1.0) as i32)));
}

/// Opens `open` as `widget`'s context menu: a right click (seen before the widget's children, so a selectable
/// label's own menu does not take it, when `before_children`), a long press on a touch screen, and the Menu key or
/// Shift+F10 while it or something in it has the focus. `open` gets the point, or `None` from the keyboard.
pub fn attach(widget: &impl IsA<gtk::Widget>, before_children: bool, open: impl Fn(Option<(f64, f64)>) + 'static) {
    let widget = widget.as_ref();
    let open = std::rc::Rc::new(open);
    let phase = if before_children { gtk::PropagationPhase::Capture } else { gtk::PropagationPhase::Bubble };
    let click = gtk::GestureClick::builder().button(gdk::BUTTON_SECONDARY).propagation_phase(phase).build();
    click.connect_pressed(glib::clone!(
        #[strong]
        open,
        move |gesture, _, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            open(Some((x, y)));
        }
    ));
    widget.add_controller(click);
    let press = gtk::GestureLongPress::builder().touch_only(true).propagation_phase(phase).build();
    press.connect_pressed(glib::clone!(
        #[strong]
        open,
        move |gesture, x, y| {
            gesture.set_state(gtk::EventSequenceState::Claimed);
            open(Some((x, y)));
        }
    ));
    widget.add_controller(press);
    let group = gio::SimpleActionGroup::new();
    let menu = gio::SimpleAction::new("menu", None);
    menu.connect_activate(move |_, _| open(None));
    group.add_action(&menu);
    widget.insert_action_group(CONTEXT, Some(&group));
    let keys = gtk::ShortcutController::new();
    keys.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string("Menu|<Shift>F10"), Some(gtk::NamedAction::new(&format!("{CONTEXT}.menu")))));
    widget.add_controller(keys);
}

/// The Menu key and Shift+F10 in a list whose rows' widgets have context menus ([`attach`]) but sit below the item
/// that takes the focus: the focused item's menu opens.
pub fn list_keys(list: &impl IsA<gtk::Widget>) {
    let keys = gtk::ShortcutController::new();
    let action = gtk::CallbackAction::new(|list, _| if open_focused(list) { glib::Propagation::Stop } else { glib::Propagation::Proceed });
    keys.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string("Menu|<Shift>F10"), Some(action)));
    list.as_ref().add_controller(keys);
}

/// Opens the context menu of a list's focused item: from it down, the first widget with one ([`attach`]). Whether
/// there was one.
pub fn open_focused(list: &impl IsA<gtk::Widget>) -> bool {
    let mut widget = list.as_ref().focus_child();
    while let Some(current) = widget {
        if current.activate_action(&format!("{CONTEXT}.menu"), None).is_ok() {
            return true;
        }
        widget = current.focus_child().or_else(|| current.first_child());
    }
    false
}

/// A menu item for `action` with a target.
pub fn item(label: &str, action: &str, target: Option<&glib::Variant>) -> gio::MenuItem {
    let item = gio::MenuItem::new(Some(label), None);
    item.set_action_and_target_value(Some(action), target);
    item
}

/// A menu item that is a place for a custom widget, added with `add_child` under `id`.
pub fn custom(id: &str) -> gio::MenuItem {
    let item = gio::MenuItem::new(None, None);
    item.set_attribute_value("custom", Some(&id.to_variant()));
    item
}
