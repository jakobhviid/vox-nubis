import AppKit
import Foundation

/// Showing a conversation from somewhere other than the sidebar: a notification, Reply Privately, a private reply's
/// quote. Its own window comes forward where it has one, else the main window shows it; what is to be done in it
/// waits for its timeline.
@MainActor
enum Opening {
    /// Shows the conversation `token`, bringing the app forward.
    static func show(_ token: String) {
        let list = AppModel.shared.account.list
        let openWindow = Notifier.shared.openWindow
        if list.windowTokens.contains(token) {
            Background.shared.comeForward()
            openWindow?(value: token)
        } else {
            list.open(token)
            if let openWindow { Background.shared.showMain(openWindow) } else { NSApp.activate() }
        }
    }

    /// Runs `then` once the conversation's timeline has the server's messages (and, for `composer`, its composer has
    /// its draft back, so what `then` starts there is not replaced by the draft's reply), ten seconds at most. Whether
    /// it ran.
    @discardableResult
    static func whenLoaded(_ token: String, composer: Bool = false, _ then: (TimelineModel) -> Void) async -> Bool {
        for _ in 0..<100 {
            if let timeline = TimelineModel.find(token), timeline.conversation != nil, timeline.loaded,
               !composer || timeline.composer.ready {
                then(timeline)
                return true
            }
            try? await Task.sleep(for: .milliseconds(100))
        }
        return false
    }

    /// Shows the conversation `token` at message `id`, as Go To opens a message.
    static func show(_ token: String, at id: Int64) {
        show(token)
        Task {
            let went = await whenLoaded(token) { $0.goTo(id) }
            if !went { Log.app.info("opening: the conversation did not load to go to the message") }
        }
    }
}
