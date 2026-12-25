import AppKit
import SwiftUI
import VoxCore

/// Help > Keyboard Shortcuts (docs/mac-design.md, "The menu bar"): every key of the menu bar, by menu, as Apple's user
/// guides list them (an action, then its shortcut). Read from the menus themselves as the window opens, so the page
/// and the menus cannot disagree; a search field narrows it by the action's words.
struct KeyboardShortcutsView: View {
    @State private var menus: [ShortcutMenu] = []
    @State private var search = ""

    var body: some View {
        let shown = filtered
        List {
            ForEach(shown) { menu in
                Section(menu.title) {
                    ForEach(menu.items) { item in
                        HStack {
                            Text(item.path)
                            Spacer()
                            Text(item.key)
                                .font(.body.monospaced())
                                .foregroundStyle(.secondary)
                        }
                        .accessibilityElement(children: .ignore)
                        .accessibilityLabel("\(item.path), \(keyInWords(key: item.key))")
                    }
                }
            }
        }
        .overlay {
            if shown.isEmpty && !search.isEmpty {
                ContentUnavailableView.search(text: search)
            }
        }
        .searchable(text: $search, placement: .toolbar, prompt: tr("Search Shortcuts", comment: "The Keyboard Shortcuts window's search field, empty."))
        .frame(minWidth: 420, minHeight: 360)
        .onAppear { menus = ShortcutMenu.read(NSApp.mainMenu) }
    }

    private var filtered: [ShortcutMenu] {
        let term = search.trimmingCharacters(in: .whitespaces)
        guard !term.isEmpty else { return menus }
        return menus.compactMap { menu in
            let items = menu.items.filter { $0.path.localizedCaseInsensitiveContains(term) || menu.title.localizedCaseInsensitiveContains(term) }
            return items.isEmpty ? nil : ShortcutMenu(title: menu.title, items: items)
        }
    }
}

/// One menu of the menu bar and its items that have a key, submenus' items under their submenu's name.
struct ShortcutMenu: Identifiable {
    struct Item: Identifiable {
        let path: String
        let key: String
        var id: String { path + key }
    }

    let title: String
    let items: [Item]
    var id: String { title }

    @MainActor static func read(_ bar: NSMenu?) -> [ShortcutMenu] {
        guard let bar else { return [] }
        return bar.items.compactMap { top in
            guard let menu = top.submenu else { return nil }
            var items: [Item] = []
            collect(menu, prefix: "", into: &items)
            // The app menu's title is the app's name.
            let title = top === bar.items.first ? (Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String ?? top.title) : top.title
            return items.isEmpty ? nil : ShortcutMenu(title: title, items: items)
        }
    }

    @MainActor private static func collect(_ menu: NSMenu, prefix: String, into items: inout [Item]) {
        var seen = Set<String>()
        // Not the Services menu (other apps' keys) or an alternate shown only while Option is held.
        for item in menu.items where !item.isSeparatorItem && !item.isHidden && !item.isAlternate {
            if let submenu = item.submenu {
                if submenu === NSApp.servicesMenu { continue }
                collect(submenu, prefix: prefix + item.title + " › ", into: &items)
                continue
            }
            guard let key = glyphs(item), !item.title.isEmpty, seen.insert(item.title + key).inserted else { continue }
            items.append(Item(path: prefix + item.title, key: key))
        }
    }

    /// The item's key as the menus draw it: "⇧⌘U", "⌃⇥", "⌥⌘↓", "fn F".
    static func glyphs(_ item: NSMenuItem) -> String? {
        let equivalent = item.keyEquivalent
        guard !equivalent.isEmpty else { return nil }
        var modifiers = item.keyEquivalentModifierMask
        var key: String
        switch equivalent {
        case "\u{8}", "\u{7F}": key = "⌫"
        case "\t", "\u{19}": key = "⇥"
        case "\r": key = "↩"
        case "\u{1B}": key = "⎋"
        case " ": key = tr("Space", comment: "The space bar, as a key in the Keyboard Shortcuts window.")
        case String(Character(UnicodeScalar(NSUpArrowFunctionKey)!)): key = "↑"
        case String(Character(UnicodeScalar(NSDownArrowFunctionKey)!)): key = "↓"
        case String(Character(UnicodeScalar(NSLeftArrowFunctionKey)!)): key = "←"
        case String(Character(UnicodeScalar(NSRightArrowFunctionKey)!)): key = "→"
        default:
            // An upper-case letter is the key with Shift, as AppKit reads it.
            if equivalent != equivalent.lowercased() { modifiers.insert(.shift) }
            key = equivalent.uppercased()
        }
        // The Globe key (fn), as View > Enter Full Screen has it: drawn as the key's own name, which every keyboard
        // prints on it.
        var text = modifiers.contains(.function) ? "fn " : ""
        if modifiers.contains(.control) { text += "⌃" }
        if modifiers.contains(.option) { text += "⌥" }
        if modifiers.contains(.shift) { text += "⇧" }
        if modifiers.contains(.command) { text += "⌘" }
        return text + key
    }
}
