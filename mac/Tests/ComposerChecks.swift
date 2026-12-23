// The composer's offline parts (check.py, `composer`): mentions as tokens that delete as one and send as `@id`, a
// draft's text made tokens again by the core, the mention list's word, text put in at the caret, Send Later's times,
// and the outbox's file references (a security-scoped bookmark opened again, a pasted picture written and deleted).
// The composer against a server is checked in the app on the test VM.

import AppKit
import OSLog
import VoxCore

enum Log {
    static let app = Logger(subsystem: "dev.hviid.VoxNubis", category: "checks")
}

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

@main
struct ComposerChecks {
    @MainActor
    static func main() {
        // Tokens: one character each, sent as their `@id`, read by name.
        let parts: [ComposerPart] = [.text(text: "Hi "), .mention(text: "@bob", name: "Bob Builder"), .text(text: ", see "),
                                     .mention(text: "@\"space user\"", name: "Space User"), .text(text: " now")]
        let stored = ComposerText.attributed(parts)
        expect(stored.length == ("Hi , see  now" as NSString).length + 2, "a token is one character: \(stored.length)")
        expect(ComposerText.parts(stored) == parts, "the parts come back from the field: \(ComposerText.parts(stored))")
        expect(ComposerText.sentText(stored) == "Hi @bob, see @\"space user\" now", "sent as @id: \(ComposerText.sentText(stored))")
        expect(ComposerText.readable(stored) == "Hi @Bob Builder, see @Space User now", "read by name: \(ComposerText.readable(stored))")
        if let token = stored.attribute(.attachment, at: 3, effectiveRange: nil) as? MentionAttachment {
            expect(token.image != nil && token.bounds.width > 20, "the token is drawn: \(token.bounds)")
        } else {
            expect(false, "the token is an attachment")
        }
        // Deleting the token deletes all of it.
        let edited = NSMutableAttributedString(attributedString: stored)
        edited.deleteCharacters(in: NSRange(location: 3, length: 1))
        expect(ComposerText.sentText(edited) == "Hi , see @\"space user\" now", "a token deletes as one: \(ComposerText.sentText(edited))")

        // A draft's text becomes tokens again by the mentions it kept (the core's rule).
        let kept = composerParts(text: "Hi @bob, mail@bob.com @bobby", mentions: [.mention(text: "@bob", name: "Bob Builder")])
        expect(kept == [.text(text: "Hi "), .mention(text: "@bob", name: "Bob Builder"), .text(text: ", mail@bob.com @bobby")], "a draft's tokens: \(kept)")
        expect(composerText(parts: parts) == ComposerText.sentText(stored), "the core and the field agree on the text")

        // The mention list's word, and text put in at the caret.
        expect(mentionQuery(beforeCaret: "Hello @al") == "al", "the word after @")
        expect(mentionQuery(beforeCaret: "mail@al") == nil, "no list inside a word")
        expect(spacedText(before: "o", text: "https://example.com") == " https://example.com", "a space before a dropped link")
        expect(spacedText(before: nil, text: "x") == "x", "none at the start")

        // Send Later's times.
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = TimeZone(identifier: "Europe/Copenhagen")!
        let now = calendar.date(from: DateComponents(year: 2026, month: 12, day: 23, hour: 22, minute: 40))!
        let nine = SendLater.tomorrowAtNine(from: now, calendar: calendar)
        let parts9 = calendar.dateComponents([.day, .hour, .minute], from: nine)
        expect(parts9.day == 24 && parts9.hour == 9 && parts9.minute == 0, "tomorrow at 9:00: \(parts9)")
        expect(SendLater.inAnHour(from: now).timeIntervalSince(now) == 3600, "in an hour")

        // The outbox's references: a bookmark opens again at the file; the app's own picture goes once sent.
        let folder = FileManager.default.temporaryDirectory.appending(path: "vox-composer-check-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let file = folder.appending(path: "Report one.pdf")
        try? Data("%PDF".utf8).write(to: file)
        if let reference = OutgoingFiles.reference(for: file) {
            expect(reference.hasPrefix("bookmark:"), "a chosen file is kept as a bookmark")
            let path = try? OutgoingFiles.shared.openFile(reference: reference)
            expect(path.map { URL(fileURLWithPath: $0).resolvingSymlinksInPath() } == file.resolvingSymlinksInPath(), "the bookmark opens the file: \(path ?? "none")")
            OutgoingFiles.shared.releaseFile(reference: reference)
        } else {
            expect(false, "a bookmark for a chosen file")
        }
        let image = NSImage(size: NSSize(width: 8, height: 8), flipped: false) { rect in
            NSColor.systemBlue.setFill()
            rect.fill()
            return true
        }
        if let own = OutgoingFiles.write(image: image), let reference = OutgoingFiles.reference(for: own) {
            expect(reference.hasPrefix("own:") && own.lastPathComponent == "Picture.png", "a pasted picture is the app's own: \(reference)")
            expect((try? OutgoingFiles.shared.openFile(reference: reference)) == own.path(percentEncoded: false), "it opens by its path")
            OutgoingFiles.shared.fileSent(reference: reference)
            expect(!FileManager.default.fileExists(atPath: own.deletingLastPathComponent().path(percentEncoded: false)), "sent, it is deleted with its folder")
        } else {
            expect(false, "a pasted picture written")
        }
        try? FileManager.default.removeItem(at: folder)

        print(failures == 0 ? "composer checks passed" : "\(failures) composer checks failed")
        exit(failures == 0 ? 0 : 1)
    }
}
