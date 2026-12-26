import Foundation
import Intents
import UserNotifications
import VoxCore

/// What each notification carries (docs/mac-design.md, "Notifications"), from the core's words through the bridge:
/// its identifier, by which it is withdrawn or replaced; its category, which gives it its actions; its thread (the
/// conversation, so Notification Center stacks a conversation's together); its sound and interruption level; and what
/// a click or an action needs back. No state: `Notifications` posts what this makes, and `mac/check.py
/// notifications` checks it.
enum NotificationContent {
    /// The categories, each with its actions.
    enum Category {
        /// A call ringing during another call (call waiting): with Hold & Answer, and without it.
        static let ringingWaiting = "ringing-waiting"
        static let ringingWaitingEnd = "ringing-waiting-end"
        /// A message: Reply (typed in the notification) and Mark as Read.
        static let message = "message"
        /// A call that rings: Answer and Decline (Join and Dismiss for a group's call); the ringing panel is to come.
        static let ringing = "ringing"
        /// A missed call: Call Back.
        static let missedCall = "missed-call"
        /// Something said once (a reply that was not sent): no action.
        static let notice = "notice"
    }

    enum Action {
        static let reply = "reply"
        static let markRead = "mark-read"
        static let callBack = "call-back"
        static let decline = "decline"
        static let answer = "answer"
        static let answerWithVideo = "answer-with-video"
        /// A waiting call's Hold & Answer (its End & Answer is `answer`, which hangs up the current call).
        static let holdAndAnswer = "hold-and-answer"
    }

    /// What the notification is about, in its `userInfo`.
    enum Key {
        static let token = "token"
        static let messageId = "messageId"
        static let kind = "kind"
    }

    /// A message's notification by the server's id, with the account's key where it is not the primary's.
    static func identifier(notification id: Int64, account: String? = nil) -> String {
        account.map { "notification-\(id)-\($0)" } ?? "notification-\(id)"
    }
    static func identifier(ringing token: String) -> String { "ringing-\(token)" }
    static func identifier(missed token: String) -> String { "missed-\(token)" }
    static func identifier(reply token: String) -> String { "reply-\(token)" }

    /// The categories with their actions, in the person's language (the core's words). Reply runs without bringing
    /// the app forward (its text goes through the outbox), as do Mark as Read and Decline; Call Back opens the
    /// conversation.
    static func categories(_ words: NotificationWords, decline: String, answer: String = tr("Answer", comment: "An incoming call's button, in its notification."), answerWithVideo: String = tr("Answer with Video", comment: "An incoming call's button, in its notification."), endAndAnswer: String = "", holdAndAnswer: String = "") -> Set<UNNotificationCategory> {
        let reply = UNTextInputNotificationAction(identifier: Action.reply, title: words.reply, options: [],
                                                  icon: UNNotificationActionIcon(systemImageName: "arrowshape.turn.up.left"),
                                                  textInputButtonTitle: words.send, textInputPlaceholder: words.replyPlaceholder)
        let markRead = UNNotificationAction(identifier: Action.markRead, title: words.markRead, options: [],
                                            icon: UNNotificationActionIcon(systemImageName: "checkmark.message"))
        let callBack = UNNotificationAction(identifier: Action.callBack, title: words.callBack, options: [.foreground],
                                            icon: UNNotificationActionIcon(systemImageName: "phone"))
        let declineAction = UNNotificationAction(identifier: Action.decline, title: decline, options: [.destructive],
                                                 icon: UNNotificationActionIcon(systemImageName: "phone.down"))
        // Answer joins the call at once (the caller waits), so it brings the app forward with the call's window.
        let answerAction = UNNotificationAction(identifier: Action.answer, title: answer, options: [.foreground],
                                                icon: UNNotificationActionIcon(systemImageName: "phone"))
        let videoAction = UNNotificationAction(identifier: Action.answerWithVideo, title: answerWithVideo, options: [.foreground],
                                               icon: UNNotificationActionIcon(systemImageName: "video"))
        // Call waiting (a call during a call): End & Answer answers as Answer does, which hangs up the current call.
        let endAction = UNNotificationAction(identifier: Action.answer, title: endAndAnswer, options: [.foreground],
                                             icon: UNNotificationActionIcon(systemImageName: "phone.arrow.right"))
        let holdAction = UNNotificationAction(identifier: Action.holdAndAnswer, title: holdAndAnswer, options: [.foreground],
                                              icon: UNNotificationActionIcon(systemImageName: "pause.circle"))
        return [
            UNNotificationCategory(identifier: Category.ringingWaiting, actions: [holdAction, endAction, declineAction], intentIdentifiers: [], options: []),
            UNNotificationCategory(identifier: Category.ringingWaitingEnd, actions: [endAction, declineAction], intentIdentifiers: [], options: []),
            UNNotificationCategory(identifier: Category.message, actions: [reply, markRead], intentIdentifiers: [],
                                   options: [.hiddenPreviewsShowTitle]),
            UNNotificationCategory(identifier: Category.ringing, actions: [answerAction, videoAction, declineAction], intentIdentifiers: [], options: []),
            UNNotificationCategory(identifier: Category.missedCall, actions: [callBack], intentIdentifiers: [], options: []),
            UNNotificationCategory(identifier: Category.notice, actions: [], intentIdentifiers: [], options: []),
        ]
    }

    /// A message's notification (or an invitation's, a reminder's): grouped by its conversation, time-sensitive for an
    /// important one, with the notification's own sound where the core says it plays.
    static func message(_ posted: PostedNotification) -> UNMutableNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = posted.title
        content.body = posted.body ?? ""
        if let token = posted.token {
            content.threadIdentifier = token
            content.categoryIdentifier = Category.message
            var info: [String: Any] = [Key.token: token, Key.kind: Category.message]
            if let message = posted.messageId { info[Key.messageId] = message }
            content.userInfo = info
        } else {
            content.categoryIdentifier = Category.notice
        }
        content.sound = posted.sound ? .default : nil
        content.interruptionLevel = posted.important ? .timeSensitive : .active
        return content
    }

    /// The sender as an `INSendMessageIntent`, which makes a message's notification a communication notification: the
    /// sender's picture with the app's icon at its corner, and a Focus that lets chosen people through. `me` is the
    /// account, a group's other recipient, so macOS shows it as a group's (`speakableGroupName`).
    /// `label`: the account's label with more than one account. A communication notification shows no subtitle, so the
    /// label goes after the group's name, or after the sender's in a one-to-one ("Alice · Work"), as on GNOME.
    static func intent(_ posted: PostedNotification, picture: Data?, me: AccountDetails?, label: String? = nil) -> INSendMessageIntent? {
        guard let senderName = posted.senderName, let token = posted.token else { return nil }
        let group = posted.group.map { accountTitled(title: $0, label: label ?? "") }
        let name = posted.group == nil ? accountTitled(title: senderName, label: label ?? "") : senderName
        let handle = INPersonHandle(value: posted.senderUser ?? name, type: .unknown)
        let sender = INPerson(personHandle: handle, nameComponents: nil, displayName: name,
                              image: picture.map { INImage(imageData: $0) }, contactIdentifier: nil,
                              customIdentifier: posted.senderUser)
        var recipients: [INPerson]?
        if posted.group != nil, let me {
            let own = INPerson(personHandle: INPersonHandle(value: me.userId, type: .unknown), nameComponents: nil,
                               displayName: me.displayName, image: nil, contactIdentifier: nil, customIdentifier: me.userId,
                               isMe: true)
            recipients = [own, sender]
        }
        // The sender's picture is the person's own (`setImage(_:forParameterNamed:)` is not on macOS). No content: the
        // donation keeps who wrote and where in the system's store, never what they said (SECURITY.md); the
        // notification's own body says it.
        return INSendMessageIntent(recipients: recipients, outgoingMessageType: .outgoingMessageText, content: nil,
                                   speakableGroupName: group.map { INSpeakableString(spokenPhrase: $0) },
                                   conversationIdentifier: token, serviceName: nil, sender: sender, attachments: nil)
    }

    /// A call that rings: time-sensitive, as Linux makes it urgent; with the notification's sound while it rings aloud
    /// (the app's own ringtone and the panel are to come).
    static func ringing(_ call: RingingCall) -> UNMutableNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = call.title
        content.body = call.body ?? ""
        content.threadIdentifier = call.token
        content.categoryIdentifier = call.waiting ? (call.holdable ? Category.ringingWaiting : Category.ringingWaitingEnd) : Category.ringing
        content.userInfo = [Key.token: call.token, Key.kind: Category.ringing]
        content.sound = call.audible ? .default : nil
        content.interruptionLevel = .timeSensitive
        return content
    }

    /// A missed call, "Missed call from Bob", "At 14:05" in the system's clock: quiet, as the ring has sounded, with
    /// Call Back.
    static func missed(_ call: MissedCall) -> UNMutableNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = call.title
        content.body = missedCallBody(call: call, clock: Later.clock(call.rangAt))
        content.threadIdentifier = call.token
        content.categoryIdentifier = Category.missedCall
        content.userInfo = [Key.token: call.token, Key.kind: Category.missedCall]
        content.sound = nil
        content.interruptionLevel = .active
        return content
    }

    /// A reply typed in a notification that did not go now, as the core words it.
    static func notSent(token: String, title: String, body: String?) -> UNMutableNotificationContent {
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body ?? ""
        content.threadIdentifier = token
        content.categoryIdentifier = Category.notice
        content.userInfo = [Key.token: token, Key.kind: Category.notice]
        content.sound = .default
        return content
    }
}
