import AppKit
import CoreSpotlight
import SwiftUI
import VoxCore

/// Handoff (docs/mac-design.md, "What the Mac adds"): the conversation shown in the key window is the Mac's current
/// activity, named by its account and token (`ConversationRef`) and carrying its Talk link as `webpageURL`, so another
/// device signed in to the same Apple account continues it: in Vox Nubis where it runs there, else in the browser at
/// the link. A conversation marked sensitive is not offered: its name would show on the other devices. The activity
/// is never put in Spotlight's index.
@MainActor
enum Handoff {
    /// The activity's type, Info.plist's `NSUserActivityTypes`: the app's identifier with `.conversation`, so a
    /// release and Vox Nubis Dev each continue their own.
    static var type: String { (Bundle.main.bundleIdentifier ?? "dev.hviid.VoxNubis") + ".conversation" }

    /// Whether `row` is offered to the other devices.
    static func offers(_ row: ConversationRow) -> Bool {
        !row.sensitive && AppModel.shared.account.details != nil
    }

    /// The window's activity for the conversation it shows (`row`; none for no conversation or one not offered):
    /// AppKit makes a window's activity current while it is key, and resigns it as another window takes the key.
    /// A new conversation is a new activity; the same one keeps its activity, its name and link brought up to date
    /// (the link comes once the account is connected).
    static func update(_ window: NSWindow, row: ConversationRow?) {
        let current = window.userActivity?.activityType == type ? window.userActivity : nil
        guard let row, offers(row), !row.account.isEmpty || AppModel.shared.account.details != nil else {
            if let current {
                current.invalidate()
                window.userActivity = nil
                Log.app.info("handoff: the window offers no conversation")
            }
            return
        }
        let ref = row.ref
        if let current, ConversationRef(userInfo: current.userInfo) == ref {
            let link = webLink(row.link)
            if current.title != row.name || current.webpageURL != link {
                current.title = row.name
                current.webpageURL = link
                current.needsSave = true
                Log.app.info("handoff: the activity's name or link changed, with its link \(link != nil, privacy: .public)")
            }
            return
        }
        current?.invalidate()
        let activity = NSUserActivity(activityType: type)
        activity.title = row.name
        activity.userInfo = ref.userInfo
        activity.requiredUserInfoKeys = Set(ref.userInfo.keys)
        activity.targetContentIdentifier = ref.identifier
        activity.webpageURL = webLink(row.link)
        activity.isEligibleForHandoff = true
        activity.isEligibleForSearch = false
        activity.isEligibleForPublicIndexing = false
        window.userActivity = activity
        if window.isKeyWindow { activity.becomeCurrent() }
        Log.app.info("handoff: a conversation's activity, with its link \(activity.webpageURL != nil, privacy: .public)")
    }

    /// Handoff takes only a web address; Talk's link is the conversation in its web app.
    private static func webLink(_ link: String) -> URL? {
        guard let url = URL(string: link), let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http" else { return nil }
        return url
    }

    /// An activity continued here: Handoff's from another Mac, or a Spotlight item opened (`Spotlight`). Whether it
    /// was ours.
    static func continued(_ activity: NSUserActivity) -> Bool {
        let spotlight = activity.activityType == CSSearchableItemActionType
        let ref = spotlight
            ? (activity.userInfo?[CSSearchableItemActivityIdentifier] as? String).flatMap(ConversationRef.init(identifier:))
            : activity.activityType == type ? ConversationRef(userInfo: activity.userInfo) : nil
        guard let ref else { return false }
        // Any account's conversation signed in here (SPEC.md, "More than one account").
        let account = AppModel.shared.account
        let named = AppModel.shared.named(token: ref.token, account: ref.account)
        guard account.phase == .signedIn, AppModel.shared.model(forKey: ref.account) != nil,
              account.list.row(named) != nil else {
            // Another account's, or one gone: Handoff's link still opens it in Talk's web app, and a Spotlight item
            // left behind goes.
            Log.app.info("continued: \(spotlight ? "a Spotlight item" : "a handoff", privacy: .public) for a conversation not here")
            if spotlight { Spotlight.shared.forget(ref) } else if let link = activity.webpageURL { NSWorkspace.shared.open(link) }
            return true
        }
        Log.app.info("continued: \(spotlight ? "a Spotlight item" : "a handoff", privacy: .public) opens its conversation")
        Opening.show(named)
        return true
    }
}

extension ConversationRow {
    /// The conversation as macOS is told of it: its account and its token apart (`ConversationRef`), whatever the
    /// bridge's name for it (`crate::app`).
    @MainActor var ref: ConversationRef {
        ConversationRef(account: account.isEmpty ? AppModel.shared.account.details?.key ?? "" : account, token: conversationToken(named: token))
    }
}

/// Keeps the window's Handoff activity on the conversation it shows (`Handoff.update`), from behind the conversation.
struct HandoffActivity: NSViewRepresentable {
    let row: ConversationRow?

    func makeNSView(context: Context) -> ActivityView { ActivityView() }

    func updateNSView(_ view: ActivityView, context: Context) {
        view.row = row
    }

    final class ActivityView: NSView {
        var row: ConversationRow? {
            didSet { if row != oldValue { refresh() } }
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            refresh()
        }

        override func hitTest(_ point: NSPoint) -> NSView? { nil }

        private func refresh() {
            guard let window else { return }
            MainActor.assumeIsolated { Handoff.update(window, row: row) }
        }
    }
}
