// What the person allowed agents for good (check.py, `allowances`): Settings, AI Agents lists the allowances kept in
// the settings, Take Back drops one from the file, and an Always for a confirmation that no longer waits keeps
// nothing. The sheet's Always Allow itself is checked in the app on the test VM (the mac-test-vm skill).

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
struct AllowanceChecks {
    static func main() async {
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-allowance-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let config = root.appending(path: "config")
        try? FileManager.default.createDirectory(at: config, withIntermediateDirectories: true)
        let kept = #"{"aiAgentsAllowed": [{"agent": "Claude Code", "action": "dnd"}, {"agent": "Codex", "action": "dnd"}]}"#
        try? kept.write(to: config.appending(path: "settings.json"), atomically: true, encoding: .utf8)
        let paths = AccountPaths(config: config.path, data: root.appending(path: "data").path, cache: root.appending(path: "cache").path)
        let app = VoxApp(paths: paths)
        let account = Account.inApp(app: app, listener: Ignore(), keeper: NoKeeper())

        let listed = account.mcpAllowances()
        expect(listed.map(\.agent) == ["Claude Code", "Codex"], "both allowances listed, in the order given: \(listed)")
        expect(listed.allSatisfy { $0.action == "dnd" && $0.words == "Turn On Do Not Disturb" }, "each with its action's words")

        let left = account.mcpTakeBack(agent: "Claude Code", action: "dnd")
        expect(left.map(\.agent) == ["Codex"], "Take Back drops that one alone")
        let file = (try? String(contentsOf: config.appending(path: "settings.json"), encoding: .utf8)) ?? ""
        expect(!file.contains("Claude Code") && file.contains("Codex"), "and the file keeps what is left")
        expect(account.mcpTakeBack(agent: "Claude Code", action: "dnd").count == 1, "taking it back twice changes nothing")

        // An Always for a confirmation that does not wait: no result, nothing kept.
        let answered = await account.mcpActAnswered(id: 987_654, answer: .always)
        expect(answered == nil && account.mcpAllowances().count == 1, "an Always for nothing waiting keeps nothing")

        print(failures == 0 ? "allowances: all passed" : "allowances: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
