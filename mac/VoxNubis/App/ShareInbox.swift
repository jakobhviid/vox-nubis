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

    /// Signed out: the extension offers nothing, its pictures go, and shares waiting for the account are dropped.
    func signedOut() {
        account = nil
        pending?.cancel()
        written = nil
        guard let root else { return }
        try? FileManager.default.removeItem(at: ShareFiles.conversations(root))
        try? FileManager.default.removeItem(at: ShareFiles.inbox(root))
        try? FileManager.default.removeItem(at: ShareFiles.pictures(root))
        Log.app.info("share: signed out, the extension's list and inbox emptied")
    }

    private func schedule() {
        pending?.cancel()
        pending = Task { [weak self] in
            try? await Task.sleep(for: Self.settle)
            guard !Task.isCancelled else { return }
            await self?.writeTargets()
        }
    }

    /// The conversations that may be written in, in Forward…'s order, for the extension's list, each with its picture
    /// beside it (drawn again only when its version changed or its file is gone; those of conversations no longer
    /// listed deleted). Every signed-in account's, each by its key, its conversations by their own tokens (SPEC.md,
    /// "More than one account"); the account's label names it where there is one.
    private func writeTargets() async {
        guard let current = account, AppModel.shared.account.phase == .signedIn, let root else { return }
        var accounts: [ShareTargets.Account] = []
        var kept: [String: Set<String>] = [:]
        var drawn = 0
        for model in AppModel.shared.accounts {
            guard model.phase == .signedIn, let details = model.details else { continue }
            let key = details.key
            let rows = model.account.forwardTargets(from: "", filter: "").filter { $0.here.write == .yes }
            let before = Dictionary((written?.accounts.first { $0.account == key }?.conversations ?? []).map { ($0.token, $0) },
                                    uniquingKeysWith: { first, _ in first })
            var conversations: [ShareTargets.Conversation] = []
            for row in rows {
                let token = conversationToken(named: row.token)
                var conversation = ShareTargets.Conversation(token: token, name: row.name, kind: Self.kind(row.kind), files: row.here.attach)
                let ref = ConversationRef(account: key, token: token)
                if let light = ShareFiles.picture(root, ref), let dark = ShareFiles.picture(root, ref, dark: true) {
                    let manager = FileManager.default
                    if before[token]?.picture == row.avatarVersion, manager.fileExists(atPath: light.path(percentEncoded: false)),
                       manager.fileExists(atPath: dark.path(percentEncoded: false)) {
                        conversation.picture = row.avatarVersion
                    } else if let lightPNG = await Pictures.shared.png(row, points: Self.picturePoints),
                              let darkPNG = await Pictures.shared.png(row, points: Self.picturePoints, dark: true) {
                        guard self.account == current else { return }
                        try? manager.createDirectory(at: light.deletingLastPathComponent(), withIntermediateDirectories: true)
                        if (try? lightPNG.write(to: light, options: .atomic)) != nil, (try? darkPNG.write(to: dark, options: .atomic)) != nil {
                            conversation.picture = row.avatarVersion
                            drawn += 1
                        }
                    }
                }
                conversations.append(conversation)
            }
            kept[key] = Set(conversations.map(\.token))
            let name = AppModel.shared.label(forKey: key)?.text ?? details.displayName
            accounts.append(ShareTargets.Account(account: key, name: name, conversations: conversations))
        }
        forgetPictures(root, keeping: kept)
        let conversations = accounts.flatMap(\.conversations)
        let targets = ShareTargets(accounts: accounts)
        guard targets != written else { return }
        do {
            try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
            try JSONEncoder().encode(targets).write(to: ShareFiles.conversations(root), options: .atomic)
            written = targets
            Log.app.info("share: the extension's list written, \(conversations.count, privacy: .public) conversations, \(drawn, privacy: .public) pictures drawn")
        } catch {
            Log.app.error("share: the extension's list could not be written: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// The pictures of conversations no longer listed go, and those of accounts no longer signed in.
    private func forgetPictures(_ root: URL, keeping kept: [String: Set<String>]) {
        let manager = FileManager.default
        var folders: [String: Set<String>] = [:]
        for (key, tokens) in kept {
            if let folder = ShareFiles.picture(root, ConversationRef(account: key, token: "x"))?.deletingLastPathComponent() {
                folders[folder.lastPathComponent] = tokens
            }
        }
        for folder in (try? manager.contentsOfDirectory(at: ShareFiles.pictures(root), includingPropertiesForKeys: nil)) ?? [] {
            guard let tokens = folders[folder.lastPathComponent] else {
                try? manager.removeItem(at: folder)
                continue
            }
            for file in (try? manager.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
            where !tokens.contains(ShareFiles.token(ofPicture: file)) {
                try? manager.removeItem(at: file)
            }
        }
    }

    /// The sheet's pictures, in points (drawn at twice that).
    private static let picturePoints: CGFloat = 22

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
