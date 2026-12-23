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
        case .UntrustedCertificate(let host, let fingerprint):
            return "The certificate of \(host) is not trusted. Its SHA-256 fingerprint is \(fingerprint)."
        case .Refused(let status):
            return "The server answered with status \(status)."
        case .Failed(let reason):
            return reason
        }
    }
}

extension ServerStatus {
    /// Whether the person can sign in to it: an installed Nextcloud, not in maintenance or waiting for an upgrade.
    public var isReady: Bool { installed && !maintenance && !needsDbUpgrade }
}
