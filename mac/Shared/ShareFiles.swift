import Foundation
import UniformTypeIdentifiers

/// What the app and its share extension share (ARCHITECTURE.md, "The share extension"), in the App Group's container,
/// in a `Share` folder: the conversations the extension offers (`conversations.json`, which the app writes as its list
/// changes) and the inbox of shares waiting to be sent (`Inbox/<id>/`, which the extension writes and the app takes).
/// Every conversation in both is named by its account and its token (`ConversationRef`), so more than one account fits.
/// Plain Foundation, built into both targets and the offline checks (`share`).
enum ShareFiles {
    /// The `Share` folder in the App Group's container; none where the group is not granted.
    static func root(group: String) -> URL? {
        FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group)?.appending(path: "Share", directoryHint: .isDirectory)
    }

    static func conversations(_ root: URL) -> URL { root.appending(path: "conversations.json") }
    static func inbox(_ root: URL) -> URL { root.appending(path: "Inbox", directoryHint: .isDirectory) }
    /// A share's own folder: its description (`share.json`, written last) and its files (`files/`).
    static func share(_ root: URL, id: String) -> URL { inbox(root).appending(path: id, directoryHint: .isDirectory) }
    static let description = "share.json"
    static let files = "files"

    /// The folder of the conversations' pictures, as the sheet shows them.
    static func pictures(_ root: URL) -> URL { root.appending(path: "Pictures", directoryHint: .isDirectory) }

    /// A conversation's picture beside the list: `Pictures/<account>/<token>.png`, and `<token>-dark.png` as dark mode
    /// draws it, the account's key made a plain name (its `@` and slashes percent-encoded), so two accounts' same token
    /// are two files.
    static func picture(_ root: URL, _ ref: ConversationRef, dark: Bool = false) -> URL? {
        guard let account = ref.account.addingPercentEncoding(withAllowedCharacters: .alphanumerics),
              !ref.token.contains("/"), !ref.token.contains("..") else { return nil }
        return pictures(root).appending(path: account, directoryHint: .isDirectory).appending(path: ref.token + (dark ? "-dark" : "") + ".png")
    }

    /// The token a picture's file is of (`ShareFiles.picture`).
    static func token(ofPicture file: URL) -> String {
        let name = file.deletingPathExtension().lastPathComponent
        return name.hasSuffix("-dark") ? String(name.dropLast(5)) : name
    }

    /// The App Group's identifier and the app's URL scheme, from the bundle's Info.plist (`VoxAppGroup`,
    /// `VoxURLScheme`), the same in the app and its extension.
    static var group: String? { Bundle.main.object(forInfoDictionaryKey: "VoxAppGroup") as? String }
    static var scheme: String? { Bundle.main.object(forInfoDictionaryKey: "VoxURLScheme") as? String }

    /// The URL the extension opens the app with once a share is in the inbox: `<scheme>://share?id=<id>`.
    static func url(scheme: String, id: String) -> URL? {
        var parts = URLComponents()
        parts.scheme = scheme
        parts.host = shareHost
        parts.queryItems = [URLQueryItem(name: "id", value: id)]
        return parts.url
    }

    static let shareHost = "share"

    /// Whether the address names a picture by its file's extension (`.../Example.jpg`).
    static func isPicture(_ link: URL) -> Bool {
        UTType(filenameExtension: link.pathExtension)?.conforms(to: .image) == true
    }

    /// A shared file's name: the sharing app's name for it where it gives one (Photos exports under a name of its own),
    /// with the file's extension where that name has none; else the file's.
    static func fileName(_ file: String, suggested: String?) -> String {
        guard let suggested, !suggested.isEmpty, !suggested.contains("/") else { return file }
        let ext = (file as NSString).pathExtension
        return (suggested as NSString).pathExtension.isEmpty && !ext.isEmpty ? suggested + "." + ext : suggested
    }

    /// The name a picture with no file of its own goes by: its address's file name where the address names a
    /// picture, else the name the sharing app gave it, else "Picture", with the extension of its type.
    static func pictureName(link: URL?, suggested: String?, type: UTType?) -> String {
        if let link, isPicture(link), !link.lastPathComponent.isEmpty { return link.lastPathComponent }
        let base = suggested.flatMap { $0.isEmpty || $0.contains("/") ? nil : $0 } ?? "Picture"
        guard (base as NSString).pathExtension.isEmpty, let ext = type?.preferredFilenameExtension else { return base }
        return base + "." + ext
    }

    /// The share's id in such a URL; none for another URL, or an id that is not a plain name (no path in it).
    static func id(in url: URL) -> String? {
        guard url.host == shareHost,
              let id = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first(where: { $0.name == "id" })?.value,
              !id.isEmpty, !id.contains("/"), !id.contains(".") else { return nil }
        return id
    }

    /// The message a share sends: what the person left in the sheet's field, trimmed. Empty sends no text.
    static func text(_ typed: String) -> String {
        typed.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    /// The field's text as the sheet opens: the shared text, then the link on a line of its own where the text does
    /// not hold it already (Safari shares a page's title and its address). A picture's own address, shared with the
    /// picture (Safari's Share on an image), is left out: the picture goes.
    static func prefill(text: String?, link: URL?, files: Bool = false) -> String {
        let text = text?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
        guard let link, !(files && isPicture(link)) else { return text }
        if text.contains(link.absoluteString) { return text }
        return text.isEmpty ? link.absoluteString : text + "\n" + link.absoluteString
    }
}

/// The conversations the share extension offers, as the app writes them: for each account signed in, its key, its
/// name for the person, and its conversations that may be written in, in Forward…'s order.
struct ShareTargets: Codable, Equatable, Sendable {
    var accounts: [Account]

    struct Account: Codable, Equatable, Sendable {
        /// The account's key, as the core makes it.
        var account: String
        var name: String
        var conversations: [Conversation]
    }

    struct Conversation: Codable, Equatable, Hashable, Sendable {
        var token: String
        var name: String
        /// `oneToOne`, `group`, `note` or `other`: the picture's fallback in the sheet.
        var kind: String
        /// Files may be sent there (`Here.attach`).
        var files: Bool
        /// The picture's version beside the list (`ShareFiles.picture`); none where none was written.
        var picture: String?
    }

    /// Every conversation with the account it belongs to, for the sheet's list.
    var all: [(ref: ConversationRef, conversation: Conversation)] {
        accounts.flatMap { account in account.conversations.map { (ConversationRef(account: account.account, token: $0.token), $0) } }
    }

    /// The account's name beside a row, so two accounts' conversations of one name can be told apart (SPEC.md, "More
    /// than one account"); none with one account.
    func accountName(_ ref: ConversationRef) -> String? {
        guard accounts.count > 1 else { return nil }
        return accounts.first { $0.account == ref.account }?.name
    }

    /// Those whose name holds every word typed, whatever their case and accents, in the same order.
    func matching(_ typed: String) -> [(ref: ConversationRef, conversation: Conversation)] {
        let words = typed.split(whereSeparator: \.isWhitespace).map(String.init)
        guard !words.isEmpty else { return all }
        return all.filter { entry in
            words.allSatisfy { entry.conversation.name.range(of: $0, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
        }
    }
}

/// A share waiting in the inbox: where it goes (the account and the token) and what goes, the text and the names of
/// the files beside it in `files/`.
struct ShareItem: Codable, Equatable, Sendable {
    var account: String
    var token: String
    var text: String
    var files: [String]

    var ref: ConversationRef { ConversationRef(account: account, token: token) }

    init(ref: ConversationRef, text: String, files: [String]) {
        account = ref.account
        token = ref.token
        self.text = text
        self.files = files
    }
}
