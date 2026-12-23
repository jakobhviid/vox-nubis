//! The keyboard shortcuts (DESIGN.md, "Keyboard shortcuts"), listed in libadwaita's shortcuts dialog (Ctrl+?): GNOME's
//! conventions where there are some, Talk's own in a call, and what chat apps share for moving between conversations.

use adw::prelude::*;
use vox_core::i18n::{to_translate, tr};

/// Each section's shortcuts: its title, then each shortcut's description and accelerator.
// Translators: the keyboard shortcuts dialog: its sections' titles and what each key does.
const SECTIONS: &[(&str, &[(&str, &str)])] = &[
    (
        to_translate("General"),
        &[
            (to_translate("New Conversation"), "<Control>n"),
            (to_translate("Preferences"), "<Control>comma"),
            (to_translate("Keyboard Shortcuts"), "<Control>question"),
            // Translators: an area is a part of the window the keyboard moves between with F6: the conversation list,
            // the messages, the message field and the details.
            (to_translate("Next Area"), "F6"),
            (to_translate("Previous Area"), "<Shift>F6"),
            (to_translate("Close Window"), "<Control>w"),
            (to_translate("Quit"), "<Control>q"),
        ],
    ),
    (
        to_translate("Conversations"),
        &[
            (to_translate("Search Conversations"), "<Control>k"),
            (to_translate("Search All Messages"), "<Control><Shift>f"),
            (to_translate("Previous Conversation"), "<Alt>Up"),
            (to_translate("Next Conversation"), "<Alt>Down"),
            (to_translate("Previous Unread Conversation"), "<Alt><Shift>Up"),
            (to_translate("Next Unread Conversation"), "<Alt><Shift>Down"),
        ],
    ),
    (
        to_translate("In a Conversation"),
        &[
            (to_translate("Find in Conversation"), "<Control>f"),
            (to_translate("Conversation Details"), "F9"),
            (to_translate("Go to the Message Field"), "<Control>l"),
            (to_translate("From the Messages to the Message Field"), "Escape"),
            (to_translate("Send"), "Return"),
            (to_translate("New Line"), "<Shift>Return"),
            (to_translate("Edit Your Last Message"), "Up"),
            (to_translate("Cancel Reply or Edit"), "Escape"),
            (to_translate("Attach File"), "<Control>o"),
            (to_translate("Insert Emoji"), "<Control>period"),
        ],
    ),
    (
        to_translate("In a Call"),
        &[
            (to_translate("Join (Before Joining)"), "Return"),
            (to_translate("Mute or Unmute"), "m"),
            (to_translate("Push to Talk (Hold)"), "space"),
            (to_translate("Camera On or Off"), "v"),
            (to_translate("Raise or Lower Hand"), "r"),
            (to_translate("Full Screen"), "F11"),
        ],
    ),
    (
        to_translate("Call Layout"),
        &[
            (to_translate("Grid or Speaker View"), "l"),
            (to_translate("Pin or Unpin Who Speaks"), "p"),
            (to_translate("Next Shared Screen"), "s"),
            (to_translate("Back to the Layout"), "Escape"),
            (to_translate("Previous Page"), "Page_Up"),
            (to_translate("Next Page"), "Page_Down"),
            (to_translate("Zoom a Shared Screen In or Out"), "<Control>plus <Control>minus"),
            (to_translate("Fit a Shared Screen"), "<Control>0"),
        ],
    ),
];

/// The app-wide shortcuts, set on the application's actions.
pub const ACCELERATORS: &[(&str, &[&str])] = &[
    ("app.new-conversation", &["<Control>n"]),
    ("app.shortcuts", &["<Control>question"]),
    ("app.previous-conversation", &["<Alt>Up"]),
    ("app.next-conversation", &["<Alt>Down"]),
    ("app.previous-unread", &["<Alt><Shift>Up"]),
    ("app.next-unread", &["<Alt><Shift>Down"]),
    ("app.attach", &["<Control>o"]),
];

/// The shortcuts dialog.
pub fn show(parent: &impl IsA<gtk::Widget>) {
    let dialog = adw::ShortcutsDialog::new();
    for (title, shortcuts) in SECTIONS {
        let section = adw::ShortcutsSection::new(Some(tr(title)));
        for (description, accelerator) in *shortcuts {
            section.add(adw::ShortcutsItem::new(tr(description), accelerator));
        }
        dialog.add(section);
    }
    dialog.present(Some(parent));
}
