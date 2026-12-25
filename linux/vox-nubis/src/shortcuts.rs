//! The keyboard shortcuts (DESIGN.md, "Keyboard shortcuts"), listed in libadwaita's shortcuts dialog (Ctrl+?): GNOME's
//! conventions where there are some, Talk's own in a call, and what chat apps share for moving between conversations.
//! Go To's commands take their names and keys from its table (`vox_core::palette::commands`), as the accelerators do,
//! so the dialog, Go To's rows and the keys never disagree.

use adw::prelude::*;
use vox_core::i18n::{to_translate, tr};
use vox_core::composer::Emphasis;
use vox_core::palette::commands;

/// A shortcut in the dialog: one of Go To's commands, by name (its title and Linux key from the table), or a key of
/// its own, with what it does.
enum Item {
    Command(&'static str),
    Key(&'static str, &'static str),
}

use Item::{Command, Key};

/// The message field's keys for emphasis (DESIGN.md, "Keyboard shortcuts"): GNOME's text editors' Ctrl+B and Ctrl+I,
/// and Ctrl+Shift+X for struck text, the Mac's ⇧⌘X and Slack's and Telegram's key, which neither GNOME, GTK's text
/// view nor the window takes. The composer's own (`ConversationView::emphasize`), not Go To's: the palette's table
/// leaves the composer's keys out (docs/palette.md, section 3).
const BOLD: &str = "<Control>b";
const ITALIC: &str = "<Control>i";
const STRIKETHROUGH: &str = "<Control><Shift>x";
pub const EMPHASIS: [(&str, Emphasis); 3] = [(BOLD, Emphasis::Bold), (ITALIC, Emphasis::Italic), (STRIKETHROUGH, Emphasis::Strikethrough)];

/// Each section's shortcuts: its title, then its items.
// Translators: the keyboard shortcuts dialog: its sections' titles and what each key does.
const SECTIONS: &[(&str, &[Item])] = &[
    (
        to_translate("General"),
        &[
            Key(to_translate("Go To"), "<Control>k"),
            Command("new-conversation"),
            Command("preferences"),
            Command("keyboard-shortcuts"),
            Command("go-to-sidebar"),
            Command("go-to-messages"),
            Command("go-to-message-field"),
            Command("go-to-details"),
            // Translators: an area is a part of the window the keyboard moves between with F6: the conversation list,
            // the messages, the message field and the details.
            Key(to_translate("Next Area"), "F6"),
            Key(to_translate("Previous Area"), "<Shift>F6"),
            Key(to_translate("Close Window"), "<Control>w"),
            Key(to_translate("Quit"), "<Control>q"),
        ],
    ),
    (
        to_translate("In Go To"),
        &[
            Key(to_translate("Actions on the Selected Row"), "Tab Right"),
            Key(to_translate("Back to the Results"), "<Shift>Tab Left"),
            Key(to_translate("Forget a Row Shown Before Typing"), "<Control>Delete"),
            Key(to_translate("From Messages Back to Go To"), "BackSpace"),
        ],
    ),
    (
        to_translate("Conversations"),
        &[
            Command("search-messages"),
            Key(to_translate("Previous Conversation"), "<Alt>Up"),
            Key(to_translate("Next Conversation"), "<Alt>Down"),
            Key(to_translate("Previous Unread Conversation"), "<Alt><Shift>Up"),
            Key(to_translate("Next Unread Conversation"), "<Alt><Shift>Down"),
        ],
    ),
    (
        to_translate("In a Conversation"),
        &[
            Command("find-in-conversation"),
            Command("conversation-details"),
            Key(to_translate("Go to Message Field"), "<Control>l"),
            Key(to_translate("From the Messages to the Message Field"), "Escape"),
            Key(to_translate("Send"), "Return"),
            Key(to_translate("New Line"), "<Shift>Return"),
            Key(to_translate("Edit Your Last Message"), "Up"),
            Key(to_translate("Cancel Reply or Edit"), "Escape"),
            Command("attach-file"),
            Key(to_translate("Insert Emoji"), "<Control>period"),
            // Translators: keys in the message field that mark the selected text bold, italic or struck through.
            Key(to_translate("Bold"), BOLD),
            Key(to_translate("Italic"), ITALIC),
            Key(to_translate("Strikethrough"), STRIKETHROUGH),
        ],
    ),
    (
        to_translate("In a Call"),
        &[
            Key(to_translate("Join (Before Joining)"), "Return"),
            Key(to_translate("Mute or Unmute"), "m"),
            Key(to_translate("Push to Talk (Hold)"), "space"),
            Key(to_translate("Camera On or Off"), "v"),
            Key(to_translate("Raise or Lower Hand"), "r"),
            Key(to_translate("Show or Hide the Chat"), "F9"),
            Key(to_translate("Full Screen"), "F11"),
        ],
    ),
    (
        to_translate("Call Layout"),
        &[
            Key(to_translate("Grid or Speaker View"), "l"),
            Key(to_translate("Pin or Unpin Who Speaks"), "p"),
            Key(to_translate("Next Shared Screen"), "s"),
            Key(to_translate("Back to the Layout"), "Escape"),
            Key(to_translate("Previous Page"), "Page_Up"),
            Key(to_translate("Next Page"), "Page_Down"),
            Key(to_translate("Zoom a Shared Screen In or Out"), "<Control>plus <Control>minus"),
            Key(to_translate("Fit a Shared Screen"), "<Control>0"),
        ],
    ),
];

/// The window's action for each of Go To's commands that has a Linux key and is the window's (the call window's single
/// keys are its own).
pub fn action(command: &str) -> Option<&'static str> {
    Some(match command {
        "new-conversation" => "app.new-conversation",
        "search-messages" => "app.search-messages",
        "find-in-conversation" => "app.find",
        "attach-file" => "app.attach",
        "preferences" => "app.preferences",
        "keyboard-shortcuts" => "app.shortcuts",
        _ => return None,
    })
}

/// The app-wide shortcuts that are not Go To's commands, set on the application's actions. Ctrl+Shift+F opens
/// message search too, quietly (docs/palette.md, "Opening"), and is not listed.
pub const ACCELERATORS: &[(&str, &[&str])] = &[
    ("app.go-to", &["<Control>k"]),
    ("app.search-all", &["<Control><Shift>f"]),
    ("app.previous-conversation", &["<Alt>Up"]),
    ("app.next-conversation", &["<Alt>Down"]),
    ("app.previous-unread", &["<Alt><Shift>Up"]),
    ("app.next-unread", &["<Alt><Shift>Down"]),
];

/// Every accelerator: Go To's commands' from the table, then the rest.
pub fn accelerators() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut all: Vec<(&'static str, Vec<&'static str>)> = commands::linux_accelerators(action).into_iter().map(|(action, key)| (action, vec![key])).collect();
    all.extend(ACCELERATORS.iter().map(|(action, keys)| (*action, keys.to_vec())));
    all
}

/// The shortcuts dialog.
pub fn show(parent: &impl IsA<gtk::Widget>) {
    let dialog = adw::ShortcutsDialog::new();
    for (title, shortcuts) in SECTIONS {
        let section = adw::ShortcutsSection::new(Some(tr(title)));
        for item in *shortcuts {
            let (title, accelerator) = match item {
                Command(name) => {
                    let Some(definition) = commands::definition(name) else { continue };
                    let Some(key) = definition.linux else { continue };
                    // A menu's "…" says a dialog follows; a list of keys has no use for it.
                    (tr(definition.title).trim_end_matches('…').to_string(), key)
                }
                Key(description, accelerator) => (tr(description).to_string(), *accelerator),
            };
            section.add(adw::ShortcutsItem::new(&title, accelerator));
        }
        dialog.add(section);
    }
    dialog.present(Some(parent));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_command_listed_has_a_linux_key_and_every_window_key_an_accelerator() {
        for (_, items) in SECTIONS {
            for item in *items {
                if let Command(name) = item {
                    let definition = commands::definition(name).unwrap_or_else(|| panic!("{name} is in the table"));
                    assert!(definition.linux.is_some(), "{name} has a Linux key");
                }
            }
        }
        let all = accelerators();
        for action in ["app.new-conversation", "app.find", "app.attach", "app.preferences", "app.shortcuts", "app.search-messages", "app.go-to"] {
            assert!(all.iter().any(|(named, _)| *named == action), "{action}");
        }
        assert!(all.iter().any(|(action, keys)| *action == "app.search-messages" && keys == &["<Control><Shift>k"]));
    }
}
