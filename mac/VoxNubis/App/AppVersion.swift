import Foundation

/// The version a person reads, in About and Sparkle's window (SPEC.md, "Names"; ARCHITECTURE.md, "Updates with
/// Sparkle"). `CFBundleShortVersionString` holds only the numbers, as Apple's rule has it (1.2.0 for 1.2.0-beta.4), so
/// the whole version is in a key of Vox Nubis's own, `VoxFullVersion`: the release line's from `mac/build-rust.sh`,
/// with `-dev` in Vox Nubis Dev (project.yml's `VOX_VERSION_SUFFIX`).
enum AppVersion {
    static let key = "VoxFullVersion"

    /// This build's whole version.
    static var full: String { full(Bundle.main.infoDictionary ?? [:]) }

    /// The whole version in an Info.plist's values; its numbers alone where the key is missing or empty, or was never
    /// filled in (a `$(...)` left by a build without `mac/build-rust.sh`'s version).
    static func full(_ info: [String: Any]) -> String {
        if let full = (info[key] as? String)?.trimmingCharacters(in: .whitespaces), !full.isEmpty, !full.contains("$(") {
            return full
        }
        return info["CFBundleShortVersionString"] as? String ?? "?"
    }
}
