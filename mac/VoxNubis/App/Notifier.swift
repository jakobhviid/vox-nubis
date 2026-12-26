import AppKit
import Intents
import SwiftUI
import UserNotifications
import VoxCore

/// Notifications (docs/mac-design.md, "Notifications"; ROADMAP.md, M3, step 11) through `UNUserNotificationCenter`,
/// with the core's rules, Linux's own: what alerts and when, its words, an important conversation's urgency, whether
/// the sound plays, what is withdrawn (read here or elsewhere), which calls ring and when they are missed. This posts
/// what the bridge tells (`AccountEvent.notify`, `.withdraw`, and `.calls` with what changed of the calls since the last
/// take, `Account.takeCalls`) and answers the actions: Reply
/// through the core's outbox, Mark as Read through the core, Call Back and a click opening the conversation, at the
/// message. macOS is asked once, at the first connection, with the badge (`Background.askToNotify`).
@MainActor
final class Notifier: NSObject, UNUserNotificationCenterDelegate {
    static let shared = Notifier()

    private let center = UNUserNotificationCenter.current()
    private var account: AccountModel { AppModel.shared.account }

    /// Opens a window; kept from the menu bar's commands, which live as long as the app (`ListCommands`), so a click
    /// opens the main window with no window open.
    var openWindow: OpenWindowAction?

    /// Senders' pictures as PNG for their notifications, by account and user id, for this run.
    private var pictures: [String: Data] = [:]

    /// Takes the notifications' answers, and gives them their actions: before the launch ends, so a click that
    /// launched the app is answered.
    func start() {
        center.delegate = self
        center.setNotificationCategories(NotificationContent.categories(notificationWords(), decline: declineTitle, answer: answerTitle, answerWithVideo: videoTitle))
    }

    /// Decline's and Answer's words for the categories: the ring's own (Decline or Dismiss, Answer or Join) come with
    /// each ring.
    private var declineTitle = ""
    private var answerTitle = tr("Answer", comment: "An incoming call's button, in its notification.")
    private var videoTitle = tr("Answer with Video", comment: "An incoming call's button, in its notification.")
    /// A waiting call's End & Answer and Hold & Answer, as the core words them for the call that rings.
    private var endTitle = ""
    private var holdTitle = ""

    // MARK: Posting

    /// Posts the core's notifications, each a communication notification where macOS allows it.
    /// `account`: the key of the account they are of where it is not the primary, so two servers' ids stay apart.
    func post(_ notifications: [PostedNotification], account key: String? = nil) {
        Log.app.info("notifications: \(notifications.count, privacy: .public) to post")
        for posted in notifications {
            Task { await self.post(posted, account: key) }
        }
    }

    private func post(_ posted: PostedNotification, account key: String?) async {
        let message = NotificationContent.message(posted)
        // With more than one account, the account's label is the notification's subtitle (SPEC.md, "More than one
        // account"), set again after the communication notification's update, which keeps its own.
        let label = (AppModel.shared.label(ofNamed: posted.token ?? "") ?? AppModel.shared.label(forKey: key ?? AppModel.shared.account.details?.key))?.text
        if let label { message.subtitle = label }
        var content: UNNotificationContent = message
        let me = AppModel.shared.model(forKey: key)?.details ?? account.details
        if let intent = NotificationContent.intent(posted, picture: await picture(posted.senderUser, account: key), me: me, label: label) {
            let interaction = INInteraction(intent: intent, response: nil)
            interaction.direction = .incoming
            do {
                try await interaction.donate()
            } catch {
                Log.app.info("notifications: the sender was not donated: \(error.localizedDescription, privacy: .public)")
            }
            do {
                // macOS names the sender itself, so the body is what they said, without "Bob: ".
                let updated = try content.updating(from: intent)
                if let said = posted.said, let named = updated.mutableCopy() as? UNMutableNotificationContent {
                    named.body = said
                    content = named
                } else {
                    content = updated
                }
            } catch {
                Log.app.info("notifications: not a communication notification: \(error.localizedDescription, privacy: .public)")
            }
        }
        if let label, content.subtitle != label, let labelled = content.mutableCopy() as? UNMutableNotificationContent {
            labelled.subtitle = label
            content = labelled
        }
        await add(NotificationContent.identifier(notification: posted.id, account: key), content, what: "a message's")
    }

    /// The sender's picture as PNG, fetched once per run from their account's server (`key`, the primary where none
    /// is given); none for a guest, or where it does not come in a few seconds.
    private func picture(_ user: String?, account key: String?) async -> Data? {
        guard let user else { return nil }
        let kept = "\(key ?? ""):\(user)"
        if let png = pictures[kept] { return png }
        let account = AppModel.shared.model(forKey: key)?.account ?? account.account
        let drawn = await withCheckedContinuation { (continuation: CheckedContinuation<Pictures.Drawn?, Never>) in
            let first = FirstAnswer(continuation)
            Task { first.give(await Pictures.shared.user(user, dark: false, points: 64, account: account)) }
            Task {
                try? await Task.sleep(for: .seconds(3))
                first.give(nil)
            }
        }
        guard case .image(let image)? = drawn, let tiff = image.tiffRepresentation,
              let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) else { return nil }
        pictures[kept] = png
        return png
    }

    private func add(_ identifier: String, _ content: UNNotificationContent, what: String) async {
        do {
            try await center.add(UNNotificationRequest(identifier: identifier, content: content, trigger: nil))
            Log.app.info("notifications: posted \(what, privacy: .public) (\(content.interruptionLevel.rawValue, privacy: .public), sound \(content.sound != nil, privacy: .public))")
        } catch {
            Log.app.error("notifications: \(what, privacy: .public) not posted: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Takes notifications off the screen, by the server's ids.
    func withdraw(_ ids: [Int64], account key: String? = nil) {
        let identifiers = ids.map { NotificationContent.identifier(notification: $0, account: key) }
        center.removeDeliveredNotifications(withIdentifiers: identifiers)
        center.removePendingNotificationRequests(withIdentifiers: identifiers)
        Log.app.info("notifications: withdrew \(ids.count, privacy: .public)")
    }

    // MARK: Calls

    /// A call rings. With Settings' Ring in a Panel (the default), the incoming call panel shows and rings
    /// (`IncomingCallPanel`); while the app is in the background the notification is posted too, silently, so the call
    /// waits in Notification Center with its actions should the panel be missed, and is not heard twice. Without the
    /// panel, a time-sensitive notification with Answer and Decline (Join and Dismiss for a group's call) announces it,
    /// silently, while the chosen ringtone rings (`Ringer`) as it does with the panel.
    func ring(_ call: RingingCall) {
        if call.decline != declineTitle || call.answer != answerTitle || call.answerWithVideo != videoTitle
            || call.endAndAnswer != endTitle || call.holdAndAnswer != holdTitle {
            declineTitle = call.decline
            answerTitle = call.answer
            videoTitle = call.answerWithVideo
            endTitle = call.endAndAnswer
            holdTitle = call.holdAndAnswer
            center.setNotificationCategories(NotificationContent.categories(notificationWords(), decline: declineTitle, answer: answerTitle,
                                                                            answerWithVideo: videoTitle, endAndAnswer: endTitle,
                                                                            holdAndAnswer: holdTitle))
        }
        let content = NotificationContent.ringing(call)
        content.sound = nil
        if SettingsModel.shared.app.ringInPanel {
            IncomingCallPanel.shared.show(call)
            guard !NSApp.isActive else { return }
        } else if call.audible {
            Ringer.shared.start(call.token)
        }
        Task { await add(NotificationContent.identifier(ringing: call.token), content, what: "a ring") }
    }

    /// What changed of the calls since the last take (the store's calls state, `Account.takeCalls`), in its order:
    /// rings that stopped (answered here or elsewhere, declined, rung out, over) lose their panel, ringtone and
    /// notification; a call nobody answered here is a missed call, and one that rang out and is joined here after all
    /// loses its missed call; rings that started ring.
    func draw(_ take: CallsTake) {
        for token in take.stopped {
            IncomingCallPanel.shared.hide(token)
            center.removeDeliveredNotifications(withIdentifiers: [NotificationContent.identifier(ringing: token)])
        }
        for effect in take.missed {
            switch effect {
            case .post(let call):
                Task { await add(NotificationContent.identifier(missed: call.token), NotificationContent.missed(call), what: "a missed call's") }
            case .joined(let token):
                center.removeDeliveredNotifications(withIdentifiers: [NotificationContent.identifier(missed: token)])
            }
        }
        for call in take.started {
            ring(call)
        }
    }

    /// Signed out: nothing of the account stays on screen.
    func clear() {
        center.removeAllDeliveredNotifications()
        center.removeAllPendingNotificationRequests()
        pictures = [:]
    }

    // MARK: The Focus

    /// Whether the app may read the Focus, asked once with the notifications (`INFocusStatusCenter`, which needs the
    /// Communication Notifications entitlement).
    func askForFocus() {
        let focus = INFocusStatusCenter.default
        guard focus.authorizationStatus == .notDetermined else {
            readFocus()
            return
        }
        focus.requestAuthorization { status in
            Task { @MainActor in
                Log.app.info("notifications: Focus status \(status.rawValue, privacy: .public) (0 not asked, 1 restricted, 2 denied, 3 allowed)")
                Notifier.shared.readFocus()
            }
        }
    }

    /// Tells the core whether a Focus is on, where the app may read it: for the Ring setting's "Unless a Focus or Do
    /// Not Disturb". Read with each list, which comes before a ring is decided.
    func readFocus() {
        let focus = INFocusStatusCenter.default
        guard focus.authorizationStatus == .authorized else { return }
        account.account.setFocused(focused: focus.focusStatus.isFocused ?? false)
    }

    // MARK: Answers

    /// A notification shows while the app is in front too: the core already holds back those about the conversation
    /// being looked at.
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        [.banner, .list, .sound]
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse) async {
        let info = response.notification.request.content.userInfo
        let token = info[NotificationContent.Key.token] as? String
        let message = (info[NotificationContent.Key.messageId] as? NSNumber)?.int64Value
        let kind = info[NotificationContent.Key.kind] as? String
        let action = response.actionIdentifier
        let text = (response as? UNTextInputNotificationResponse)?.userText
        await answer(action: action, kind: kind, token: token, message: message, text: text)
    }

    private func answer(action: String, kind: String?, token: String?, message: Int64?, text: String?) async {
        Log.app.info("notifications: answered \(action, privacy: .public) on \(kind ?? "?", privacy: .public)")
        guard let token else { return }
        switch action {
        case NotificationContent.Action.reply:
            await reply(token, text ?? "")
        case NotificationContent.Action.markRead:
            await whenConnected()
            AppModel.shared.account.list.markRead(token)
        case NotificationContent.Action.decline:
            // What shows the ring goes at the store's next take (`draw`).
            let rang = account.account.declineCall(token: token)
            Log.app.info("notifications: the ring stopped here, it rang \(rang, privacy: .public)")
        case NotificationContent.Action.answer, NotificationContent.Action.answerWithVideo:
            // Joined at once, as the caller waits: no sheet before joining (unless the recording's consent is asked).
            await whenConnected()
            CallModel.shared.begin(token, entry: .answer, video: action == NotificationContent.Action.answerWithVideo)
        case NotificationContent.Action.holdAndAnswer:
            await whenConnected()
            CallModel.shared.holdAndAnswer(token)
        case NotificationContent.Action.callBack:
            account.account.forgetMissed(token: token)
            // Starts a call here, or joins the one that goes on, after the sheet before joining; the conversation
            // opens behind the call's window.
            await whenConnected()
            open(token, at: nil)
            CallModel.shared.begin(token, entry: .start)
        case UNNotificationDefaultActionIdentifier:
            if kind == NotificationContent.Category.missedCall { account.account.forgetMissed(token: token) }
            open(token, at: message)
        default:
            return
        }
    }

    /// A reply typed in a notification, through the core's outbox; one that did not go says so in a notification.
    private func reply(_ token: String, _ text: String) async {
        await whenConnected()
        do {
            switch try await account.account.reply(token: token, text: text) {
            case .sent, .queued:
                Log.app.info("notifications: a reply sent")
            case .notSent(let title, let body):
                Log.app.info("notifications: a reply not sent now")
                await add(NotificationContent.identifier(reply: token), NotificationContent.notSent(token: token, title: title, body: body), what: "a reply's")
            }
        } catch {
            Log.app.error("notifications: a reply failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// An action that launched the app waits for the connection, a few seconds at most: the reply then goes at once
    /// rather than wait in the outbox, and Mark as Read reaches the server.
    private func whenConnected() async {
        for _ in 0..<50 where !account.connected {
            try? await Task.sleep(for: .milliseconds(200))
        }
    }

    /// Opens the conversation in the main window (or brings forward its own window), at the message where there is
    /// one, as Go To opens a message.
    private func open(_ token: String, at message: Int64?) {
        if let message { Opening.show(token, at: message) } else { Opening.show(token) }
    }
}

/// Hands a continuation the first answer it is given and ignores the rest: a fetch racing its timeout.
@MainActor
private final class FirstAnswer<Value: Sendable> {
    private var continuation: CheckedContinuation<Value, Never>?

    init(_ continuation: CheckedContinuation<Value, Never>) {
        self.continuation = continuation
    }

    func give(_ value: Value) {
        continuation?.resume(returning: value)
        continuation = nil
    }
}
