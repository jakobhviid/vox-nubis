import SwiftUI
import VoxCore

/// The connection's banner (docs/mac-design.md, "The sidebar": offline, the server unreachable or in maintenance),
/// with Try Again: a row of the list or form it is in, the symbol saying what is wrong, with no tinted fill, as the
/// system's sidebars and forms draw a status (HIG, "Toolbars": reduce custom backgrounds; "Materials": no Liquid Glass
/// in the content layer).
struct ConnectionBanner: View {
    let banner: Banner
    let retry: () -> Void

    var body: some View {
        LabeledContent {
            Button(tr("Try Again", comment: "The button on the banner over the list when the server cannot be reached."), action: retry)
                .controlSize(.small)
        } label: {
            Label {
                Text(title).fontWeight(.medium)
            } icon: {
                Image(systemName: symbol).foregroundStyle(.orange)
            }
        }
        .accessibilityElement(children: .combine)
    }

    /// The core's words, as Linux's banner says them (`vox_core::connection::Banner`).
    private var title: String { bannerWords(banner: banner) }

    private var symbol: String {
        switch banner {
        case .offline: "wifi.slash"
        case .unreachable: "exclamationmark.icloud"
        case .maintenance: "wrench.and.screwdriver"
        }
    }
}
