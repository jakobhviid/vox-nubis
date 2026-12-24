// Go To's command table and the menu bar (check.py, `palette`; docs/palette.md, "Defined once"): every command of the
// core's table on the Mac is either run by the app, with a menu item naming it and taking its title and key from the
// table, or listed as not built with its step; each Mac key reads as a SwiftUI shortcut; the commands the app runs
// all have a case in `WindowCommands.run`. Then Go To's bridge as the card calls it, signed out.

import Foundation
import SwiftUI
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

final class NoKeeper: CredentialKeeper, @unchecked Sendable {
    func save(accountKey: String, credential: Credential) throws {}
    func load(accountKey: String) throws -> Credential? { nil }
    func delete(accountKey: String) throws {}
}

final class Ignore: AccountListener {
    func event(event: AccountEvent) {}
}

/// The modifiers a `.keyboardShortcut(` line writes: ⌘ alone where it names none.
func modifiers(of line: Substring) -> EventModifiers {
    guard line.contains("modifiers") else { return .command }
    var found: EventModifiers = []
    if line.contains(".command") { found.insert(.command) }
    if line.contains(".shift") { found.insert(.shift) }
    if line.contains(".option") { found.insert(.option) }
    if line.contains(".control") { found.insert(.control) }
    return found
}

@main
struct PaletteChecks {
    static func main() async {
        let table = paletteCommands()
        let menus = (try? String(contentsOfFile: "VoxNubis/App/Commands.swift", encoding: .utf8)) ?? ""
        let runner = (try? String(contentsOfFile: "VoxNubis/App/GoTo.swift", encoding: .utf8)) ?? ""
        expect(!menus.isEmpty && !runner.isEmpty, "the sources are read from mac/")
        let runs = Set(MenuCommand.runs)
        let byName = Dictionary(table.map { ($0.name, $0) }, uniquingKeysWith: { first, _ in first })

        for name in runs { expect(byName[name] != nil, "\(name) is in the core's table for the Mac") }
        for name in MenuCommand.notBuilt.keys { expect(byName[name] != nil, "\(name), not built, is in the core's table") }

        for command in table {
            let name = command.name
            let quoted = "\"\(name)\""
            if let key = command.key {
                expect(KeyboardShortcut(menuKey: key) != nil, "\(name)'s key \(key) reads as a shortcut")
            }
            guard runs.contains(name) else {
                expect(MenuCommand.notBuilt[name] != nil, "\(name) is run by the app or listed as not built")
                continue
            }
            expect(MenuCommand.notBuilt[name] == nil, "\(name) is not both run and not built")
            expect(runner.contains("case \(quoted)") || runner.contains(", \(quoted)") , "WindowCommands.run has a case for \(name)")
            if MenuCommand.systemItems.contains(name) { continue }
            // A menu item names it for its title (`MenuCommand.title` or `itemTitle`).
            expect(menus.contains("title(\(quoted))") || menus.contains("itemTitle(\(quoted))") || menus.contains("\(quoted) : \"") || menus.contains(": \(quoted)"),
                   "\(name) has a menu item with the table's title")
            // Its key comes from the table: its own `menuKey`, or its group's where the group shares one key.
            if let key = command.key {
                let group = table.filter { $0.group != nil && $0.group == command.group && $0.key == key }.map(\.name)
                let keyed = ([name] + group).contains { menus.contains(".menuKey(\"\($0)\")") }
                expect(keyed, "\(name)'s key \(key) is its menu item's (menuKey)")
            }
        }
        // The menus carry no key of their own for a command of the table: the table's keys are taken with menuKey.
        let tableKeys = Set(table.compactMap(\.key))
        for line in menus.split(separator: "\n") where line.contains(".keyboardShortcut(") {
            let owned = tableKeys.contains { key in
                guard let shortcut = KeyboardShortcut(menuKey: key) else { return false }
                return line.contains("\"\(shortcut.key.character)\"") && shortcut.modifiers == modifiers(of: line)
            }
            expect(!owned, "a key of the table is written by hand: \(line.trimmingCharacters(in: .whitespaces))")
        }

        expect(MenuCommand.title("preferences") == "Settings…", "the Mac's title")
        expect(MenuCommand.itemTitle("notify-off") == "Off", "a submenu's item drops its menu's name")
        expect(KeyboardShortcut(menuKey: "⇧⌘U") == KeyboardShortcut("u", modifiers: [.shift, .command]), "⇧⌘U")
        expect(KeyboardShortcut(menuKey: "⌃1") == KeyboardShortcut("1", modifiers: .control), "⌃1")
        expect(KeyboardShortcut(menuKey: "⌘,") == KeyboardShortcut(",", modifiers: .command), "⌘,")
        expect(keyInWords(key: "⇧⌘K") == "Shift Command K", "a key in words")

        // The bridge's palette, signed out: nothing to find, nobody asked.
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-palette-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let account = Account(paths: paths, listener: Ignore(), keeper: NoKeeper())
        let palette = account.palette()
        palette.open(context: PaletteContext(open: nil, window: .main, commands: MenuCommand.runs, call: nil))
        let results = palette.query(text: "design")
        expect(results.rows.isEmpty && !results.askServer, "signed out, nothing")
        let page = palette.messages(text: "b", filter: .everywhere, open: nil, connected: true)
        expect(page.note?.title == "Type two letters to search" && page.note?.selectable == false, "message mode asks for two letters")
        expect(paletteSearchingRow().title == "Searching the server…", "the searching row")
        expect(paletteFilterChip(filter: .from(user: "bob", name: "Bob")) == "From: Bob", "a filter's chip")
        let people = try? await palette.serverPeople(text: "design", generation: results.generation, cancel: Cancel())
        expect(people?.isEmpty == true, "no session, nobody asked")
        account.paletteForgetAll()
        expect(FileManager.default.fileExists(atPath: root.appending(path: "data/quickpick.json").path), "Forget writes the empty store")

        print(failures == 0 ? "palette: all checks passed" : "palette: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
