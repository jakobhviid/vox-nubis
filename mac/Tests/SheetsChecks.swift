// Step 8's sheets as the app calls the bridge (check.py, `sheets`): New Conversation, Join Open Conversation, Forward…'s
// targets, Scheduled Messages and the conversation's picture, on an account not yet connected, which fails each in
// words and changes nothing; Send Later's and Remind Me's times from the core in the clock's zone (`LocalClock`); and
// the refusals the core gives before the server is asked. The sheets against a server are checked in the app on the
// test VM (the mac-test-vm skill).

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

/// A clock in a zone of the check's choosing, as `SystemClock` is in the system's.
final class ZoneClock: LocalClock, @unchecked Sendable {
    let zone: TimeZone
    init(_ zone: TimeZone) { self.zone = zone }
    func offsetAt(at: Int64) -> Int32 { Int32(zone.secondsFromGMT(for: Date(timeIntervalSince1970: TimeInterval(at)))) }
}

@main
struct SheetsChecks {
    static func main() async {
        // Send Later's and Remind Me's times: the core's, from now, in the clock's zone (`laterTimes`).
        for zone in ["Europe/Copenhagen", "Pacific/Auckland", "America/Los_Angeles"] {
            var calendar = Calendar(identifier: .gregorian)
            calendar.timeZone = TimeZone(identifier: zone)!
            let now = Date()
            let times = laterTimes(clock: ZoneClock(calendar.timeZone))
            let tomorrow = calendar.dateComponents([.day, .hour, .minute, .second], from: Later.date(times.tomorrowMorning))
            let expected = calendar.dateComponents([.day], from: calendar.date(byAdding: .day, value: 1, to: now)!)
            expect(tomorrow.day == expected.day && tomorrow.hour == 9 && tomorrow.minute == 0 && tomorrow.second == 0,
                   "tomorrow at 9:00 in \(zone): \(tomorrow)")
            let monday = Later.date(times.nextMondayMorning)
            let mondayParts = calendar.dateComponents([.weekday, .hour, .minute], from: monday)
            expect(mondayParts.weekday == 2 && mondayParts.hour == 9 && mondayParts.minute == 0, "next Monday at 9:00 in \(zone): \(mondayParts)")
            let days = monday.timeIntervalSince(now) / 86_400
            expect(days > 0 && days < 8, "next Monday is within eight days: \(days) days")
            expect(abs(Double(times.inAnHour) - now.timeIntervalSince1970 - 3600) < 5, "in an hour")
        }
        expect(Later.refusal(Date().addingTimeInterval(-60)) == "Choose a time still to come", "a time gone is refused in the core's words")
        expect(Later.refusal(Date().addingTimeInterval(600)) == nil, "a time to come is taken")
        expect(scheduledChangeRefusal(text: " ", at: Later.seconds(Date()) + 600) == "A scheduled message needs text; Cancel it to send nothing",
               "a change keeps its text")

        let root = FileManager.default.temporaryDirectory.appending(path: "vox-sheets-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let account = Account(paths: paths, listener: Ignore(), keeper: NoKeeper())
        for (what, call) in [
            ("New Conversation", { _ = try account.conversationStarter() }),
            ("the open conversations", { _ = try await account.openConversations(term: "") }),
            ("joining", { _ = try await account.joinOpen(token: "abc") }),
            ("the scheduled messages", { _ = try await account.scheduledMessages(token: "abc") }),
            ("cancelling a scheduled message", { try await account.cancelScheduled(token: "abc", id: "1") }),
            ("a picture", { try await account.setPicture(token: "abc", image: Data([0x89, 0x50])) }),
            ("removing the picture", { try await account.removePicture(token: "abc") }),
            ("an emoji picture", { try await account.setEmojiPicture(token: "abc", emoji: "🦉", colour: "007aff") }),
        ] as [(String, () async throws -> Void)] {
            do {
                try await call()
                expect(false, "\(what) needs a connection")
            } catch {
                expect(!error.localizedDescription.isEmpty, "\(what) fails in words")
            }
        }
        expect(account.forwardTargets(from: "abc", filter: "") == [], "not connected, nowhere to forward to")
        expect(!account.listsOpenConversations(), "not connected, no open conversations listed")

        // A change refused before the server is asked, in the core's words.
        let item = ScheduledItem(id: "1", text: "hi", sendAt: 0, failed: false, silent: false, threadTitle: nil)
        do {
            _ = try await account.editScheduled(token: "abc", item: item, text: "hi", sendAt: 0)
            expect(false, "a time gone is refused")
        } catch {
            expect(error.localizedDescription == "Choose a time still to come", "refused in the core's words: \(error.localizedDescription)")
        }

        print(failures == 0 ? "sheets: all checks passed" : "sheets: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
