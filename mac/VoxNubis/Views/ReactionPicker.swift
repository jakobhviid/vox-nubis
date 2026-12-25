import AppKit
import SwiftUI
import VoxCore

/// Add Reaction…'s popover (docs/mac-design.md, "Reactions"): the six quick reactions (the person's most used, then
/// Talk's usual ones, from the core), a search field into the full emoji set, and the set under it. The search field
/// has the focus, so a typed word finds an emoji and Return picks the first found. A click or Return reacts and closes
/// it; Escape closes it. Set Status Message… chooses its emoji with it too, without the quick row, and with No Emoji
/// where one is chosen (`remove`).
struct ReactionPicker: View {
    let quick: [String]
    let pick: (String) -> Void
    var remove: (() -> Void)?
    @State private var query = ""
    @FocusState private var searching: Bool

    var body: some View {
        let found = EmojiSet.matching(query)
        VStack(alignment: .leading, spacing: 10) {
            if !quick.isEmpty {
                HStack(spacing: 2) {
                    ForEach(quick, id: \.self) { emoji in
                        Button { pick(emoji) } label: {
                            Text(emoji).font(.system(size: 26)).frame(width: 40, height: 38)
                        }
                        .buttonStyle(.borderless)
                        .help(EmojiSet.name(emoji))
                        .accessibilityLabel(EmojiSet.name(emoji))
                    }
                }
            }
            TextField(tr("Search Emoji", comment: "The reaction picker's search field, empty, and its name for VoiceOver."), text: $query)
                .textFieldStyle(.roundedBorder)
                .focused($searching)
                .onSubmit { if let first = found.first { pick(first.emoji) } }
                .accessibilityLabel(tr("Search Emoji", comment: "The reaction picker's search field, empty, and its name for VoiceOver."))
            ScrollView {
                LazyVGrid(columns: Array(repeating: GridItem(.fixed(30), spacing: 2), count: 8), spacing: 2) {
                    ForEach(found, id: \.emoji) { entry in
                        Button { pick(entry.emoji) } label: {
                            Text(entry.emoji).font(.system(size: 20)).frame(width: 30, height: 30)
                        }
                        .buttonStyle(.borderless)
                        .help(entry.name)
                        .accessibilityLabel(entry.name)
                    }
                }
            }
            .frame(height: 170)
            .overlay {
                if found.isEmpty {
                    Text(tr("No Emoji Found", comment: "The reaction picker when its search finds nothing.")).foregroundStyle(.secondary)
                }
            }
            if let remove {
                Divider()
                Button(tr("No Emoji", comment: "The emoji picker's button that takes a conversation's emoji away."), action: remove)
                    .buttonStyle(.borderless)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
        }
        .padding(12)
        .frame(width: 276)
        .onAppear { searching = true }
    }
}

/// The full emoji set, from Unicode's own properties: every character that shows as an emoji by default, and those
/// that do with the emoji variation selector, each with its Unicode name to search by. Nothing bundled: the system's
/// emoji font draws them.
enum EmojiSet {
    struct Entry {
        let emoji: String
        /// Its Unicode name in lower case ("thumbs up sign").
        let name: String
    }

    /// Smileys and people first, then the rest of the emoji blocks.
    private static let blocks: [ClosedRange<UInt32>] = [
        0x1F600...0x1F64F, 0x1F910...0x1F9FF, 0x1FA70...0x1FAFF, 0x1F300...0x1F5FF, 0x1F680...0x1F6FF, 0x2600...0x27BF,
    ]

    static let all: [Entry] = {
        var entries: [Entry] = []
        for block in blocks {
            for value in block {
                guard let scalar = Unicode.Scalar(value), scalar.properties.isEmoji, let name = scalar.properties.name else { continue }
                // Skin tone modifiers alone are not reactions.
                if scalar.properties.isEmojiModifier { continue }
                let emoji = scalar.properties.isEmojiPresentation ? String(scalar) : String(scalar) + "\u{FE0F}"
                entries.append(Entry(emoji: emoji, name: name.lowercased()))
            }
        }
        return entries
    }()

    /// The entries whose name has every typed word in it, at a word's start; all of them for nothing typed.
    static func matching(_ query: String) -> [Entry] {
        let words = query.lowercased().split(whereSeparator: { $0 == " " || $0 == "-" }).map(String.init)
        guard !words.isEmpty else { return all }
        return all.filter { entry in
            let nameWords = entry.name.split(separator: " ")
            return words.allSatisfy { word in nameWords.contains { $0.hasPrefix(word) } }
        }
    }

    /// An emoji's name for VoiceOver and its tooltip: Unicode's, as a sentence ("Thumbs up sign").
    static func name(_ emoji: String) -> String {
        let name = emoji.unicodeScalars.first?.properties.name?.lowercased() ?? emoji
        return name.prefix(1).uppercased() + name.dropFirst()
    }
}
