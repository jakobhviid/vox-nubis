import SwiftUI
import Translation

/// The anchor of Translate's panel over a message (`TimelineTable.showTranslation`): nothing to see, it presents the
/// system's Translation panel (`translationPresentation`) as it appears, and is taken away once the panel closes.
struct TranslationAnchor: View {
    let text: String
    let closed: () -> Void
    @State private var shown = false

    var body: some View {
        Color.clear
            .translationPresentation(isPresented: $shown, text: text)
            .task { shown = true }
            .onChange(of: shown) { _, now in if !now { closed() } }
    }
}

/// The anchor's hosting view, which takes no clicks: the message under it stays the pointer's.
final class TranslationAnchorView: NSHostingView<TranslationAnchor> {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}
