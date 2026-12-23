import Foundation

/// The bridge's errors in the person's words (ARCHITECTURE.md, "The Mac"): the core holds no translation, so each kind
/// is worded here, quoting only what a kind carries in the server's or the system's own words. English until the
/// catalogs in po/ come (ARCHITECTURE.md, "Translations").
extension BridgeError: LocalizedError {
    public var errorDescription: String? {
        switch self {
        case .NotAnAddress(let reason):
            return "This is not a server address (\(reason))."
        case .Unreachable(let reason):
            return reason.isEmpty ? "The server did not answer in time." : "The server cannot be reached: \(reason)."
        case .UntrustedCertificate(let certificate):
            return "The certificate of \(certificate.host) is not trusted yet. Sign In shows it before anything is trusted."
        case .Refused(let status):
            return "The server answered with status \(status)."
        case .Maintenance:
            return "The server is in maintenance. Try again later."
        case .NotInstalled:
            return "The server is not set up yet."
        case .TalkNotEnabled:
            return "Nextcloud Talk is not enabled for this account on the server."
        case .Expired:
            return "The sign-in in the browser was not finished in time. Sign in again."
        case .OtherServer(let server):
            return "The server answered for another address (\(server)) than the one you signed in to."
        case .Cancelled:
            return "Cancelled."
        case .Failed(let reason):
            return reason
        }
    }
}

extension ServerStatus {
    /// Whether the person can sign in to it: an installed Nextcloud, not in maintenance or waiting for an upgrade.
    public var isReady: Bool { installed && !maintenance && !needsDbUpgrade }
}
