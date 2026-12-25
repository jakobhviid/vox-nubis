// The version a person reads in About and Sparkle's window, with the build number beside it (check.py, `version`;
// AppVersion.swift).

import Foundation
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ condition: Bool, _ what: String) {
    if !condition {
        failures += 1
        print("FAIL: \(what)")
    }
}

@main
struct VersionChecks {
    static func main() {
        let numbers = ["CFBundleShortVersionString": "1.2.0"]
        expect(AppVersion.full(numbers.merging(["VoxFullVersion": "1.2.0-beta.4"]) { $1 }) == "1.2.0-beta.4",
               "a beta is named with its suffix")
        expect(AppVersion.full(numbers.merging(["VoxFullVersion": "1.2.0"]) { $1 }) == "1.2.0", "a release by its numbers")
        expect(AppVersion.full(numbers.merging(["VoxFullVersion": "1.2.0-dev"]) { $1 }) == "1.2.0-dev",
               "Vox Nubis Dev says it is a build of one's own")
        expect(AppVersion.full(numbers) == "1.2.0", "without the key, the numbers")
        expect(AppVersion.full(numbers.merging(["VoxFullVersion": ""]) { $1 }) == "1.2.0", "an empty key, the numbers")
        expect(AppVersion.full(numbers.merging(["VoxFullVersion": " "]) { $1 }) == "1.2.0", "a blank key, the numbers")
        expect(AppVersion.full(numbers.merging(["VoxFullVersion": "$(VOX_FULL_VERSION)"]) { $1 }) == "1.2.0",
               "a key never filled in, the numbers")
        expect(AppVersion.full([:]) == "?", "nothing at all, a question mark")
        let mixed: [String: Any] = ["CFBundleShortVersionString": "1.2.0", "VoxFullVersion": 12]
        expect(AppVersion.full(mixed) == "1.2.0", "a key that is not text, the numbers")

        let build: [String: Any] = ["CFBundleShortVersionString": "2.0.0", "VoxFullVersion": "2.0.0", "CFBundleVersion": "202612251530"]
        expect(AppVersion.shown(build) == "2.0.0 (build 202612251530)", "the build number beside the version")
        expect(AppVersion.shown(numbers) == "1.2.0", "without a build number, the version alone")
        expect(AppVersion.shown(version: "2.0.0", build: "$(CURRENT_PROJECT_VERSION)") == "2.0.0", "a build number never filled in, none")
        expect(AppVersion.shown(version: "2.0.0", build: "202612260900") == "2.0.0 (build 202612260900)", "an update's, as Sparkle's window shows it")

        print(failures == 0 ? "version: all checks passed" : "version: \(failures) failed")
        exit(failures == 0 ? 0 : 1)
    }
}
