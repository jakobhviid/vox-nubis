// The texts in the person's language (check.py, `translations`; ARCHITECTURE.md, "Translations"): the tables
// mac/build-rust.sh wrote from po/ (build/Localization), which check.py puts beside this program, read from its own
// bundle as the app reads its own, under `-AppleLanguages (da)` and `(en)`, which check.py runs it with: Swift's tr(),
// a plural, a context, the values filled in, and the core's texts through the bridge's translator.

import Foundation
import VoxCore

nonisolated(unsafe) var failures = 0
func expect(_ actual: String, _ expected: String, _ what: String) {
    if actual != expected {
        failures += 1
        print("FAIL: \(what): \(actual.debugDescription), not \(expected.debugDescription)")
    }
}

@main
struct TranslationChecks {
    static func main() {
        Translation.install()
        let danish = Translation.current == "da"
        print("language: \(Translation.current), of \(Bundle.main.localizations.sorted())")
        let expected = ProcessInfo.processInfo.arguments.contains("(da)") ? "da" : "en"
        expect(Translation.current, expected, "the language chosen")

        expect(tr("Cancel", comment: "check"), danish ? "Annuller" : "Cancel", "a text")
        expect(tr("Pin", context: "verb", comment: "check"), danish ? "Fastgør" : "Pin", "a text in a context")
        expect(tr("Quit {app}", ["app": "Vox Nubis"], comment: "check"), danish ? "Afslut Vox Nubis" : "Quit Vox Nubis",
               "a text with a value")
        expect(tr(one: "{count} file", other: "{count} files", count: 1, comment: "check"), danish ? "1 fil" : "1 file",
               "a plural's one")
        expect(tr(one: "{count} file", other: "{count} files", count: 3, comment: "check"), danish ? "3 filer" : "3 files",
               "a plural's other")
        expect(tr("A text no catalog has", comment: "check"), "A text no catalog has", "a text not translated")

        // The core's own texts, through the bridge's translator.
        expect(palettePlaceholder(messages: true), danish ? "Søg i beskeder" : "Search messages", "the core's text")
        expect(paletteMoreResults(count: 2), danish ? "2 resultater mere" : "2 more results", "the core's plural")
        expect(paletteMoreResults(count: 1), danish ? "1 resultat mere" : "1 more result", "the core's plural's one")
        expect(String(product().notice.prefix(24)), danish ? "Vox Nubis er et uafhængi" : "Vox Nubis is an independ",
               "the core's notice, as the sign-in page shows it")

        if failures > 0 {
            print("\(failures) failed")
            exit(1)
        }
        print("translations: all passed (\(Translation.current))")
    }
}
