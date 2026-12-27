import Foundation

/// The bridge's errors in the person's words (SPEC.md, "Errors in words"): the core's sentences, through the bridge
/// (`vox_core::failure`), so the Mac says what Linux says. A failure is worded with what the person tried
/// (`error.saying(.remind)`: "Cannot set the reminder: the server cannot be reached. Try again when the connection is
/// back."); `localizedDescription` alone is for where nothing names it (signing in, a server's status).
extension BridgeError: LocalizedError {
    public var errorDescription: String? {
        let words = errorWords(error: self)
        return words.isEmpty ? nil : words
    }
}

extension Error {
    /// The core's sentence for `attempt` failing with this error. An error of the Mac's own (a file that could not be
    /// written) is worded by its kind.
    public func saying(_ attempt: Attempt) -> String {
        failureWords(attempt: attempt, error: asBridgeError)
    }

    /// The bridge's own sentence where it gave one (something done on every account, naming those it failed for:
    /// "On Work: Cannot set your status: ..."), else [`saying`].
    public func sayingAsGiven(_ attempt: Attempt) -> String {
        if case .Failed(let reason, _) = asBridgeError, !reason.isEmpty { return reason }
        return saying(attempt)
    }

    /// The core's sentence for `attempt` on something named, a file or a person: "Cannot save “a.pdf”: that folder
    /// cannot be written to. Choose another folder."
    public func saying(_ attempt: Attempt, on name: String) -> String {
        failureWordsOn(attempt: attempt, name: name, error: asBridgeError)
    }

    /// The bridge's error, or the Mac's own as one of its kind (the system's words go to the log, never the person).
    public var asBridgeError: BridgeError {
        if let error = self as? BridgeError { return error }
        return .Failed(reason: "", kind: FailureKind.of(self))
    }
}

/// The core's sentence for `attempt` failing in a way the Mac found itself, by its kind: a picture that could not be
/// written to send ("The file was not sent: it could not be read or written on this computer.").
public func failureFound(_ attempt: Attempt, _ kind: FailureKind) -> String {
    failureWords(attempt: attempt, error: .Failed(reason: "", kind: kind))
}

extension FailureKind {
    /// The kind of a failure on this Mac: a file gone, a folder that cannot be written to, a full disk.
    public static func of(_ error: Error) -> FailureKind {
        let error = error as NSError
        if error.domain == NSPOSIXErrorDomain {
            switch Int32(error.code) {
            case ENOENT: return .localMissing
            case EACCES, EPERM, EROFS: return .localDenied
            case ENOSPC: return .localFull
            default: return .local
            }
        }
        guard error.domain == NSCocoaErrorDomain else { return .local }
        switch error.code {
        case NSFileNoSuchFileError, NSFileReadNoSuchFileError:
            return .localMissing
        case NSFileWriteNoPermissionError, NSFileReadNoPermissionError, NSFileWriteVolumeReadOnlyError:
            return .localDenied
        case NSFileWriteOutOfSpaceError:
            return .localFull
        default:
            return .local
        }
    }
}

extension ServerStatus {
    /// Whether the person can sign in to it: an installed Nextcloud, not in maintenance or waiting for an upgrade.
    public var isReady: Bool { installed && !maintenance && !needsDbUpgrade }
}
