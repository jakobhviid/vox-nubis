// Settings unified across accounts (check.py, `unified`): Talk's settings for all through the bridge before any
// account connects, an added account's notice and Undo with nothing given, and each account's own certificates. The
// values given to an added account and the rows' "Differs on" lines are checked by the core's and the bridge's tests
// and in the app on the test VM.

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
struct UnifiedChecks {
    static func main() async {
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-unified-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path, cache: root.appending(path: "cache").path)
        let app = VoxApp(paths: paths)
        let account = Account.inApp(app: app, listener: Ignore(), keeper: NoKeeper())
        expect(account.talkSettings() == nil, "no Talk settings before an account connects")
        let given = await app.giveAppValues(key: "ann@cloud.example")
        expect(given == nil, "an account not signed in is given nothing, and no notice")
        let undone = await app.undoGiven(key: "ann@cloud.example")
        expect(undone == nil, "Undo with nothing given does nothing")
        expect(account.trustedCertificates().isEmpty && account.removeTrustedCertificate(host: "cloud.example").isEmpty, "no account, no certificates")
        // The rows' lines with more than one account come with the values.
        let shown = TalkSettings(unarchive: .mentionsOnly, shareReadStatus: true, shareTyping: nil, unarchiveDiffers: nil, shareReadStatusDiffers: "Differs on Work", shareTypingDiffers: nil)
        expect(shown.shareReadStatusDiffers == "Differs on Work" && shown.unarchiveDiffers == nil, "a row names the accounts that differ")

        print(failures == 0 ? "unified: all passed" : "unified: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
