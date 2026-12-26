import AppIntents
import Foundation
import VoxCore

// The Mac's Focus filter (SPEC.md, "More than one account"; docs/store.md, D51 to D53): in System Settings, Focus, a
// Focus's Focus Filters offer "Vox Nubis Accounts", with the accounts to show. While that Focus is on, the list, the
// Dock's count, the banners and the rings are those accounts' alone (`ConversationList.focusAccounts`), and the
// filter chosen by hand comes back when it ends, as Mail's and Calendar's Focus filters work. The system tells the
// filter as the Focus starts and ends, and the app asks it as it starts (`VoxFocusFilter.follow`). Its texts are the
// app's own table's (`VoxNubis`), which `po/i18n.py apple` writes.

/// An account, as a Focus filter offers it: its label (its name where it has none) and its server.
struct AccountEntity: AppEntity {
    static let typeDisplayRepresentation = TypeDisplayRepresentation(
        name: LocalizedStringResource("Account", table: "VoxNubis",
                                      comment: "A Focus filter's choice in System Settings, Focus: one of the accounts signed in to Vox Nubis."))
    static let defaultQuery = AccountQuery()

    /// The account's key, as the bridge keeps it.
    let id: String
    let label: String
    let server: String

    var displayRepresentation: DisplayRepresentation {
        DisplayRepresentation(title: "\(label)", subtitle: "\(server)")
    }

    /// Every account kept, in the app's order.
    @MainActor
    static func kept() -> [AccountEntity] {
        AppModel.shared.app.keptAccounts().map { details in
            let label = AppModel.shared.label(forKey: details.key)?.text ?? details.displayName
            return AccountEntity(id: details.key, label: label, server: URL(string: details.server)?.host() ?? details.server)
        }
    }
}

struct AccountQuery: EntityQuery {
    func entities(for identifiers: [String]) async throws -> [AccountEntity] {
        await MainActor.run { AccountEntity.kept().filter { identifiers.contains($0.id) } }
    }

    func suggestedEntities() async throws -> [AccountEntity] {
        await MainActor.run { AccountEntity.kept() }
    }
}

/// "Vox Nubis Accounts": the accounts a Focus shows.
struct VoxFocusFilter: SetFocusFilterIntent {
    static let title = LocalizedStringResource("Vox Nubis Accounts", table: "VoxNubis",
                                               comment: "The Focus filter's name in System Settings, Focus, Focus Filters: which accounts Vox Nubis shows during the Focus.")
    static let description = IntentDescription(
        LocalizedStringResource("Show only these accounts' conversations, and only their notifications and calls, during this Focus.",
                                table: "VoxNubis", comment: "What the Focus filter does, under its name in System Settings, Focus."))

    @Parameter(title: LocalizedStringResource("Accounts", table: "VoxNubis",
                                              comment: "The Focus filter's one choice in System Settings, Focus: the accounts Vox Nubis shows during the Focus."))
    var accounts: [AccountEntity]?

    var displayRepresentation: DisplayRepresentation {
        let labels = (accounts ?? []).map(\.label)
        let title = labels.isEmpty ? tr("Every account", comment: "The Focus filter in System Settings, Focus, before any account is chosen: Vox Nubis shows every account.")
            : ListFormatter.localizedString(byJoining: labels)
        return DisplayRepresentation(title: "\(title)")
    }

    func perform() async throws -> some IntentResult {
        let keys = accounts.map { $0.map(\.id) }
        await MainActor.run { AppModel.shared.account.list.focusAccounts = keys?.isEmpty == true ? nil : keys }
        return .result()
    }

    /// As the app starts: the Focus filter on now, if any.
    @MainActor
    static func follow(_ list: ConversationList) {
        Task {
            let keys = (try? await VoxFocusFilter.current)?.accounts?.map(\.id)
            list.focusAccounts = keys?.isEmpty == true ? nil : keys
        }
    }
}
