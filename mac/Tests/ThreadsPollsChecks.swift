// Step 8's last part as the app calls the bridge (check.py, `threads-polls`): polls, threads, breakout rooms and the
// reading place, on an account not yet connected, which fails each server call in words and changes nothing; the
// refusals the core gives before the server is asked (a new poll, a new thread); the breakout rooms' modes and limits;
// and a reading place kept and forgotten without a crash. Against a server they are checked in the app on the test
// VM (the mac-test-vm skill).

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
struct ThreadsPollsChecks {
    static func main() async {
        // What a new poll and a new thread need, in the core's words, before anything is sent.
        expect(newPollRefusal(question: " ", options: ["A", "B"]) == "Write a question.", "a poll needs its question")
        expect(newPollRefusal(question: "Lunch?", options: ["Pizza", " "]) == "Give at least two options.", "a poll needs two options")
        expect(newPollRefusal(question: "Lunch?", options: ["Pizza", "pizza "]) == "Each option must be different.", "a poll's options differ")
        expect(newPollRefusal(question: "Lunch?", options: ["Pizza", "Sushi", ""]) == nil, "an empty option is dropped")
        expect(threadStartRefusal(title: "", text: "Hi") == "Give the thread a title.", "a thread needs its title")
        expect(threadStartRefusal(title: "Plans", text: " ") == "Write the thread's first message.", "a thread needs its first message")
        expect(threadStartRefusal(title: "Plans", text: "Hi") == nil, "a thread with both is taken")
        // Renaming a thread in place: the core's words for a title it refuses, and the title sent only where it is new.
        expect(threadRenameRefusal(title: "  ") == "Give the thread a title.", "a rename needs a title")
        expect(threadRenameRefusal(title: "Budget") == nil, "a title is taken")
        expect(threadNewTitle(title: " Budget 2027 ", current: "Budget") == "Budget 2027", "the new title, trimmed")
        expect(threadNewTitle(title: "Budget ", current: "Budget") == nil, "nothing sent for the same title")

        // The breakout rooms' modes in the sheet's order, and Talk's limits.
        expect(breakoutModes().map(\.mode) == [.automatic, .manual, .free], "the modes in order")
        expect(breakoutModes().allSatisfy { !$0.label.isEmpty && !$0.about.isEmpty }, "each mode has its words")
        let limits = breakoutRoomLimits()
        expect(limits.count == 2 && limits[0] >= 1 && limits[1] > limits[0], "the rooms' limits: \(limits)")
        expect(breakoutDraftRoomName(number: 3) == "Room 3", "a draft room's name")

        let root = FileManager.default.temporaryDirectory.appending(path: "vox-threads-polls-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let account = Account(paths: paths, listener: Ignore(), keeper: NoKeeper())
        for (what, call) in [
            ("a poll", { _ = try await account.poll(token: "abc", pollId: 1) }),
            ("voting", { _ = try await account.vote(token: "abc", pollId: 1, choice: [0]) }),
            ("ending a poll", { _ = try await account.endPoll(token: "abc", pollId: 1) }),
            ("making a poll", { try await account.createPoll(token: "abc", question: "Q", options: ["A", "B"], anonymous: false, maxVotes: 1) }),
            ("the threads", { _ = try await account.recentThreads(token: "abc") }),
            ("a thread", { _ = try await account.thread(token: "abc", threadId: 1) }),
            ("renaming a thread", { _ = try await account.renameThread(token: "abc", threadId: 1, title: "Budget") }),
            ("the one-to-one for Reply Privately", { _ = try await account.oneToOne(userId: "ben") }),
            ("starting a thread", { _ = try await account.startThread(token: "abc", title: "Plans", text: "Hi") }),
            ("replying in a thread", { try await account.replyInThread(token: "abc", threadId: 1, text: "Hi") }),
            ("the breakout rooms", { _ = try await account.breakoutRooms(parent: "abc") }),
            ("making breakout rooms", { try await account.configureBreakoutRooms(parent: "abc", mode: .manual, amount: 2, placed: [7: 1]) }),
            ("placing people", { try await account.placeInBreakoutRooms(parent: "abc", placed: [:]) }),
            ("opening the rooms", { try await account.startBreakoutRooms(parent: "abc") }),
            ("closing the rooms", { try await account.stopBreakoutRooms(parent: "abc") }),
            ("a message to every room", { try await account.broadcastToBreakoutRooms(parent: "abc", text: "Back in 5") }),
            ("removing the rooms", { try await account.removeBreakoutRooms(parent: "abc") }),
            ("renaming a room", { try await account.renameBreakoutRoom(room: "abc", name: "Room A") }),
            ("dismissing a request for help", { try await account.dismissHelp(room: "abc") }),
            ("asking for help", { try await account.setAskingForHelp(token: "abc", asking: true) }),
            ("the rooms to choose", { _ = try await account.breakoutRoomChoices(parent: "abc") }),
            ("choosing a room", { _ = try await account.switchBreakoutRoom(parent: "abc", target: "def") }),
            ("a room not in the list", { try await account.holdConversation(token: "abc") }),
        ] as [(String, () async throws -> Void)] {
            do {
                try await call()
                expect(false, "\(what) needs a connection")
            } catch {
                expect(!error.localizedDescription.isEmpty, "\(what) fails in words")
            }
        }
        // A refusal the core finds comes first, in its words, whatever the connection.
        do {
            try await account.createPoll(token: "abc", question: "Q", options: ["A"], anonymous: true, maxVotes: 0)
            expect(false, "a poll of one option is refused")
        } catch {
            expect(error.localizedDescription == "Give at least two options.", "refused in the core's words: \(error.localizedDescription)")
        }
        do {
            _ = try await account.renameThread(token: "abc", threadId: 1, title: " ")
            expect(false, "a rename without a title is refused")
        } catch {
            expect(error.localizedDescription == "Give the thread a title.", "refused in the core's words: \(error.localizedDescription)")
        }
        do {
            _ = try await account.startThread(token: "abc", title: " ", text: "Hi")
            expect(false, "a thread without a title is refused")
        } catch {
            expect(error.localizedDescription == "Give the thread a title.", "refused in the core's words: \(error.localizedDescription)")
        }
        // Not in the list: no thread to rename, and nothing asked.
        let renamable = try? await account.canRenameThread(token: "abc", threadId: 1)
        expect(renamable == false, "no rename where the list has no such conversation")
        // Not in the list: no bar, and nothing asked.
        let banner = try? await account.breakoutBanner(token: "abc")
        expect(banner == .some(nil), "no bar for a conversation the list does not have")
        // The reading place: kept, taken again, forgotten at the newest; nothing to crash on without a conversation.
        account.leaveReadingPlace(token: "abc", atNewest: false, onScreen: [OnScreen(messageId: 0, offset: -4), OnScreen(messageId: 42, offset: 12)])
        account.leaveReadingPlace(token: "abc", atNewest: true, onScreen: [])

        print(failures == 0 ? "threads-polls: all checks passed" : "threads-polls: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
