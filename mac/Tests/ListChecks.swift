// The conversation list's bridge as the sidebar calls it (check.py, `list`): the sections of an account not yet
// connected, the core's words for a row, the Manual order after a drag, rows held under the pointer, and the gate on
// opening in passing. The list against a server is checked in the app on the test VM (the mac-test-vm skill).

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

final class NoWake: ListListener {
    func changed() {}
}

@main
struct ListChecks {
    static func main() async {
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-list-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let account = Account(paths: paths, listener: Ignore(), keeper: NoKeeper())

        let feed = account.listFeed(listener: NoWake(), options: ListViewOptions(order: .latestActivity, manual: [], search: "", show: .archived, selected: nil, archivedBadgeAll: false))
        let sections = feed.take()
        expect(sections.reset && sections.favorites.order.isEmpty && sections.conversations.order.isEmpty && sections.shown.order.isEmpty, "not connected, nothing listed")
        expect(!feed.take().reset, "the first take is everything, then only what changed")
        expect(listShowAtLaunch(key: listShowKey(show: .archived)) == .all && listShowAtLaunch(key: "mentions") == .mentions, "Archived is not remembered")
        expect(!listShowOffered(show: .archived, canArchive: false, current: .all) && listShowEmpty(show: .all) == nil, "the filter's rules are the core's")
        expect(!sections.canArchive && sections.archivedBadge == 0, "no server, no archive")
        expect(account.quickSwitch(term: "", limit: 5).isEmpty, "nothing to go to")
        expect(account.conversation(token: "abc") == nil, "no such conversation")
        do {
            try await account.act(token: "abc", action: .favorite(favorite: true), gesture: .menu)
            expect(false, "a favourite needs a session")
        } catch {
            expect(error is BridgeError, "the error is the bridge's: \(error)")
        }
        let hits = try? await account.searchMessages(term: "notes", conversation: nil, person: nil, cursor: nil)
        expect(hits?.hits.isEmpty == true, "no session, no messages found")

        let row = ConversationRow(token: "t", account: "ann@cloud.example", accountLabel: "", accountColour: nil, name: "Release planning", kind: .group, lastActivity: 10, preview: "Leon: can you check",
                                  draft: false, lastIsCall: false, unread: 3, mentioned: true, capsule: "@", badgeAccent: true, hasCall: true, callOnHold: false,
                                  favorite: false, archived: false, sensitive: false, notifications: .mentionsOnly, canLeave: true,
                                  here: Here(write: .yes, silence: nil, react: true, call: .yes, moderate: false, pin: false,
                                             attach: true, polls: true, inLobby: false, threads: true,
                                             startThread: true, breakoutRooms: false),
                                  otherStatus: nil, presence: nil, statusMessage: nil, avatarVersion: "", link: "", threadReplies: 0,
                                  waiting: false)
        expect(rowLabel(row: row, time: "12:48") == "Release planning, 12:48: Leon: can you check. 3 unread messages, mentioned. A call is on",
               "a row reads in Linux's words: \(rowLabel(row: row, time: "12:48"))")
        var draft = row
        draft.draft = true
        draft.unread = 0
        draft.hasCall = false
        expect(rowLabel(row: draft, time: "") == "Release planning: Draft: Leon: can you check", "a draft is said as one")
        var carol = draft
        carol.name = "Carol"
        carol.kind = .oneToOne
        carol.presence = .away
        expect(rowLabel(row: carol, time: "") == "Carol, Away: Draft: Leon: can you check", "the presence dot is said in words: \(rowLabel(row: carol, time: ""))")
        expect(capsuleText(count: 7, mentioned: false) == "7", "a capsule counts")
        expect(capsuleText(count: 120, mentioned: false) == "99+", "99+ above 99")
        expect(capsuleText(count: 3, mentioned: true) == "@", "@ for a mention")

        expect(moveInOrder(shown: ["a", "b", "c"], moved: "c", before: "a") == ["c", "a", "b"], "a drag sets the Manual order")
        expect(moveInOrder(shown: ["a", "b", "c"], moved: "a", before: nil) == ["b", "c", "a"], "a drag to the end")
        expect(heldOrder(shown: ["a", "b", "c"], wanted: ["new", "c", "a"]) == ["a", "c", "new"], "rows hold still, new ones below")
        expect(pointerRestMillis() == 4000, "rows hold for 4 s")

        let passing = Passing()
        let wait = passing.movedTo(token: "a")
        expect(wait == 300, "the selection rests 300 ms: \(wait)")
        expect(passing.rested() == nil, "not rested at once")
        _ = passing.movedTo(token: "b")
        try? await Task.sleep(for: .milliseconds(Int(wait) + 50))
        expect(passing.rested() == "b", "opens where the selection rested")
        expect(passing.rested() == nil, "once")

        print(failures == 0 ? "list: all checks passed" : "list: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
