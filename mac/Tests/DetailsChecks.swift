// The details inspector's bridge as the inspector calls it (check.py, `details`): its choices in the core's order and
// words, the permissions' bits, and an account not yet connected, which has no details to show and changes nothing.
// The inspector against a server is checked in the app on the test VM (the mac-test-vm skill).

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

final class Ignore: AccountListener {
    func event(event: AccountEvent) {}
}

@main
struct DetailsChecks {
    static func main() async {
        expect(levelChoices().map(\.title) == ["All Messages", "Mentions Only", "Off"], "the notification levels: \(levelChoices().map(\.title))")
        expect(levelChoices().map(\.level) == [.allMessages, .mentionsOnly, .off], "each level sets its own")
        expect(expirationChoices().map(\.seconds) == [0, 3600, 28_800, 86_400, 604_800, 2_419_200], "Message Expiration's choices")
        expect(expirationChoices().first?.title == "Off" && expirationChoices()[1].title == "1 hour", "in the core's words")
        expect(openToChoices().map(\.openTo) == [.noOne, .users, .everyone], "Open Conversation's choices")
        expect(permissionChoices().count == 7 && permissionChoices().first?.title == "Start a Call", "the permissions' switches")
        let chat = permissionChoices().last?.bit ?? 0
        expect(toggledPermissions(current: 0, bit: chat, on: true) == chat, "a switch turned on adds its bit")
        expect(toggledPermissions(current: chat, bit: chat, on: true) == nil, "nothing changed, nothing sent")

        let root = FileManager.default.temporaryDirectory.appending(path: "vox-details-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let account = Account(paths: paths, listener: Ignore(), keeper: NoKeeper())
        expect(account.conversationDetails(token: "abc") == nil, "not connected, no details")
        for (what, call) in [
            ("a change", { _ = try await account.changeDetails(token: "abc", change: .readOnly(on: true)) }),
            ("the participants", { _ = try await account.participants(token: "abc") }),
            ("the shared items", { _ = try await account.sharedOverview(token: "abc") }),
            ("Add People", { _ = try await account.peoplePicker(token: "abc") }),
            ("deleting", { try await account.deleteConversation(token: "abc") }),
        ] as [(String, () async throws -> Void)] {
            do {
                try await call()
                expect(false, "\(what) needs a session")
            } catch {
                expect(error is BridgeError && !error.localizedDescription.isEmpty, "\(what) fails in words: \(error.localizedDescription)")
            }
        }

        print(failures == 0 ? "details: all checks passed" : "details: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
