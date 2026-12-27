// What the app and its share extension share (check.py, `share`): the share URL made and read back, nothing but a
// plain id taken from it; the field's first text from a shared text and link; the list of conversations keyed by
// account and token, filtered as typed; and a share's description read back.

import Foundation
import UniformTypeIdentifiers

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

        // A picture's own address shared with it is left out; a page's is kept with a file.
        let picture = URL(string: "https://upload.wikimedia.org/wikipedia/commons/a/a9/Example.jpg?utm_source=x")!
        expect(ShareFiles.prefill(text: nil, link: picture, files: true), "", "a picture's address with the picture")
        expect(ShareFiles.prefill(text: nil, link: link, files: true), "https://example.com/page", "a page's address with a file")
        expect(ShareFiles.pictureName(link: picture, suggested: "image", type: .jpeg), "Example.jpg", "a picture named by its address")
        expect(ShareFiles.pictureName(link: nil, suggested: "image", type: .png), "image.png", "the app's name with its type's extension")
        expect(ShareFiles.pictureName(link: link, suggested: nil, type: .jpeg), "Picture.jpeg", "no name: Picture")
        expect(ShareFiles.fileName("dated.jpeg", suggested: "Odense C"), "Odense C.jpeg", "the app's name for a file, with its extension")
        expect(ShareFiles.fileName("notes.txt", suggested: nil), "notes.txt", "a file's own name")
        expect(ShareFiles.fileName("notes.txt", suggested: "a/b"), "notes.txt", "a name with a slash is not taken")

        // Pictures beside the list, by account and token.
        let root = URL(fileURLWithPath: "/tmp/Share", isDirectory: true)
        expect(ShareFiles.picture(root, ConversationRef(account: "ann@example.com/nc", token: "t1"))?.path(percentEncoded: false),
               "/tmp/Share/Pictures/ann%40example%2Ecom%2Fnc/t1.png", "a picture's file")
        expect(ShareFiles.picture(root, ConversationRef(account: "ann@a", token: "../x")), nil, "a token with a path")
        let dark = ShareFiles.picture(root, ConversationRef(account: "ann@a", token: "t1"), dark: true)!
        expect(dark.lastPathComponent, "t1-dark.png", "dark mode's picture")
        expect(ShareFiles.token(ofPicture: dark), "t1", "the token of dark mode's picture")
        expect(ShareFiles.token(ofPicture: root.appending(path: "t1.png")), "t1", "the token of a picture")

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
        expect(targets.accountName(ConversationRef(account: "ann@b", token: "t1")), "Ann at B", "the account's name beside a row")
        expect(ShareTargets(accounts: [targets.accounts[0]]).accountName(ConversationRef(account: "ann@a", token: "t1")), nil,
               "no account's name with one account")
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
