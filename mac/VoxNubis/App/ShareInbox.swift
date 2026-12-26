import AppKit
import VoxCore

/// The app's half of the share extension (ARCHITECTURE.md, "The share extension"): it keeps the conversations the
/// extension offers written into the App Group's container (`ShareFiles`), and sends the shares the extension leaves in
/// the inbox, through the conversation's outbox as the composer sends, so a share is never lost to a lost connection.
/// The extension opens the app's `share` URL once a share is written; the inbox is also read at each sign-in, for a
/// share whose URL was missed. A share goes without a window: the conversation is opened without one, kept open until
/// its messages are on their way, and closed.
@MainActor
final class ShareInbox {
    static let shared = ShareInbox()

    private var account: String?
    private var pending: Task<Void, Never>?
    /// What was written last, so an unchanged list writes nothing.
    private var written: ShareTargets?
    /// Conversations opened without a window for a share, by token, until their messages are on their way.
    private var sending: [String: Conversation] = [:]
    private static let settle = Duration.seconds(2)

    private var root: URL? { ShareFiles.group.flatMap { ShareFiles.root(group: $0) } }

    /// Signed in, connected or not: the extension's list follows this account's, and what waits in the inbox goes.
    func signedIn(key: String) {
        account = key
        schedule()
        take(nil)
    }

    func listChanged() {
        guard account != nil else { return }
        schedule()
    }

    /// Signed out: the extension offers nothing, and shares waiting for the account are dropped with it.
    func signedOut() {
        account = nil
        pending?.cancel()
        written = nil
        guard let root else { return }
        try? FileManager.default.removeItem(at: ShareFiles.conversations(root))
        try? FileManager.default.removeItem(at: ShareFiles.inbox(root))
        Log.app.info("share: signed out, the extension's list and inbox emptied")
    }

    private func schedule() {
        pending?.cancel()
        pending = Task { [weak self] in
            try? await Task.sleep(for: Self.settle)
            guard !Task.isCancelled else { return }
            self?.writeTargets()
        }
    }

    /// The conversations that may be written in, in Forward…'s order, for the extension's list.
    private func writeTargets() {
        guard account != nil, AppModel.shared.account.phase == .signedIn, let root else { return }
        // Every signed-in account's, each by its key, its conversations by their own tokens (SPEC.md, "More than one
        // account"); the account's label names it where there is one.
        let accounts: [ShareTargets.Account] = AppModel.shared.accounts.compactMap { model in
            guard model.phase == .signedIn, let details = model.details else { return nil }
            let conversations = model.account.forwardTargets(from: "", filter: "").filter { $0.here.write == .yes }.map { row in
                ShareTargets.Conversation(token: conversationToken(named: row.token), name: row.name, kind: Self.kind(row.kind), files: row.here.attach)
            }
            let name = AppModel.shared.label(forKey: details.key)?.text ?? details.displayName
            return ShareTargets.Account(account: details.key, name: name, conversations: conversations)
        }
        let conversations = accounts.flatMap(\.conversations)
        let targets = ShareTargets(accounts: accounts)
        guard targets != written else { return }
        do {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            try JSONEncoder().encode(targets).write(to: ShareFiles.conversations(root), options: .atomic)
            written = targets
            Log.app.info("share: the extension's list written, \(conversations.count, privacy: .public) conversations")
        } catch {
            Log.app.error("share: the extension's list could not be written: \(error.localizedDescription, privacy: .public)")
        }
    }

    private static func kind(_ kind: ConversationKind) -> String {
        switch kind {
        case .oneToOne, .formerOneToOne: "oneToOne"
        case .noteToSelf: "note"
        default: "group"
        }
    }

    // MARK: The inbox

    /// The share `id` (from the extension's URL), or every share waiting (`nil`).
    func take(_ id: String?) {
        let model = AppModel.shared.account
        // A share that launched the app comes before the account has read what it keeps: it waits for that.
        guard model.phase != .starting else {
            Task {
                for _ in 0..<50 where AppModel.shared.account.phase == .starting {
                    try? await Task.sleep(for: .milliseconds(100))
                }
                if AppModel.shared.account.phase != .starting { take(id) }
            }
            return
        }
        guard model.phase == .signedIn, let root else { return }
        let folders: [URL]
        if let id {
            folders = [ShareFiles.share(root, id: id)]
        } else {
            folders = (try? FileManager.default.contentsOfDirectory(at: ShareFiles.inbox(root), includingPropertiesForKeys: nil)) ?? []
        }
        for folder in folders where taking.insert(folder.lastPathComponent).inserted {
            guard let data = try? Data(contentsOf: folder.appending(path: ShareFiles.description)),
                  let item = try? JSONDecoder().decode(ShareItem.self, from: data) else {
                taking.remove(folder.lastPathComponent)
                continue
            }
            Task {
                // At a launch the share comes before the list and the connection do: they are waited for, 20 s at
                // most (a share not sent then waits in the inbox for the next connection).
                let named = AppModel.shared.named(token: item.token, account: item.account)
                let owner = AppModel.shared.model(forKey: item.account)
                for _ in 0..<80 where owner != nil && (model.list.row(named) == nil || owner?.connected != true) {
                    try? await Task.sleep(for: .milliseconds(250))
                }
                send(item, from: folder)
                taking.remove(folder.lastPathComponent)
            }
        }
    }

    /// The shares being taken now, by their folder's name, so a URL and a sign-in's reading never send one twice.
    private var taking: Set<String> = []

    /// One share: the conversation opened without a window (where no window has it), the files copied into the app's
    /// own outgoing folder (sent from there and deleted once sent), the files then the text handed to its outbox, and
    /// the share's folder removed. Where the conversation cannot be opened yet (not connected), the share stays in the
    /// inbox for the next connection; one for a conversation not in the account is dropped, and said.
    private func send(_ item: ShareItem, from folder: URL) {
        let model = AppModel.shared.account
        // The conversation as the bridge names it: its token, with its account's key where that is not the primary.
        let token = AppModel.shared.named(token: item.token, account: item.account)
        guard AppModel.shared.model(forKey: item.account) != nil, let row = model.list.row(token) else {
            Log.app.info("share: a share for a conversation not here, dropped")
            model.list.failure = tr("A share could not be sent: its conversation is not in this account.", comment: "The line at the sidebar's top when something shared from another app was for a conversation this account does not have.")
            try? FileManager.default.removeItem(at: folder)
            return
        }
        // What the conversation allows is not asked again here: the extension offered it as one to write in (and to
        // send files to, for files). The outbox keeps what the server refuses, failed, as for a message typed.
        let conversation: Conversation
        if let open = TimelineModel.find(token)?.conversation {
            conversation = open
        } else if let held = sending[token] {
            conversation = held
        } else {
            do {
                let (_, continuation) = AsyncStream<TimelineEvent>.makeStream(bufferingPolicy: .bufferingNewest(1))
                conversation = try model.account.openConversation(token: token, listener: TimelineListenerBox(continuation), files: OutgoingFiles.shared, shown: false)
            } catch {
                Log.app.info("share: the conversation cannot be opened yet, the share waits: \(error.localizedDescription, privacy: .public)")
                return
            }
            sending[token] = conversation
            closeWhenOnTheirWay(token)
        }
        var files: [OutgoingFile] = []
        for name in item.files where !name.contains("/") {
            let source = folder.appending(path: ShareFiles.files).appending(path: name)
            guard let data = try? Data(contentsOf: source), let own = OutgoingFiles.write(data: data, name: name),
                  let reference = OutgoingFiles.reference(for: own) else { continue }
            files.append(OutgoingFile(reference: reference, name: name))
        }
        let text = ShareFiles.text(item.text)
        if !files.isEmpty { _ = conversation.sendFiles(files: files) }
        if !text.isEmpty { conversation.sendText(text: text, replyTo: nil) }
        try? FileManager.default.removeItem(at: folder)
        Log.app.info("share: sent \(files.count, privacy: .public) files and \(text.isEmpty ? "no" : "a", privacy: .public) text to \(row.kind == .oneToOne ? "a one-to-one" : "a conversation", privacy: .public)")
    }

    /// The conversation opened for a share closes once nothing of it waits to be handed to the server (a refused one
    /// stays in its outbox, as any), five minutes at most: the outbox goes on with it closed, as it is the account's.
    private func closeWhenOnTheirWay(_ token: String) {
        Task { [weak self] in
            try? await Task.sleep(for: .seconds(3))
            for _ in 0..<300 where AppModel.shared.account.account.outboxWaiting(token: token) > 0 {
                try? await Task.sleep(for: .seconds(1))
            }
            guard let self, let conversation = self.sending.removeValue(forKey: token) else { return }
            conversation.close()
            Log.app.info("share: the conversation opened for a share closed")
        }
    }
}
