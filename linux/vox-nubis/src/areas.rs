//! The main window's areas and the keys between them (docs/palette.md, 7; DESIGN.md, "Keyboard shortcuts"): Alt+1 to
//! Alt+4 go straight to the sidebar, the timeline, the composer and the details (`Window::go_to_area`), F6 is a
//! laptop's media key behind Fn; F6 and Shift+F6 go round them, each only where it shows; Ctrl+L goes to the composer
//! from anywhere in the window, as Alt+3 does. Escape in the timeline and typing there are the conversation's own
//! (`ConversationView::timeline_key`).

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, glib};

use crate::window::Window;

/// An area of the main window, in F6's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Area {
    /// The sidebar: its header, the conversation list (or the archived ones) and the account at its foot.
    Sidebar,
    /// The open conversation's messages, with what else is in its view: its header, the find bar, the banners.
    Timeline,
    /// The composer with its bars and buttons.
    Composer,
    /// The conversation's details panel.
    Details,
}

const ORDER: [Area; 4] = [Area::Sidebar, Area::Timeline, Area::Composer, Area::Details];

/// The areas to try in turn from `current`, forwards or backwards, among those that show (`shown`, in any order): the
/// next one first, round to `current` itself last. With the focus outside them all, from the first or the last.
pub fn cycle(shown: &[Area], current: Option<Area>, forward: bool) -> Vec<Area> {
    let mut order: Vec<Area> = ORDER.iter().copied().filter(|area| shown.contains(area)).collect();
    if !forward {
        order.reverse();
    }
    let Some(current) = current else { return order };
    let rank = |area: &Area| ORDER.iter().position(|other| other == area).unwrap_or(0);
    // Past the area with the focus in the direction gone, even when it is not among those that show.
    let after = order.iter().position(|area| if forward { rank(area) > rank(&current) } else { rank(area) < rank(&current) }).unwrap_or(order.len());
    let (before, rest) = order.split_at(after);
    let mut turned: Vec<Area> = rest.to_vec();
    turned.extend(before.iter().filter(|area| **area != current));
    if before.contains(&current) {
        turned.push(current);
    }
    turned
}

/// Whether a key pressed in the timeline writes into the composer: a key that types a character (a letter, a digit,
/// punctuation, or a dead key that starts one), without Ctrl, Alt or Super. Space, Enter, Tab, Escape, the arrows and
/// the Menu key type nothing here and stay the timeline's.
pub fn types_into_composer(key: gdk::Key, modifiers: gdk::ModifierType) -> bool {
    let commands = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK | gdk::ModifierType::META_MASK | gdk::ModifierType::HYPER_MASK;
    if modifiers.intersects(commands) {
        return false;
    }
    match key.to_unicode() {
        Some(character) => !character.is_control() && !character.is_whitespace(),
        None => key.name().is_some_and(|name| name.starts_with("dead_")),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    Next,
    Previous,
    To(Area),
}

/// The command in Go To's table (`vox_core::palette::commands`) that goes to an area, whose key Alt+1 to Alt+4 is.
pub fn command(area: Area) -> &'static str {
    match area {
        Area::Sidebar => "go-to-sidebar",
        Area::Timeline => "go-to-messages",
        Area::Composer => "go-to-message-field",
        Area::Details => "go-to-details",
    }
}

/// Alt+1 to Alt+4, F6, Shift+F6 and Ctrl+L on the main window's split view, wherever the focus is in it (as F9 is,
/// `details.rs`). Not while a dialog is open over the window: the keys stay the dialog's. Alt+1 to Alt+4 are read from
/// Go To's table, so the shortcuts dialog and Go To's rows say the same keys.
pub fn install(window: &Rc<Window>, on: &impl IsA<gtk::Widget>) {
    let keys = gtk::ShortcutController::new();
    keys.set_scope(gtk::ShortcutScope::Managed);
    let mut triggers = vec![("F6", Step::Next), ("<Shift>F6", Step::Previous), ("<Control>l", Step::To(Area::Composer))];
    for area in ORDER {
        if let Some(key) = vox_core::palette::commands::definition(command(area)).and_then(|definition| definition.linux) {
            triggers.push((key, Step::To(area)));
        }
    }
    for (trigger, step) in triggers {
        let weak = Rc::downgrade(window);
        let action = gtk::CallbackAction::new(move |_, _| {
            let Some(window) = weak.upgrade() else { return glib::Propagation::Proceed };
            if window.window.visible_dialog().is_some() {
                return glib::Propagation::Proceed;
            }
            let moved = match step {
                Step::To(area) => window.go_to_area(area),
                Step::Next | Step::Previous => cycle(&window.areas(), window.focused_area(), step == Step::Next).into_iter().any(|area| window.focus_area(area)),
            };
            if moved { glib::Propagation::Stop } else { glib::Propagation::Proceed }
        });
        keys.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string(trigger), Some(action)));
    }
    on.as_ref().add_controller(keys);
}

#[cfg(test)]
mod tests {
    use super::*;
    use Area::*;

    #[test]
    fn goes_round_what_shows() {
        let all = [Sidebar, Timeline, Composer, Details];
        assert_eq!(cycle(&all, Some(Sidebar), true), vec![Timeline, Composer, Details, Sidebar]);
        assert_eq!(cycle(&all, Some(Details), true), vec![Sidebar, Timeline, Composer, Details]);
        assert_eq!(cycle(&all, Some(Sidebar), false), vec![Details, Composer, Timeline, Sidebar]);
        assert_eq!(cycle(&all, Some(Composer), false), vec![Timeline, Sidebar, Details, Composer]);
        // No details, and a read-only conversation's missing composer.
        assert_eq!(cycle(&[Sidebar, Timeline, Composer], Some(Composer), true), vec![Sidebar, Timeline, Composer]);
        assert_eq!(cycle(&[Timeline, Sidebar], Some(Timeline), true), vec![Sidebar, Timeline]);
        // Collapsed to the sidebar alone: back to its row.
        assert_eq!(cycle(&[Sidebar], Some(Sidebar), true), vec![Sidebar]);
    }

    #[test]
    fn starts_from_where_the_focus_is() {
        // The focus nowhere: the first going forwards, the last going back.
        assert_eq!(cycle(&[Sidebar, Timeline, Composer], None, true), vec![Sidebar, Timeline, Composer]);
        assert_eq!(cycle(&[Sidebar, Timeline, Composer], None, false), vec![Composer, Timeline, Sidebar]);
        // The focus in an area that does not count now: on from its place in the order.
        assert_eq!(cycle(&[Sidebar, Timeline, Details], Some(Composer), true), vec![Details, Sidebar, Timeline]);
        assert_eq!(cycle(&[Sidebar, Timeline, Details], Some(Composer), false), vec![Timeline, Sidebar, Details]);
        // Given in any order.
        assert_eq!(cycle(&[Composer, Sidebar, Timeline], Some(Sidebar), true), vec![Timeline, Composer, Sidebar]);
    }

    #[test]
    fn only_characters_type_into_the_composer() {
        let none = gdk::ModifierType::empty();
        let shift = gdk::ModifierType::SHIFT_MASK;
        for key in [gdk::Key::a, gdk::Key::Z, gdk::Key::_7, gdk::Key::question, gdk::Key::aring, gdk::Key::oslash, gdk::Key::at, gdk::Key::KP_5, gdk::Key::dead_acute] {
            assert!(types_into_composer(key, none), "{key:?}");
        }
        assert!(types_into_composer(gdk::Key::A, shift));
        for key in [gdk::Key::space, gdk::Key::Return, gdk::Key::KP_Enter, gdk::Key::Tab, gdk::Key::ISO_Left_Tab, gdk::Key::Escape, gdk::Key::BackSpace, gdk::Key::Delete, gdk::Key::Up, gdk::Key::Down, gdk::Key::Page_Up, gdk::Key::Home, gdk::Key::Menu, gdk::Key::F10, gdk::Key::Shift_L] {
            assert!(!types_into_composer(key, none), "{key:?}");
        }
        for modifiers in [gdk::ModifierType::CONTROL_MASK, gdk::ModifierType::ALT_MASK, gdk::ModifierType::SUPER_MASK, gdk::ModifierType::CONTROL_MASK | shift] {
            assert!(!types_into_composer(gdk::Key::c, modifiers), "{modifiers:?}");
        }
    }
}
