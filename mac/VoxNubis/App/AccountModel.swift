import AppKit
import Foundation
import Observation
import VoxCore

/// The account as the window shows it (ROADMAP.md, M3, step 3): signing in with Login Flow v2 in the default browser,
/// the certificate the system does not trust, the account while it runs (the core's driver, through the bridge's
/// `Account`), and signing out. The bridge tells what changes as events, from its own threads; they come here in
/// order through an `AsyncStream`, on the main actor.
@MainActor
@Observable
final class AccountModel {
    enum Phase: Equatable {
        /// Reading what was kept.
        case starting
        /// No account, or it needs signing in again.
        case signIn
        /// Signed in: connected or connecting.
        case signedIn
    }

    private(set) var phase = Phase.starting
    private(set) var details: AccountDetails?
    private(set) var connected = false
    private(set) var banner: Banner?
    private(set) var status: Status?
    private(set) var statusMessage: String?
    /// The status message's emoji, where it has one.
    private(set) var statusIcon: String?
    /// Whether the server has statuses (its user_status app is on); assumed until it says otherwise.
    private(set) var statusesOffered = true

    /// Whether a status or status message can be set now: connected to a server that has statuses.
    var canSetStatus: Bool { connected && statusesOffered }

    /// The conversation list (step 4), over the same account.
    let list: ConversationList

    /// Where signing in is.
    enum SignIn: Equatable {
        case idle
        /// Checking the server and starting the flow.
        case starting
        /// Waiting for the person in the browser, at this page.
        case waiting(URL)
        case failed(String)
    }

    private(set) var signIn = SignIn.idle

    /// What the window says once, above the sign-in or the account: the server signed this Mac out, the Keychain
    /// could not keep the credential.
    var notice: String?

    /// Vox Nubis's default for Unarchive on New Messages was just given as the account's first list came in, or is
    /// asked about where the account has archived conversations: the sidebar's note says so, or asks, until answered
    /// or closed (`UnarchiveNote`).
    var unarchiveNote: UnarchiveNoteKind?

    /// Added in this run and not yet given the app's values of Talk's settings (`AppModel.giveAppValues`).
    var justAdded = false

    /// A certificate the system does not trust, shown in the certificate sheet until the person answers.
    var certificate: Certificate?
    /// Whether the certificate came from signing in, which starts again once it is trusted.
    private var certificateSigningIn: String?

    /// Set Status Message…'s sheet shows (the account's menu at the sidebar's foot, the menu bar, Go To).
    var editingStatusMessage = false

    /// Signed in in this run, from the sign-in window: the main window grows to its own size once.
    var signedInThisRun = false

    /// The Open at Login sheet, after the first sign-in.
    var offerOpenAtLogin = false
    /// Whether the person was asked already: once, after the first sign-in (docs/mac-design.md).
    private static let offeredKey = "openAtLoginOffered"

    let account: Account
    private let network = NetworkWatch()
    private var cancel: Cancel?

    /// The key of the account kept after the first that this one starts with; none for the primary and one being
    /// added.
    let keptKey: String?

    /// Whether it is the app's primary account (the sidebar's, the sign-in page's).
    var isPrimary: Bool { AppModel.shared.account === self }

    /// An account kept after the first, or one being added, needs signing in again: Settings, Accounts says so.
    private(set) var needsSignIn = false

    init(app: VoxApp, kept: String? = nil) {
        let (events, continuation) = AsyncStream<AccountEvent>.makeStream()
        keptKey = kept
        account = Account.inApp(app: app, listener: Listener(continuation), keeper: Keychain())
        list = ConversationList(account: account)
        Task { [weak self] in
            for await event in events {
                self?.handle(event)
            }
        }
    }

    /// Starts with what was kept, and watches the network and whether the app is in use.
    func start() {
        // The outbox's files, read whether their conversation is open or not (a file kept from the last run).
        account.keepFiles(keeper: OutgoingFiles.shared)
        if let keptKey {
            details = account.startKept(key: keptKey)
        } else {
            details = account.start()
        }
        phase = details == nil ? .signIn : .signedIn
        if keptKey == nil, let details { list.signedIn(key: details.key) }
        Log.app.info("account: \(self.details == nil ? "none kept" : "kept, connecting", privacy: .public)")
        let account = account
        network.start { available in account.networkChanged(available: available) }
        account.setInUse(inUse: NSApp.isActive)
        let center = NotificationCenter.default
        center.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { _ in
            account.setInUse(inUse: true)
        }
        center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { _ in
            account.setInUse(inUse: false)
        }
    }

    // MARK: Signing in

    /// The server's status at a typed address, accepting the certificates trusted while signing in.
    func serverStatus(_ typed: String) async throws -> ServerStatus {
        try await account.serverStatus(typed: typed)
    }

    /// Signs in at the typed address: the server checked, the default browser opened at Nextcloud's own page, and
    /// waiting until the person has signed in there.
    func signIn(at typed: String) async {
        cancel?.cancel()
        let cancel = Cancel()
        self.cancel = cancel
        signIn = .starting
        notice = nil
        do {
            let login = try await account.beginSignIn(typed: typed, cancel: cancel)
            guard let page = URL(string: login) else { throw BridgeError.Failed(reason: "", kind: .unreadable) }
            Log.app.info("sign-in: opening the browser at \(page.host() ?? "?", privacy: .public)")
            NSWorkspace.shared.open(page)
            signIn = .waiting(page)
            let details = try await account.finishSignIn(cancel: cancel)
            guard self.cancel === cancel else { return }
            self.details = details
            signIn = .idle
            phase = .signedIn
            needsSignIn = false
            Log.app.info("sign-in: signed in to \(details.server, privacy: .public)")
            // One more account, beside the primary: into the list, no first-run questions.
            guard isPrimary else {
                AppModel.shared.added(self)
                NSApp.activate()
                return
            }
            signedInThisRun = true
            list.signedIn(key: details.key)
            // Back from the browser, in front, where the Open at Login sheet can be answered.
            NSApp.activate()
            if !UserDefaults.standard.bool(forKey: Self.offeredKey) && LoginItem.helper.status != .enabled {
                offerOpenAtLogin = true
            }
        } catch BridgeError.UntrustedCertificate(let certificate) {
            guard self.cancel === cancel else { return }
            signIn = .idle
            certificateSigningIn = typed
            self.certificate = certificate
            Log.app.info("sign-in: the certificate of \(certificate.host, privacy: .public) is not trusted")
        } catch BridgeError.Cancelled {
            Log.app.info("sign-in: cancelled")
        } catch {
            guard self.cancel === cancel else { return }
            signIn = .failed(error.localizedDescription)
            Log.app.error("sign-in failed: \(error.localizedDescription, privacy: .public)")
        }
    }

    /// Cancel, while waiting for the browser.
    func cancelSignIn() {
        cancel?.cancel()
        cancel = nil
        signIn = .idle
    }

    // MARK: Certificates

    /// Trust This Certificate: by the fingerprint the person was shown. Signing in starts again with it; connecting
    /// goes on.
    func trustCertificate() {
        guard let certificate else { return }
        self.certificate = nil
        let trusted = account.trust(fingerprint: certificate.fingerprint)
        Log.app.info("certificate of \(certificate.host, privacy: .public) trusted: \(trusted, privacy: .public)")
        if let typed = certificateSigningIn {
            certificateSigningIn = nil
            Task {
                await AppModel.shared.check()
                await signIn(at: typed)
            }
        }
    }

    /// The certificate sheet's Server row: the host, with the port where the address it was met at names one
    /// ("localhost:8443"), as the sign-in page's address has it. Client Push's host, whose address the app does not
    /// hold, shows alone.
    var certificateServer: String {
        guard let certificate else { return "" }
        let address = certificateSigningIn.flatMap { try? serverAddress(typed: $0) } ?? details?.server
        guard certificate.usedFor == nil, let address, let url = URL(string: address), let port = url.port,
              url.host(percentEncoded: false)?.lowercased().trimmingCharacters(in: CharacterSet(charactersIn: "[]")) == certificate.host.lowercased()
        else { return certificate.host }
        return certificate.host.contains(":") ? "[\(certificate.host)]:\(port)" : "\(certificate.host):\(port)"
    }

    func declineCertificate() {
        guard let certificate else { return }
        self.certificate = nil
        if certificateSigningIn == nil {
            notice = tr("Not connected: the certificate of {host} is not trusted.", ["host": certificate.host], comment: "A notice in the sidebar when the server's certificate was not trusted. {host} is the server's name.")
        }
        certificateSigningIn = nil
    }

    // MARK: The account

    func retry() {
        account.retry()
    }

    /// Signs out: the app password revoked on the server, the Keychain item and the account's files gone.
    func signOut() {
        let toldServer = account.signOut()
        Log.app.info("signed out, the server told: \(toldServer, privacy: .public)")
        afterSignOut()
        details = nil
        connected = false
        banner = nil
        status = nil
        statusMessage = nil
        statusIcon = nil
        list.clear()
        Notifier.shared.clear()
        Background.shared.refresh()
        phase = .signIn
        if !toldServer {
            notice = tr("Signed out on this Mac. The app password could not be revoked while not connected: remove it in your Nextcloud's settings, Security.", comment: "A notice after signing out while not connected. Security is the name of a page in Nextcloud's personal settings.")
        }
    }

    /// After a sign-out, by the person or by the server: the sign-in page's address field holds the server signed out
    /// of, unless something is typed there already, and the pictures drawn for the account are forgotten.
    private func afterSignOut() {
        // Spotlight's conversations go with the account.
        Spotlight.shared.signedOut()
        // The share extension's list and inbox too.
        ShareInbox.shared.signedOut()
        // The next sign-in may be another person's: their pictures are drawn anew, not the last one's.
        Pictures.shared.forgetAll()
        unarchiveNote = nil
        guard let server = details?.server, AppModel.shared.typedAddress.isEmpty else { return }
        AppModel.shared.typedAddress = server.hasSuffix("/") ? String(server.dropLast()) : server
    }

    /// Sets the account's status (the sidebar's foot, the app menu); the server's then follows as `ownStatus`.
    func setStatus(_ status: Status) {
        Task {
            do {
                try await account.setStatus(status: status)
                Log.app.info("account: status set to \(String(describing: status), privacy: .public)")
            } catch {
                // The accounts it failed for are named, with more than one.
                list.failure = error.sayingAsGiven(.setPresence)
                Log.app.error("account: setting the status failed: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// Set Status Message…'s Set: the message with its emoji, or the suggestion picked, until the Clear After choice;
    /// nothing typed clears it (the core decides, `changeStatusMessage`). The server's then follows as `ownStatus`.
    func changeStatusMessage(message: String, icon: String?, picked: StatusSuggestion?, clearChoice: Int) {
        Task {
            do {
                try await account.changeStatusMessage(message: message, icon: icon, picked: picked, clearChoice: UInt32(clearChoice),
                                                      clock: SystemClock.shared)
                Log.app.info("account: status message set")
            } catch {
                let cleared = message.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
                list.failure = error.saying(cleared ? .clearStatus : .setStatus)
                Log.app.error("account: setting the status message failed: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// Clear Message: the message and its emoji gone, the status kept.
    func clearStatusMessage() {
        Task {
            do {
                try await account.clearStatusMessage()
                Log.app.info("account: status message cleared")
            } catch {
                list.failure = error.saying(.clearStatus)
                Log.app.error("account: clearing the status message failed: \(error.localizedDescription, privacy: .public)")
            }
        }
    }

    /// Open at Login, or Not Now: asked once.
    func answerOpenAtLogin(_ open: Bool) {
        offerOpenAtLogin = false
        UserDefaults.standard.set(true, forKey: Self.offeredKey)
        Log.app.info("open at login offered, answered \(open ? "open at login" : "not now", privacy: .public)")
        // Turned on only by this yes, kept with the settings as Settings' switch keeps it.
        if open { SettingsModel.shared.setOpenAtLogin(true) }
        AppModel.shared.refreshLoginItems()
    }

    // MARK: Events

    private func handle(_ event: AccountEvent) {
        switch event {
        case .connected:
            connected = true
            details = account.details()
            phase = .signedIn
            notice = nil
            needsSignIn = false
            if isPrimary, let details { list.signedIn(key: details.key) }
            // The server's name came with it: the labels follow.
            AppModel.shared.relabel()
            AppModel.shared.giveAppValues(to: self)
            Log.app.info("account: connected")
            // The Dock's badge and the notifications need leave to notify, asked once signed in.
            Background.shared.askToNotify()
        // The primary too, where another account is kept and the primary is known (SPEC.md, "More than one
        // account"): the window, the other accounts' conversations, Spotlight and the share inbox stay, and
        // Settings, Accounts says to sign in to it again.
        case .signInNeeded where !isPrimary || (details != nil && !AppModel.shared.others.isEmpty):
            connected = false
            needsSignIn = true
            Log.app.info("account: an account needs signing in, the others go on")
        case .signInNeeded:
            connected = false
            phase = .signIn
            Log.app.info("account: sign-in needed")
        case .credentialNotKept(let reason):
            notice = tr("The credential could not be kept in the Keychain ({reason}). You will be asked to sign in again at the next start.", ["reason": reason], comment: "A notice when the sign-in could not be stored. {reason} is the system's words for why, in English.")
            Log.app.error("account: credential not kept: \(reason, privacy: .public)")
        case .connectFailed:
            connected = false
        case .untrustedCertificate(let certificate):
            // Asked once at a time; a sign-in's own question comes first.
            guard self.certificate == nil else { return }
            certificateSigningIn = nil
            self.certificate = certificate
            Log.app.info("account: the certificate of \(certificate.host, privacy: .public) is not trusted")
        case .bannerChanged(let banner):
            self.banner = banner
            Log.app.info("account: banner \(banner.map { "\($0)" } ?? "none", privacy: .public)")
        case .listUpdated(let removed):
            // Every account's conversations are in the primary's list.
            AppModel.shared.account.list.listUpdated(removed: removed)
            Background.shared.refresh()
            // A call follows breakout rooms opening and closing, as the list shows them.
            CallModel.shared.listUpdated()
            // The Focus as it is now, for the next list's rings.
            Notifier.shared.readFocus()
        case .signedOutByServer where !isPrimary || !AppModel.shared.others.isEmpty:
            connected = false
            needsSignIn = true
            if isPrimary {
                notice = tr("The server no longer accepts this sign-in: sign in again.", comment: "A notice on the sign-in page after the server revoked the app password.")
            }
            Log.app.info("account: an account signed out by the server, the others go on")
        case .signedOutByServer:
            afterSignOut()
            connected = false
            phase = .signIn
            notice = tr("The server no longer accepts this sign-in: sign in again.", comment: "A notice on the sign-in page after the server revoked the app password.")
            Notifier.shared.clear()
            Log.app.info("account: signed out by the server")
        case .ownStatus(let status, let message, let icon, let offered):
            self.status = status
            statusMessage = message
            statusIcon = icon
            statusesOffered = offered
            Log.app.info("account: status \(status.map { "\($0)" } ?? "none", privacy: .public)")
        case .notify(let notifications):
            Notifier.shared.post(notifications, account: isPrimary ? nil : details?.key)
        case .withdraw(let ids):
            Notifier.shared.withdraw(ids, account: isPrimary ? nil : details?.key)
        case .calls:
            Notifier.shared.draw(account.takeCalls())
            Background.shared.refresh()
        case .callNotice(let text):
            notice = text
            Log.app.info("account: a call's notice")
        case .unarchiveDefaultGiven where !isPrimary, .unarchiveDefaultAsk where !isPrimary:
            Log.app.info("account: Unarchive on New Messages for another account, not asked in the sidebar")
        case .unarchiveDefaultGiven:
            unarchiveNote = .given
            Log.app.info("account: the default for Unarchive on New Messages was given; the sidebar says so")
        case .unarchiveDefaultAsk:
            unarchiveNote = .ask
            Log.app.info("account: the default for Unarchive on New Messages is asked about; the sidebar asks")
        case .intents:
            // What was asked without waiting ended: a refusal is said once, at the sidebar's top, as the row's own
            // actions say theirs; what went shows already.
            for outcome in account.takeOutcomes() {
                guard let failed = outcome.failed else { continue }
                AppModel.shared.account.list.failure = failed
                Log.app.info("account: intent \(outcome.intent, privacy: .public) failed")
            }
        }
    }

    /// The account's folders, in the app's container: `Application Support/config` and `data`, `Caches/account`.
    static func paths() -> AccountPaths {
        let files = FileManager.default
        let support = files.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        let caches = files.urls(for: .cachesDirectory, in: .userDomainMask)[0]
        return AccountPaths(config: support.appending(path: "config").path(percentEncoded: false),
                            data: support.appending(path: "data").path(percentEncoded: false),
                            cache: caches.appending(path: "account").path(percentEncoded: false))
    }
}

/// The bridge's events into the stream the model reads, in the order they come.
private final class Listener: AccountListener {
    let continuation: AsyncStream<AccountEvent>.Continuation

    init(_ continuation: AsyncStream<AccountEvent>.Continuation) {
        self.continuation = continuation
    }

    func event(event: AccountEvent) {
        continuation.yield(event)
    }
}

/// The sidebar's note about Unarchive on New Messages: the default given, or the question where the account has
/// archived conversations.
enum UnarchiveNoteKind {
    case given, ask
}
