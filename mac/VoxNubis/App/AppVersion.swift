import Foundation
import VoxCore

/// The version a person reads, in About and Sparkle's window (SPEC.md, "Names"; ARCHITECTURE.md, "Updates with
/// Sparkle"): the version with the build number beside it, "2.0.0 (build 202612251530)", as Linux's About has it. The
/// version has no channel in it, as one build goes to beta and then to stable unchanged (ARCHITECTURE.md, "Releases"),
/// so the build number is what tells two builds of one version apart. The version is in a key of Vox Nubis's own,
/// `VoxFullVersion`: the release line's from `mac/build-rust.sh`, with `-dev` in Vox Nubis Dev (project.yml's
/// `VOX_VERSION_SUFFIX`); the build number is `CFBundleVersion`, the build's UTC time.
enum AppVersion {
    static let key = "VoxFullVersion"

    /// This build's version.
    static var full: String { full(Bundle.main.infoDictionary ?? [:]) }

    /// This build's version with its build number beside it, as About and Sparkle's window show it.
    static var shown: String { shown(Bundle.main.infoDictionary ?? [:]) }

    /// The version in an Info.plist's values; its numbers alone where the key is missing or empty, or was never filled
    /// in (a `$(...)` left by a build without `mac/build-rust.sh`'s version).
    static func full(_ info: [String: Any]) -> String {
        if let full = (info[key] as? String)?.trimmingCharacters(in: .whitespaces), !full.isEmpty, !full.contains("$(") {
            return full
        }
        return info["CFBundleShortVersionString"] as? String ?? "?"
    }

    /// The version in an Info.plist's values with its build number beside it, where it has one.
    static func shown(_ info: [String: Any]) -> String {
        shown(version: full(info), build: info["CFBundleVersion"] as? String)
    }

    /// A version with a build number beside it, "2.0.0 (build 202612251530)"; the version alone without one.
    static func shown(version: String, build: String?) -> String {
        guard let build = build?.trimmingCharacters(in: .whitespaces), !build.isEmpty, !build.contains("$(") else { return version }
        return tr("{version} (build {build})", ["version": version, "build": build],
                  comment: "The version in About, then the build's number, the time it was built: 2.0.0 (build 202612251530).")
    }
}
