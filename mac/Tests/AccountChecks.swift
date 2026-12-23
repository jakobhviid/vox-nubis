// The account as the app drives it (check.py, `account`): the bridge's `Account` with a keeper and a listener of
// Swift's, its events through an AsyncStream as AccountModel reads them, and signing in where nothing answers. The
// Keychain itself needs the signed app's access group, so it is checked in the app (the mac-test-vm skill).

import Foundation
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

final class MemoryKeeper: CredentialKeeper, @unchecked Sendable {
    private let lock = NSLock()
    private var kept: [String: Credential] = [:]
    func save(accountKey: String, credential: Credential) throws { lock.withLock { kept[accountKey] = credential } }
    func load(accountKey: String) throws -> Credential? { lock.withLock { kept[accountKey] } }
    func delete(accountKey: String) throws { lock.withLock { _ = kept.removeValue(forKey: accountKey) } }
}

final class StreamListener: AccountListener {
    let continuation: AsyncStream<AccountEvent>.Continuation
    init(_ continuation: AsyncStream<AccountEvent>.Continuation) { self.continuation = continuation }
    func event(event: AccountEvent) { continuation.yield(event) }
}

@main
struct AccountChecks {
    static func main() async {
        let root = FileManager.default.temporaryDirectory.appending(path: "vox-account-checks-\(getpid())")
        defer { try? FileManager.default.removeItem(at: root) }
        let paths = AccountPaths(config: root.appending(path: "config").path, data: root.appending(path: "data").path,
                                 cache: root.appending(path: "cache").path)
        let (events, continuation) = AsyncStream<AccountEvent>.makeStream()
        let account = Account(paths: paths, listener: StreamListener(continuation), keeper: MemoryKeeper())

        expect(account.start() == nil, "nothing kept, nothing to start")
        expect(account.details() == nil && !account.connected(), "not signed in")

        // The network, as NWPathMonitor tells it, from another thread: the banner's events come in order.
        DispatchQueue.global().async {
            account.networkChanged(available: false)
            account.networkChanged(available: true)
        }
        var told: [AccountEvent] = []
        for await event in events {
            told.append(event)
            if told.count == 2 { break }
        }
        expect(told == [.bannerChanged(banner: .offline), .bannerChanged(banner: nil)], "the banner came and went: \(told)")

        // Port 9 (discard) on loopback: nothing listens there.
        do {
            _ = try await account.beginSignIn(typed: "http://127.0.0.1:9", cancel: Cancel())
            expect(false, "nothing answers on port 9")
        } catch let error as BridgeError {
            if case .Unreachable = error {} else { expect(false, "port 9 is unreachable: \(error)") }
        } catch {
            expect(false, "the error is the bridge's: \(error)")
        }

        // Cancelled before it starts: it ends at once, as Cancel does for the person.
        let cancel = Cancel()
        cancel.cancel()
        do {
            _ = try await account.beginSignIn(typed: "http://127.0.0.1:9", cancel: cancel)
            expect(false, "a cancelled sign-in does not go on")
        } catch BridgeError.Cancelled {
        } catch {
            expect(false, "a cancelled sign-in says so: \(error)")
        }
        expect(BridgeError.NotInstalled.localizedDescription == "The server is not set up yet.", "the bridge's kinds are worded by the core")
        expect(!account.trust(fingerprint: "AB:CD"), "a fingerprint never shown is not trusted")
        expect(!account.signOut(), "nothing to sign out of")

        print(failures == 0 ? "account: all checks passed" : "account: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
