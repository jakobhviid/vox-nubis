//! Running in the background (docs/mac-design.md and DESIGN.md, "Running in the background"): the words of the Mac's
//! menu bar item and Linux's top bar icon and their menus. What they count and their badge are the store's
//! ([`crate::store::summary`]).

use crate::i18n::{fill, tr, tr_n};
use crate::product;

/// The menu's item that shows the main window: "Open Vox Nubis".
pub fn open_title() -> String {
    // Translators: an item of the top bar icon's menu (the menu bar icon's on the Mac) that opens the window. {app} is
    // Vox Nubis.
    fill(tr("Open {app}"), &[("app", &product::NAME)])
}

/// The menu's item that opens the newest conversation with unread messages, while there are some.
pub fn new_messages_title(conversations: usize) -> String {
    // Translators: an item of the top bar icon's menu (the menu bar icon's on the Mac), and its tooltip, while
    // conversations have unread messages that notify; the item opens the newest of them. {count} is how many
    // conversations.
    let text = tr_n("New Messages in {count} Conversation", "New Messages in {count} Conversations", conversations as u64);
    fill(text, &[("count", &conversations)])
}

/// The menu's line for the call this client is in: "Call: Design review", or with how long it has run where the menu
/// says it ("Call: Design review · 12:04", the Mac's).
pub fn call_line(name: &str, length: Option<&str>) -> String {
    match length {
        // Translators: the top bar icon's tooltip and menu while one is in a call: {name} is the conversation's name.
        None => fill(tr("Call: {name}"), &[("name", &name)]),
        // Translators: the menu bar item's line for the call one is in, on the Mac: {name} is the conversation's name,
        // {length} how long the call has run (12:04).
        Some(length) => fill(tr("Call: {name} · {length}"), &[("name", &name), ("length", &length)]),
    }
}

/// The menu's last item.
pub fn quit_title() -> String {
    // Translators: the last item of the top bar icon's menu. {app} is Vox Nubis.
    fill(tr("Quit {app}"), &[("app", &product::NAME)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_call_line_names_the_conversation_and_its_length() {
        assert_eq!(call_line("Design review", None), "Call: Design review");
        assert_eq!(call_line("Design review", Some("12:04")), "Call: Design review · 12:04");
    }

    #[test]
    fn the_menu_says_how_many() {
        assert_eq!(new_messages_title(1), "New Messages in 1 Conversation");
        assert_eq!(new_messages_title(3), "New Messages in 3 Conversations");
        assert_eq!((open_title().as_str(), quit_title().as_str()), ("Open Vox Nubis", "Quit Vox Nubis"));
    }
}
