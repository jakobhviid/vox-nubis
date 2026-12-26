// More than one account as the app calls the bridge (check.py, `accounts`): one `VoxApp`, accounts made in it, the
// labels and their words, an account's settings, the filter and New Conversation's account. Two accounts against
// servers are checked in the app on the test VM (the mac-test-vm skill).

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
struct AccountsChecks {
    static func main() async {
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-accounts-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let app = VoxApp(paths: paths)
        let account = Account.inApp(app: app, listener: Ignore(), keeper: NoKeeper())
        expect(account.start() == nil && app.keptAccounts().isEmpty, "nothing kept, nothing to start")
        expect(app.labels().isEmpty && app.accountFilter() == nil && app.startingAccount() == nil, "no account, no labels, no filter")

        // The words around a label are the core's.
        expect(composerPlaceholder(name: "Design review", label: "") == "Message Design review", "the placeholder with one account")
        expect(composerPlaceholder(name: "Design review", label: "Work") == "Message Design review as Work", "the placeholder with a label")
        expect(accountLabelAnd(label: "Work", line: "12:57") == "Work · 12:57", "the label before the time")
        expect(accountSpokenTime(label: "Work", time: "12:57") == "Work, 12:57", "the label said with the time")
        expect(accountTitled(title: "Design review", label: "Work") == "Design review · Work", "the call window's title")
        expect(accountAs(label: "Work", name: "Ann") == "As: Work", "New Conversation's account")
        expect(conversationToken(named: "abc ann@cloud.example") == "abc" && conversationToken(named: "abc") == "abc", "a conversation's token in its name")

        // The colours, offered in their order, the first free one first.
        let colours = labelColours()
        expect(colours.first?.key == "blue" && colours.count == 9, "nine colours, blue first: \(colours.map(\.key))")
        expect(app.offeredColour(key: "ann@cloud.example") == "blue", "with none taken, blue is offered")

        print(failures == 0 ? "accounts: all checks passed" : "accounts: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
