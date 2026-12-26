import AppKit
import CoreSpotlight
import SwiftUI
import UniformTypeIdentifiers
import VoxCore

/// Spotlight's conversations (docs/mac-design.md, "What the Mac adds"; SPEC.md, "The Mac's own integration"): Core
/// Spotlight holds an item for each conversation the core lets the system index (`Account.systemIndexed`: never one
/// marked sensitive), with its name and picture and no message text, so Spotlight finds it by name and its item opens
/// it (`Handoff.continued`). An item's identifier is the conversation's account and token (`ConversationRef`), its
/// domain the account, so a second account's items stand beside the first's. The index follows the list: a few
/// seconds after it changes, what changed is written and what went is removed, against what was written before (kept
/// in the app's settings, so a launch writes nothing new). Signing out removes every item.
@MainActor
final class Spotlight {
    static let shared = Spotlight()

    /// Vox Nubis's own index, so removing everything never reaches another's.
    private let index = CSSearchableIndex(name: "conversations")
    /// What the index holds: each item's identifier with what it was written from (name, picture, kind).
    private var indexed: [String: String]
    private var account: String?
    private var pending: Task<Void, Never>?
    private static let indexedKey = "spotlight.indexed"
    /// The list settles before the index follows it: one write for a burst of changes.
    private static let settle = Duration.seconds(3)
    private static let picturePoints: CGFloat = 64
    /// Raised when what an item holds changes, so every item is written again once.
    private static let itemFormat = 2

    private init() {
        indexed = UserDefaults.standard.dictionary(forKey: Self.indexedKey) as? [String: String] ?? [:]
    }

    /// Signed in, connected or not: the index follows this account's list.
    func signedIn(key: String) {
        account = key
        schedule()
    }

    /// The list changed (a conversation added, renamed, gone, marked sensitive).
    func listChanged() {
        guard account != nil else { return }
        schedule()
    }

    /// Signed out: every item goes.
    func signedOut() {
        account = nil
        pending?.cancel()
        pending = nil
        let count = indexed.count
        indexed = [:]
        save()
        index.deleteAllSearchableItems { error in
            Task { @MainActor in
                if let error { Log.app.error("spotlight: removing the items failed: \(error.localizedDescription, privacy: .public)") }
                else { Log.app.info("spotlight: signed out, \(count, privacy: .public) items removed") }
            }
        }
    }

    /// An item whose conversation is not here any more (opened from Spotlight): it goes now.
    func forget(_ ref: ConversationRef) {
        indexed[ref.identifier] = nil
        save()
        index.deleteSearchableItems(withIdentifiers: [ref.identifier]) { _ in }
    }

    private func schedule() {
        pending?.cancel()
        pending = Task { [weak self] in
            try? await Task.sleep(for: Self.settle)
            guard !Task.isCancelled else { return }
            await self?.follow()
        }
    }

    /// Writes what changed since the last write and removes what went.
    private func follow() async {
        guard let account, AppModel.shared.account.phase == .signedIn else { return }
        var wanted: [String: (row: ConversationRow, written: String)] = [:]
        for row in AppModel.shared.account.account.systemIndexed() {
            let ref = ConversationRef(account: row.account.isEmpty ? account : row.account, token: conversationToken(named: row.token))
            wanted[ref.identifier] = (row, Self.written(row))
        }
        let gone = indexed.keys.filter { wanted[$0] == nil }
        if !gone.isEmpty {
            for id in gone { indexed[id] = nil }
            save()
            index.deleteSearchableItems(withIdentifiers: gone) { _ in }
        }
        let changed = wanted.filter { indexed[$0.key] != $0.value.written }
        var items: [CSSearchableItem] = []
        for (id, entry) in changed {
            items.append(await item(id: id, row: entry.row, account: account))
            guard !Task.isCancelled, self.account == account else { return }
        }
        if !items.isEmpty {
            index.indexSearchableItems(items) { error in
                Task { @MainActor in
                    if let error { Log.app.error("spotlight: writing the items failed: \(error.localizedDescription, privacy: .public)") }
                }
            }
            for (id, entry) in changed { indexed[id] = entry.written }
            save()
        }
        if !gone.isEmpty || !items.isEmpty {
            Log.app.info("spotlight: \(items.count, privacy: .public) conversations written, \(gone.count, privacy: .public) removed, \(wanted.count, privacy: .public) held")
        }
    }

    /// What an item is written from: when any of it changes, the item is written again.
    private static func written(_ row: ConversationRow) -> String {
        "\(itemFormat)\u{1}\(row.name)\u{1}\(row.avatarVersion)\u{1}\(row.kind)"
    }

    /// Plain content, not a message: Spotlight hands a `public.message` item to Mail.
    private func item(id: String, row: ConversationRow, account: String) async -> CSSearchableItem {
        let attributes = CSSearchableItemAttributeSet(contentType: .content)
        attributes.title = row.name
        attributes.thumbnailData = await picture(row)
        let item = CSSearchableItem(uniqueIdentifier: id, domainIdentifier: account, attributeSet: attributes)
        // Kept until the conversation goes or the account signs out, not the system's month.
        item.expirationDate = .distantFuture
        return item
    }

    /// The conversation's picture in its circle, as the sidebar draws it in light mode (its initials or kind where it
    /// has none), as PNG.
    private func picture(_ row: ConversationRow) async -> Data? {
        let drawn = await Pictures.shared.conversation(row, dark: false, points: Self.picturePoints, account: AppModel.shared.account.account)
        let renderer = ImageRenderer(content: PictureCircle(drawn: drawn, fallback: ConversationPicture.fallback(row), size: Self.picturePoints))
        renderer.scale = 2
        guard let image = renderer.cgImage else { return nil }
        return NSBitmapImageRep(cgImage: image).representation(using: .png, properties: [:])
    }

    private func save() {
        UserDefaults.standard.set(indexed, forKey: Self.indexedKey)
    }
}
