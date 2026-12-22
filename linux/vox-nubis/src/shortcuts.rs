//! The keyboard shortcuts (DESIGN.md, "Keyboard shortcuts"), listed in libadwaita's shortcuts dialog (Ctrl+?): GNOME's
//! conventions where there are some, Talk's own in a call, and what chat apps share for moving between conversations.

use adw::prelude::*;

/// Each section's shortcuts: its title, then each shortcut's description and accelerator.
const SECTIONS: &[(&str, &[(&str, &str)])] = &[
    (
        "General",
        &[
            ("New Conversation", "<Control>n"),
            ("Preferences", "<Control>comma"),
            ("Keyboard Shortcuts", "<Control>question"),
            ("Close Window", "<Control>w"),
            ("Quit", "<Control>q"),
        ],
    ),
    (
        "Conversations",
        &[
            ("Search Conversations", "<Control>k"),
            ("Search All Messages", "<Control><Shift>f"),
            ("Previous Conversation", "<Alt>Up"),
            ("Next Conversation", "<Alt>Down"),
            ("Previous Unread Conversation", "<Alt><Shift>Up"),
            ("Next Unread Conversation", "<Alt><Shift>Down"),
        ],
    ),
    (
        "In a Conversation",
        &[
            ("Find in Conversation", "<Control>f"),
            ("Conversation Details", "F9"),
            ("Send", "Return"),
            ("New Line", "<Shift>Return"),
            ("Edit Your Last Message", "Up"),
            ("Cancel Reply or Edit", "Escape"),
            ("Attach File", "<Control>o"),
            ("Insert Emoji", "<Control>period"),
        ],
    ),
    (
        "In a Call",
        &[
            ("Join (Before Joining)", "Return"),
            ("Mute or Unmute", "m"),
            ("Push to Talk (Hold)", "space"),
            ("Camera On or Off", "v"),
            ("Raise or Lower Hand", "r"),
            ("Full Screen", "F11"),
        ],
    ),
    (
        "Call Layout",
        &[
            ("Grid or Speaker View", "l"),
            ("Pin or Unpin Who Speaks", "p"),
            ("Next Shared Screen", "s"),
            ("Back to the Layout", "Escape"),
            ("Previous Page", "Page_Up"),
            ("Next Page", "Page_Down"),
            ("Zoom a Shared Screen In or Out", "<Control>plus <Control>minus"),
            ("Fit a Shared Screen", "<Control>0"),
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
        let section = adw::ShortcutsSection::new(Some(title));
        for (description, accelerator) in *shortcuts {
            section.add(adw::ShortcutsItem::new(description, accelerator));
        }
        dialog.add(section);
    }
    dialog.present(Some(parent));
}
