import Foundation

/// A conversation as macOS is told of it (Spotlight's items, Handoff's activity): by its account and its token, the
/// core's `ConversationKey`, so the same token on two accounts names two conversations. Plain Foundation, so the
/// offline checks build it alone (`system-keys`).
struct ConversationRef: Hashable, Sendable {
    /// The account's key, as the core makes it (`ann@cloud.example.com/nextcloud`).
    let account: String
    let token: String

    /// A Spotlight item's identifier: `conversation/<token>/<account>`. A token has no slash, so the rest is the
    /// account's key whole, whatever its server's path.
    var identifier: String { "conversation/\(token)/\(account)" }

    init(account: String, token: String) {
        self.account = account
        self.token = token
    }

    init?(identifier: String) {
        let prefix = "conversation/"
        guard identifier.hasPrefix(prefix) else { return nil }
        let rest = identifier.dropFirst(prefix.count)
        guard let slash = rest.firstIndex(of: "/") else { return nil }
        let token = String(rest[..<slash])
        let account = String(rest[rest.index(after: slash)...])
        guard !token.isEmpty, !account.isEmpty else { return nil }
        self.init(account: account, token: token)
    }

    /// Handoff's activity carries it in its user info.
    var userInfo: [String: String] { ["account": account, "token": token] }

    init?(userInfo: [AnyHashable: Any]?) {
        guard let account = userInfo?["account"] as? String, let token = userInfo?["token"] as? String,
              !account.isEmpty, !token.isEmpty else { return nil }
        self.init(account: account, token: token)
    }
}

/// What the app is opened with (`application(_:open:)`): files to send (dropped on the Dock icon, Open With), and
/// the app's own URLs (the login item helper's). A folder is not a file to send.
enum OpenedURLs {
    static func split(_ urls: [URL]) -> (files: [URL], others: [URL]) {
        (urls.filter { $0.isFileURL && !$0.hasDirectoryPath }, urls.filter { !$0.isFileURL })
    }
}
