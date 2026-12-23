import SwiftUI
import VoxCore

/// Go To's command table on the Mac (docs/palette.md, "Defined once"): each command's title and key come from the
/// core (`palette_commands`), and the menu bar's items name the command they are (`MenuCommand.title`, `menuKey`), so
/// a menu item, Go To's row and the key cannot disagree. `mac/check.py palette` holds the menus to the table: every
/// command the app runs has a menu item with the table's title and key, and every other command is listed in
/// `notBuilt` with the step that brings it.
enum MenuCommand {
    /// The core's table, read once.
    static let table: [String: PaletteCommand] = Dictionary(paletteCommands().map { ($0.name, $0) }, uniquingKeysWith: { first, _ in first })

    /// The commands the app runs from Go To, each with a menu item (or the system's own, `systemItems`).
    static let runs: [String] = [
        "search-messages",
        "mark-read", "mark-unread", "add-favorite", "remove-favorite",
        "notify-all", "notify-mentions", "notify-off",
        "archive", "unarchive", "copy-link", "open-in-browser", "open-in-new-window",
        "attach-file", "leave-conversation",
        "status-online", "status-away", "status-busy", "status-dnd", "status-invisible", "status-message",
        "preferences",
        "go-to-sidebar", "go-to-messages", "go-to-message-field",
    ]

    /// Commands whose menu item is the system's: Settings… (⌘,), which SwiftUI's `Settings` scene puts in the app menu.
    static let systemItems: Set<String> = ["preferences"]

    /// The table's commands the Mac does not run yet, with the step of ROADMAP.md, M3, that brings them: Go To does not
    /// offer them, and their menu items come with them.
    static let notBuilt: [String: String] = [
        "new-conversation": "8", "new-group": "8", "join-open-conversation": "8",
        "find-in-conversation": "7",
        "conversation-details": "8", "threads": "8", "scheduled-messages": "8", "breakout-rooms": "8",
        "add-people": "8", "rename-conversation": "8", "new-poll": "8", "delete-conversation": "8",
        "go-to-details": "8",
        "start-call": "12", "join-call": "12", "start-video-call": "12", "join-with-video": "12",
        "mute": "12", "unmute": "12", "camera-on": "12", "camera-off": "12", "share-screen": "12",
        "raise-hand": "12", "lower-hand": "12", "grid-view": "12", "speaker-view": "12", "show-call": "12",
        "leave-call": "12", "end-call-for-everyone": "12",
    ]

    /// A command's title on the Mac, translated.
    static func title(_ name: String) -> String { table[name]?.title ?? name }

    /// The title of an item in a submenu named by the title's first part: "Notifications: Off" shows as "Off" in
    /// Notifications.
    static func itemTitle(_ name: String) -> String {
        let title = title(name)
        guard let colon = title.range(of: ": ") else { return title }
        return String(title[colon.upperBound...])
    }

    /// A command's key as a SwiftUI shortcut.
    static func shortcut(_ name: String) -> KeyboardShortcut? {
        table[name]?.key.flatMap(KeyboardShortcut.init(menuKey:))
    }
}

extension KeyboardShortcut {
    /// A key as the Mac's menus draw it ("⇧⌘U", "⌃1", "⌘,"): the modifiers' glyphs, then the key.
    init?(menuKey: String) {
        var modifiers: EventModifiers = []
        var rest = ""
        for character in menuKey {
            switch character {
            case "⌃": modifiers.insert(.control)
            case "⌥": modifiers.insert(.option)
            case "⇧": modifiers.insert(.shift)
            case "⌘": modifiers.insert(.command)
            default: rest.append(character)
            }
        }
        guard rest.count == 1, let key = rest.lowercased().first else { return nil }
        self.init(KeyEquivalent(key), modifiers: modifiers)
    }
}

extension View {
    /// The menu item's key, from the core's table (`MenuCommand`); nothing when the command has none.
    func menuKey(_ name: String) -> some View {
        keyboardShortcut(MenuCommand.shortcut(name))
    }
}
