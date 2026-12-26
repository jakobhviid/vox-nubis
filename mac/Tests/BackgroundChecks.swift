// Running in the background (check.py, `background`): the bridge's view of the menu bar item and the Dock badge
// before signing in, with the menu's words from the core, and an image in the asset catalog for each badge, in the
// menu bar's colour (a template) and in blue (`MenuBarItem.icon`, made by `mac/menu-bar-icons.sh`).

import Foundation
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

final class NoListener: AccountListener {
    func event(event: AccountEvent) {}
}

@main
struct BackgroundChecks {
    static func main() {
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-background-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let account = Account(paths: paths, listener: NoListener(), keeper: NoKeeper())
        let view = account.background()
        expect(view.unreadConversations == 0 && view.firstUnread == nil && view.badge == MenuBarBadge.none, "nothing unread before signing in: \(view)")
        expect(view.openTitle == "Open Vox Nubis" && view.quitTitle == "Quit Vox Nubis", "the menu's words: \(view.openTitle), \(view.quitTitle)")
        expect(view.newMessagesTitle.isEmpty, "no New Messages item without unread messages")
        expect(view.ringing == nil && view.call == nil, "no call rings or is on before signing in")
        expect(backgroundCallLine(name: "Design review", seconds: 724) == "Call: Design review · 12:04", "the call's line: \(backgroundCallLine(name: "Design review", seconds: 724))")
        expect(backgroundCallLine(name: "Design review", seconds: nil) == "Call: Design review", "the call's line before it connects")

        // An image for each badge, both ways, at 1x and 2x, the symbolic ones templates.
        let assets = URL(fileURLWithPath: "VoxNubis/Assets.xcassets")
        for state in ["", "Unread", "Call", "Ringing"] {
            for (style, intent) in [("Cloud", "template"), ("Colour", "original")] {
                let name = "MenuBar\(style)\(state)"
                let set = assets.appending(path: "\(name).imageset")
                let contents = (try? String(contentsOf: set.appending(path: "Contents.json"), encoding: .utf8)) ?? ""
                expect(contents.contains("\"template-rendering-intent\" : \"\(intent)\""), "\(name) is \(intent)")
                for file in ["\(name).png", "\(name)@2x.png"] {
                    expect(FileManager.default.fileExists(atPath: set.appending(path: file).path), "\(file) is in the asset catalog")
                }
            }
        }
        let item = (try? String(contentsOfFile: "VoxNubis/Views/MenuBarItem.swift", encoding: .utf8)) ?? ""
        expect(item.contains("\"MenuBar\" + (colour ? \"Colour\" : \"Cloud\") + state"), "the menu bar item names its images as the catalog does")

        print(failures == 0 ? "background: all checks passed" : "background: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
