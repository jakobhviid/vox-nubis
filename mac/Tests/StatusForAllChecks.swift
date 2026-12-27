// One status for all accounts as the foot shows it (check.py, `status-for-all`): the account the foot speaks for, the
// line naming the accounts whose status differs and those to sign in to again, and In a Call on Every Account on by default in the settings. The
// statuses set on the servers during a call are checked by the core's tests and in the app on the test VM.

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

func part(_ label: String, _ status: Status?, takesPart: Bool = true, message: String? = nil, needsSignIn: Bool = false) -> StatusPart {
    StatusPart(label: label, takesPart: takesPart, connected: !needsSignIn, offered: true, status: status, message: message, needsSignIn: needsSignIn)
}

@main
struct StatusForAllChecks {
    static func main() {
        let alike = ownStatusForAll(parts: [part("Home", .online), part("Work", .online)])
        expect(alike.shown == 0 && alike.line == "Online", "all alike: the status alone: \(alike)")
        let differ = ownStatusForAll(parts: [part("Home", .online, message: "At my desk"), part("Work", .away, takesPart: false)])
        expect(differ.line == "Online · At my desk · Work: Away", "the account that differs, by its label: \(differ.line)")
        let firstOwn = ownStatusForAll(parts: [part("Home", .doNotDisturb, takesPart: false), part("Work", .busy)])
        expect(firstOwn.shown == 1 && firstOwn.line == "Busy · Home: Do Not Disturb", "the foot speaks for the first that takes part: \(firstOwn)")
        let quiet = ownStatusForAll(parts: [part("Home", .away), StatusPart(label: "Work", takesPart: false, connected: true, offered: false, status: nil, message: nil, needsSignIn: false)])
        expect(quiet.line == "Away", "a server without statuses says nothing: \(quiet.line)")
        // The primary signed out by its server, as the foot builds it (it takes no part): the next speaks, and names it.
        let out = ownStatusForAll(parts: [part("Home", .online, takesPart: false, needsSignIn: true), part("Work", .online)])
        expect(out.shown == 1 && out.line == "Online · Home needs signing in again", "an account to sign in to again is named: \(out)")

        // In a Call on Every Account: on by default, kept as changed.
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-status-for-all-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path, cache: root.appending(path: "cache").path)
        let app = VoxApp(paths: paths)
        let account = Account.inApp(app: app, listener: Ignore(), keeper: NoKeeper())
        var settings = account.settings()
        expect(settings.inCallForAll, "on by default")
        settings.inCallForAll = false
        expect(account.saveSettings(settings: settings) && !account.settings().inCallForAll, "kept off once turned off")

        print(failures == 0 ? "status-for-all: all passed" : "status-for-all: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
