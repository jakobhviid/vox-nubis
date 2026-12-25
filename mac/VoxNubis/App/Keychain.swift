import Foundation
import Security
import VoxCore

/// Where the app password is kept (ARCHITECTURE.md, "The Mac", "The Keychain"): the data-protection Keychain, as
/// Verso's `AccountVault` keeps its account. One item per account, under the app's bundle identifier as its service
/// (Vox Nubis Dev's own, so it never meets a release's) and the account's key (`alice@cloud.example.com`). It lands in
/// the app's default access group, the first its entitlements list (`<team>.dev.hviid.VoxNubis[.Dev]`), which a
/// provisioning profile allows. Kept on this device only: readable after the first unlock, so the app connects at a
/// login before the screen is unlocked again, and never carried to another Mac by a backup or Migration Assistant; a
/// new Mac signs in once. The core calls it off the main thread (`CredentialKeeper`).
final class Keychain: CredentialKeeper {
    private static let service = Bundle.main.bundleIdentifier ?? "dev.hviid.VoxNubis"
    private static let accessible = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly as String

    /// What one item holds: the login name beside the password, which the core keeps together.
    private struct Entry: Codable {
        var loginName: String
        var appPassword: String
    }

    private static func query(_ accountKey: String?) -> [String: Any] {
        var query: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                    kSecAttrService as String: service,
                                    kSecUseDataProtectionKeychain as String: true]
        if let accountKey { query[kSecAttrAccount as String] = accountKey }
        return query
    }

    func save(accountKey: String, credential: Credential) throws {
        let data = try JSONEncoder().encode(Entry(loginName: credential.loginName, appPassword: credential.appPassword))
        let attributes: [String: Any] = [kSecValueData as String: data,
                                         kSecAttrAccessible as String: Self.accessible,
                                         kSecAttrLabel as String: "\(Bundle.main.object(forInfoDictionaryKey: "CFBundleName") as? String ?? "Vox Nubis"): \(accountKey)"]
        var status = SecItemUpdate(Self.query(accountKey) as CFDictionary, attributes as CFDictionary)
        if status == errSecItemNotFound {
            let item = Self.query(accountKey).merging(attributes) { _, new in new }
            status = SecItemAdd(item as CFDictionary, nil)
        }
        try Self.check(status, "keep")
        Log.app.info("keychain: kept the credential for \(accountKey, privacy: .public)")
    }

    func load(accountKey: String) throws -> Credential? {
        var query = Self.query(accountKey)
        query[kSecReturnData as String] = true
        var result: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &result)
        if status == errSecItemNotFound {
            Log.app.info("keychain: no credential for \(accountKey, privacy: .public)")
            return nil
        }
        try Self.check(status, "read")
        guard let data = result as? Data, let entry = try? JSONDecoder().decode(Entry.self, from: data) else {
            throw KeeperError.Failed(reason: tr("The credential in the Keychain cannot be read.", comment: "An error: the saved sign-in could not be read from the macOS Keychain."))
        }
        Log.app.info("keychain: read the credential for \(accountKey, privacy: .public)")
        return Credential(loginName: entry.loginName, appPassword: entry.appPassword)
    }

    func delete(accountKey: String) throws {
        let status = SecItemDelete(Self.query(accountKey) as CFDictionary)
        if status != errSecItemNotFound { try Self.check(status, "forget") }
        Log.app.info("keychain: forgot the credential for \(accountKey, privacy: .public)")
    }

    /// Forgets every item this build kept: a Dev build's `-forgetKeychain`, so the test VM is left clean.
    static func forgetAll() -> OSStatus {
        SecItemDelete(query(nil) as CFDictionary)
    }

    /// The system's own words for a failure, with its number.
    private static func check(_ status: OSStatus, _ what: String) throws {
        guard status != errSecSuccess else { return }
        let words = SecCopyErrorMessageString(status, nil) as String? ?? "error"
        Log.app.error("keychain: could not \(what, privacy: .public): \(words, privacy: .public) (\(status, privacy: .public))")
        throw KeeperError.Failed(reason: "\(words) (\(status))")
    }
}
