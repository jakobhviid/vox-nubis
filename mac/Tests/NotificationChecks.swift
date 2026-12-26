// Notifications (check.py, `notifications`): the bridge's calls for them (the actions' words, a missed call's body in
// the Mac's clock, a reply while signed out, the ring's and the Focus's inputs) and what each notification carries
// (`NotificationContent`): its thread, category and actions, sound, interruption level, what a click needs back, and
// the sender as a communication notification's intent.

import Foundation
import Intents
import UserNotifications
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

final class NoListener: AccountListener {
    func event(event: AccountEvent) {}
}

@main
struct NotificationChecks {
    static func main() async {
        // The actions in the core's words, and their categories.
        let words = notificationWords()
        expect(words.reply == "Reply" && words.send == "Send" && words.markRead == "Mark as Read" && words.callBack == "Call Back", "the actions' words: \(words)")
        let categories = NotificationContent.categories(words, decline: "Decline")
        func category(_ name: String) -> UNNotificationCategory? { categories.first { $0.identifier == name } }
        let message = category(NotificationContent.Category.message)
        expect(message?.actions.map(\.identifier) == ["reply", "mark-read"], "a message has Reply and Mark as Read")
        expect(message?.actions.first is UNTextInputNotificationAction, "Reply is typed in the notification")
        expect((message?.actions.first as? UNTextInputNotificationAction)?.textInputButtonTitle == "Send", "Reply's button is Send")
        expect(category(NotificationContent.Category.missedCall)?.actions.map(\.title) == ["Call Back"], "a missed call has Call Back")
        expect(category(NotificationContent.Category.ringing)?.actions.map(\.title) == ["Answer", "Answer with Video", "Decline"], "a ring has Answer, Answer with Video and Decline")

        // A message's notification.
        let posted = PostedNotification(id: 7, title: "Design review", body: "Bob: hi", token: "abc", messageId: 42,
                                        senderName: "Bob", senderUser: "bob", said: "hi", group: "Design review", important: true, sound: true)
        let content = NotificationContent.message(posted)
        expect(content.threadIdentifier == "abc" && content.categoryIdentifier == "message", "grouped by its conversation, with its actions")
        expect(content.interruptionLevel == .timeSensitive, "an important conversation's is time-sensitive")
        expect(content.sound != nil, "it sounds where the core says")
        expect(content.userInfo["token"] as? String == "abc" && (content.userInfo["messageId"] as? NSNumber)?.int64Value == 42, "a click knows the conversation and the message")
        let quiet = NotificationContent.message(PostedNotification(id: 8, title: "Bob", body: nil, token: "def", messageId: nil, senderName: nil,
                                                                   senderUser: nil, said: nil, group: nil, important: false, sound: false))
        expect(quiet.sound == nil && quiet.interruptionLevel == .active && quiet.body.isEmpty, "a quiet one: no sound, active")
        expect(NotificationContent.identifier(notification: 7) == "notification-7", "withdrawn by the server's id")
        expect(NotificationContent.identifier(notification: 7, account: "ann@home.example") == "notification-7-ann@home.example",
               "another account's ids stay apart from the primary's")

        // The sender as an intent: a group's with its name and the account among the recipients.
        let me = AccountDetails(server: "https://cloud.example.com/", loginName: "alice", userId: "alice", displayName: "Alice", key: "alice@cloud.example.com")
        let intent = NotificationContent.intent(posted, picture: nil, me: me)
        expect(intent?.sender?.displayName == "Bob" && intent?.conversationIdentifier == "abc", "the sender and the conversation")
        expect(intent?.content == nil, "nothing of what was said kept in the system's store")
        expect(intent?.speakableGroupName?.spokenPhrase == "Design review" && intent?.recipients?.count == 2, "a group's name and its recipients")
        let alone = PostedNotification(id: 9, title: "Bob", body: "hi", token: "def", messageId: 1, senderName: "Bob", senderUser: "bob",
                                       said: "hi", group: nil, important: false, sound: true)
        let direct = NotificationContent.intent(alone, picture: nil, me: me)
        expect(direct?.speakableGroupName == nil && direct?.recipients == nil, "a one-to-one is the sender's alone")
        expect(NotificationContent.intent(PostedNotification(id: 10, title: "Invited", body: nil, token: "x", messageId: nil, senderName: nil,
                                                             senderUser: nil, said: nil, group: nil, important: false, sound: false), picture: nil, me: me) == nil,
               "no sender, no intent")

        // A ring, and a missed call in the Mac's clock.
        let ring = NotificationContent.ringing(RingingCall(token: "abc", title: "Bob is calling", body: nil, audible: false, important: false, answer: "Answer", answerWithVideo: "Answer with Video", decline: "Decline", waiting: false, holdable: false, endAndAnswer: "End & Answer", holdAndAnswer: "Hold & Answer", waitingTitle: "Call Waiting"))
        expect(ring.interruptionLevel == .timeSensitive && ring.sound == nil && ring.categoryIdentifier == "ringing", "a ring is time-sensitive, silent when not audible")
        let waiting = NotificationContent.ringing(RingingCall(token: "abc", title: "Bob is calling", body: nil, audible: false, important: false, answer: "Answer", answerWithVideo: "Answer with Video", decline: "Decline", waiting: true, holdable: true, endAndAnswer: "End & Answer", holdAndAnswer: "Hold & Answer", waitingTitle: "Call Waiting"))
        expect(waiting.categoryIdentifier == "ringing-waiting", "a call during a call offers End & Answer and Hold & Answer: \(waiting.categoryIdentifier)")
        let notHoldable = NotificationContent.ringing(RingingCall(token: "abc", title: "Bob is calling", body: nil, audible: false, important: false, answer: "Answer", answerWithVideo: "Answer with Video", decline: "Decline", waiting: true, holdable: false, endAndAnswer: "End & Answer", holdAndAnswer: "Hold & Answer", waitingTitle: "Call Waiting"))
        expect(notHoldable.categoryIdentifier == "ringing-waiting-end", "with a call on hold already, End & Answer alone: \(notHoldable.categoryIdentifier)")
        let call = MissedCall(token: "abc", title: "Missed call from Bob", caller: "Bob", group: false, rangAt: 1_800_000_000, goesOn: false)
        let missed = NotificationContent.missed(call)
        expect(missed.title == "Missed call from Bob" && missed.body == "At " + Later.clock(1_800_000_000), "the missed call's words: \(missed.body)")
        expect(missed.categoryIdentifier == "missed-call" && missed.sound == nil, "a missed call is quiet, with Call Back")
        let group = MissedCall(token: "abc", title: "Missed call in Design review", caller: "Bob", group: true, rangAt: 0, goesOn: true)
        expect(missedCallBody(call: group, clock: "14.05") == "Bob started it at 14.05", "a group's missed call names who started it")

        // The account's calls while signed out: a reply is not sent, as no account keeps it; nothing rings.
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-notification-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let account = Account(paths: paths, listener: NoListener(), keeper: NoKeeper())
        do {
            let outcome = try await account.reply(token: "abc", text: "On my way")
            if case .notSent(let title, let body) = outcome {
                expect(title.contains("was not sent") && body == "Not sent: the account needs to sign in again", "the reply is not sent: \(title), \(body ?? "")")
            } else {
                expect(false, "a reply while signed out is not sent: \(outcome)")
            }
        } catch {
            expect(false, "a reply while signed out: \(error)")
        }
        expect(!account.declineCall(token: "abc"), "nothing rang")
        let take = account.takeCalls()
        expect(take.stopped.isEmpty && take.missed.isEmpty && take.started.isEmpty, "signed out, no calls to draw")
        account.forgetMissed(token: "abc")
        account.setFocused(focused: true)

        print(failures == 0 ? "notifications: all checks passed" : "notifications: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
