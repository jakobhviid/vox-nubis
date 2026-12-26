// What the app and its share extension share (check.py, `share`): the share URL made and read back, nothing but a
// plain id taken from it; the field's first text from a shared text and link; the list of conversations keyed by
// account and token, filtered as typed; and a share's description read back.

import Foundation

nonisolated(unsafe) var failures = 0
func expect<T: Equatable>(_ actual: T, _ expected: T, _ what: String) {
    if actual != expected {
        failures += 1
        print("FAIL: \(what): \(actual), not \(expected)")
    }
}

@main
struct ShareChecks {
    static func main() {
        let url = ShareFiles.url(scheme: "vox-nubis-dev", id: "ABC-123")!
        expect(url.absoluteString, "vox-nubis-dev://share?id=ABC-123", "the share URL")
        expect(ShareFiles.id(in: url), "ABC-123", "its id read back")
        expect(ShareFiles.id(in: URL(string: "vox-nubis://share?id=../../etc")!), nil, "an id with a path")
        expect(ShareFiles.id(in: URL(string: "vox-nubis://launched-at-login")!), nil, "the login item's URL")
        expect(ShareFiles.id(in: URL(string: "vox-nubis://share")!), nil, "no id")

        let link = URL(string: "https://example.com/page")!
        expect(ShareFiles.prefill(text: "A page", link: link), "A page\nhttps://example.com/page", "a title and its link")
        expect(ShareFiles.prefill(text: "See https://example.com/page", link: link), "See https://example.com/page", "a text that holds the link")
        expect(ShareFiles.prefill(text: nil, link: link), "https://example.com/page", "a link alone")
        expect(ShareFiles.prefill(text: "  words \n", link: nil), "words", "text alone, trimmed")
        expect(ShareFiles.text("  \n "), "", "only spaces send no text")

        let targets = ShareTargets(accounts: [
            .init(account: "ann@a", name: "Ann", conversations: [
                .init(token: "t1", name: "Design Review", kind: "group", files: true),
                .init(token: "t2", name: "Renée", kind: "oneToOne", files: false),
            ]),
            .init(account: "ann@b", name: "Ann at B", conversations: [.init(token: "t1", name: "Design team", kind: "group", files: true)]),
        ])
        expect(targets.all.map(\.ref), [ConversationRef(account: "ann@a", token: "t1"), ConversationRef(account: "ann@a", token: "t2"),
                                         ConversationRef(account: "ann@b", token: "t1")], "every conversation with its account")
        expect(targets.matching("design").map(\.ref.account), ["ann@a", "ann@b"], "the same token on two accounts, both found")
        expect(targets.matching("renee").map(\.conversation.token), ["t2"], "accents ignored")
        expect(targets.matching("review design").count, 1, "every word")
        let decoded = try! JSONDecoder().decode(ShareTargets.self, from: try! JSONEncoder().encode(targets))
        expect(decoded, targets, "the list read back")

        let item = ShareItem(ref: ConversationRef(account: "ann@a", token: "t1"), text: "Hello", files: ["a.pdf"])
        let back = try! JSONDecoder().decode(ShareItem.self, from: try! JSONEncoder().encode(item))
        expect(back, item, "a share read back")
        expect(back.ref, ConversationRef(account: "ann@a", token: "t1"), "its conversation")

        if failures > 0 { exit(1) }
        print("share: all passed")
    }
}
