// What macOS is told of a conversation (check.py, `system`): Spotlight's identifiers and Handoff's user info name it
// by its account and its token, read back whole whatever the account's server path; and what the app is opened with,
// split into files to send and the app's own URLs.

import Foundation

nonisolated(unsafe) var failures = 0
func expect<T: Equatable>(_ actual: T, _ expected: T, _ what: String) {
    if actual != expected {
        failures += 1
        print("FAIL: \(what): \(actual), not \(expected)")
    }
}

@main
struct SystemChecks {
    static func main() {
        let plain = ConversationRef(account: "ann@cloud.example.com", token: "abc123")
        expect(plain.identifier, "conversation/abc123/ann@cloud.example.com", "an identifier")
        expect(ConversationRef(identifier: plain.identifier), plain, "an identifier read back")

        // A server under a path: the account's key has slashes of its own.
        let pathed = ConversationRef(account: "ann@example.com/nextcloud/sub", token: "t0k3n")
        expect(ConversationRef(identifier: pathed.identifier), pathed, "an account under a path, read back")
        expect(ConversationRef(identifier: "conversation/abc123/"), nil, "no account")
        expect(ConversationRef(identifier: "conversation//ann@x"), nil, "no token")
        expect(ConversationRef(identifier: "message/abc123/ann@x"), nil, "not a conversation")

        // The same token on two accounts is two conversations.
        expect(ConversationRef(account: "ann@a", token: "t") == ConversationRef(account: "ann@b", token: "t"), false, "two accounts")

        expect(ConversationRef(userInfo: plain.userInfo), plain, "Handoff's user info read back")
        expect(ConversationRef(userInfo: ["token": "abc123"]), nil, "user info without the account")
        expect(ConversationRef(userInfo: nil), nil, "no user info")

        let file = URL(fileURLWithPath: "/tmp/notes.pdf")
        let folder = URL(fileURLWithPath: "/tmp/folder", isDirectory: true)
        let helper = URL(string: "vox-nubis://launched-at-login")!
        let (files, others) = OpenedURLs.split([file, folder, helper])
        expect(files, [file], "the files to send: no folder")
        expect(others, [helper], "the app's own URLs")

        if failures > 0 { exit(1) }
        print("system: all passed")
    }
}
