// The person's language (ARCHITECTURE.md, "Translations"): the texts the Mac app shows, looked up in the `VoxNubis`
// tables `po/i18n.py apple` writes from po/, the catalogs Linux reads too, so a text the Mac shares with Linux is one
// entry with one translation. Each text is marked with tr() and a comment for whoever translates it, which
// `po/i18n.py extract` puts beside it in the catalogs:
//
//     tr("Sign In", comment: "The button that signs in to the server typed above it.")
//     tr("Pin", context: "verb", comment: "The message menu's item that keeps the message at the top.")
//     tr("Call in {name}", ["name": name], comment: "{name} is the conversation's name.")
//     tr(one: "{count} person", other: "{count} people", count: count, comment: "...")
//
// The English is the key and stays as it is where a language has no translation of it. `{name}` marks a value, which
// a translation may move; the values are filled in after the lookup. The core's own texts come through the same
// tables: the bridge asks them through `TextLookup`, which `Translation.install()` gives it as the app starts.
// The language is the one macOS chose for the app: System Settings' language for Vox Nubis, or the first of the
// system's languages it has, English when it has none of them.

import Foundation

/// A text in the person's language.
public func tr(_ text: String, context: String? = nil, comment: StaticString) -> String {
    Translation.look(text, context: context)
}

/// A text in the person's language, its `{name}` placeholders filled in with `values`.
public func tr(_ text: String, _ values: KeyValuePairs<String, any CustomStringConvertible>, context: String? = nil,
               comment: StaticString) -> String {
    Translation.fill(Translation.look(text, context: context), values)
}

/// A text marked for translation where it is written rather than here (a table of texts with their comments):
/// looked up where it shows.
public func tr(marked text: String) -> String {
    Translation.look(text, context: nil)
}

/// A text with a count in it, in the form the person's language gives `count`: `one` and `other` are English's, and
/// `{count}` is filled in with the count as the person's locale writes numbers, along with `values`.
public func tr(one: String, other: String, count: Int, _ values: KeyValuePairs<String, any CustomStringConvertible> = [:],
               context: String? = nil, comment: StaticString) -> String {
    let form = Translation.plural(one: one, other: other, count: count, context: context)
    return Translation.fill(form.replacingOccurrences(of: "{count}", with: count.formatted()), values)
}

public enum Translation {
    /// The tables' name in each `<language>.lproj` of the app's resources.
    static let table = "VoxNubis"
    /// What a lookup gives back for a text the table lacks; a text never is it.
    private static let missing = "\u{1}"

    /// A text's key in the tables: the English, or its context and the English joined as gettext joins them.
    static func key(_ text: String, context: String?) -> String {
        context.map { "\($0)\u{4}\(text)" } ?? text
    }

    /// The translation of the text keyed `key`, or nil where the table lacks it.
    static func translation(_ key: String) -> String? {
        let found = Bundle.main.localizedString(forKey: key, value: missing, table: table)
        return found == missing ? nil : found
    }

    static func look(_ text: String, context: String?) -> String {
        translation(key(text, context: context)) ?? text
    }

    /// The form for `count`, its `{count}` left in, or nil where the table lacks the plural.
    static func form(_ key: String, count: Int) -> String? {
        translation(key).map { String.localizedStringWithFormat($0, count) }
    }

    /// The form for `count`: the table's `.stringsdict` picks it by the language's rule; without one, English's.
    static func plural(one: String, other: String, count: Int, context: String?) -> String {
        form(key(one, context: context), count: count) ?? (count == 1 ? one : other)
    }

    static func fill(_ text: String, _ values: KeyValuePairs<String, any CustomStringConvertible>) -> String {
        guard !values.isEmpty else { return text }
        // One pass, so a value that itself holds braces (a conversation named "{count}") goes in as it is.
        var out = ""
        var rest = Substring(text)
        while let open = rest.firstIndex(of: "{") {
            out += rest[..<open]
            let after = rest[rest.index(after: open)...]
            if let close = after.firstIndex(of: "}"), let value = values.first(where: { $0.key == after[..<close] }) {
                out += value.value.description
                rest = after[after.index(after: close)...]
            } else {
                out += "{"
                rest = after
            }
        }
        return out + rest
    }

    /// The language the app's texts are in as it runs, which macOS chose as it started.
    public static var current: String {
        Bundle.main.preferredLocalizations.first ?? "en"
    }

    #if !VOX_SHARE
    /// The core's texts through the same tables, from now on: first thing as the app starts, before any of the
    /// core's texts is shown.
    public static func install() {
        setTextLookup(lookup: BundleLookup())
    }
    #endif
}

// The share extension builds this file alone, without the bridge (`VOX_SHARE`): its texts are Swift's.
#if !VOX_SHARE
/// The tables, for the bridge: the core asks them for its own texts.
final class BundleLookup: TextLookup, @unchecked Sendable {
    func text(key: String) -> String? {
        Translation.translation(key)
    }

    func plural(one: String, count: UInt64) -> String? {
        Translation.form(one, count: Int(clamping: count))
    }
}
#endif
