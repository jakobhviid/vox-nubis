import AppKit
import Observation
import VoxCore

/// Files dropped on the Dock icon, or opened with the app from Finder's Open With (docs/mac-design.md, "What the Mac
/// adds"): the main window comes forward with Send To's card over it, the conversations as Forward… offers them (the
/// core's `forward::targets`, those that take files), and the one chosen opens with the files waiting on its
/// composer's shelf, sent with Return as a paste of files is. The Info.plist's document type takes any file with the
/// rank None, so the app accepts a drop and never becomes a file's default app.
@MainActor
@Observable
final class SendTo {
    static let shared = SendTo()

    /// The files waiting for a conversation; empty while the card is not shown.
    private(set) var files: [URL] = []
    var showing: Bool { !files.isEmpty }
    /// The field's text: the conversations are ranked again for it, as Go To ranks them.
    var text = "" {
        didSet { if text != oldValue { refresh() } }
    }
    private(set) var rows: [ConversationRow] = []
    var selected: Int?
    /// Asks the field to take the focus.
    var focusSerial = 0

    /// Files dropped on the icon: the card opens over the main window, or takes them beside those it holds.
    func receive(_ urls: [URL]) {
        guard !urls.isEmpty else { return }
        let account = AppModel.shared.account
        // A drop that launched the app comes before the account has read what it keeps: it waits for that.
        if account.phase == .starting {
            Task {
                for _ in 0..<50 where AppModel.shared.account.phase == .starting {
                    try? await Task.sleep(for: .milliseconds(100))
                }
                if AppModel.shared.account.phase != .starting { receive(urls) }
            }
            return
        }
        guard account.phase == .signedIn else {
            // Signed out, there is nowhere to send them: the window shows the sign-in page.
            Log.app.info("send to: \(urls.count, privacy: .public) files dropped while signed out")
            showMain()
            NSSound.beep()
            return
        }
        files += urls.filter { !files.contains($0) }
        Log.app.info("send to: \(urls.count, privacy: .public) files dropped on the icon")
        text = ""
        refresh()
        focusSerial += 1
        showMain()
    }

    private func showMain() {
        if let openWindow = Notifier.shared.openWindow { Background.shared.showMain(openWindow) } else { NSApp.activate() }
    }

    /// The conversations for the field's text that take files.
    func refresh() {
        guard showing else { return }
        rows = AppModel.shared.account.account.forwardTargets(from: "", filter: text).filter(\.here.attach)
        selected = rows.isEmpty ? nil : 0
    }

    func move(by step: Int) {
        guard !rows.isEmpty else { return }
        selected = min(max((selected ?? -1) + step, 0), rows.count - 1)
    }

    /// Return or a click: the conversation opens, and the files wait on its composer's shelf.
    func pick(_ index: Int? = nil) {
        guard let index = index ?? selected, rows.indices.contains(index) else { return }
        let token = rows[index].token
        let urls = files
        close()
        Log.app.info("send to: \(urls.count, privacy: .public) files go to a conversation's composer")
        Opening.show(token)
        Task {
            let shelved = await Opening.whenLoaded(token, composer: true) { timeline in
                guard timeline.composer.mayAttach else {
                    NSSound.beep()
                    return
                }
                timeline.composer.shelve(urls, own: false)
            }
            if !shelved { Log.app.info("send to: the conversation did not load for the files") }
        }
    }

    /// Escape, a click outside, or a pick: the card goes and the files are let go.
    func close() {
        files = []
        rows = []
        selected = nil
        text = ""
    }

    /// The field's placeholder: the file's name, or how many.
    static func title(_ files: [URL]) -> String {
        if files.count == 1, let name = files.first?.lastPathComponent {
            return tr("Send “{name}” to…", ["name": name], comment: "Send To, the card that opens for files dropped on the Dock icon: its field's placeholder. {name} is the file's name.")
        }
        return tr(one: "Send {count} file to…", other: "Send {count} files to…", count: files.count, comment: "Send To, the card that opens for files dropped on the Dock icon: its field's placeholder for several files.")
    }
}
