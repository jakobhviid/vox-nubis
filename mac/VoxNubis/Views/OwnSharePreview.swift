import SwiftUI
import VoxCore

/// One's own shared screen as the others see it, small (docs/mac-design.md, "The mini window"): in the mini window's
/// upper right corner under the call's length, and in the call window's stage, while this client shares.
/// Its size is the core's (`mini_call::own_share_size`) for the width of what holds it; the share is fitted into it on
/// black. Its pictures come a few a second, as a copy (`ScreenShare`), and stop with the share.
struct OwnSharePreview: View {
    /// The width of the window or tile it sits in.
    let within: CGFloat
    @State private var model = CallModel.shared

    var body: some View {
        if model.sharing != nil, model.pictured.contains(VideoTiles.ownScreen) {
            let size = miniOwnShareSize(width: Double(within), aspect: 16.0 / 9.0)
            VideoTile(key: VideoTiles.ownScreen, fit: true)
                .frame(width: size.first, height: size.second)
                .background(Color.black)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).strokeBorder(.white.opacity(0.3), lineWidth: 1))
                .shadow(color: .black.opacity(0.4), radius: 4, y: 1)
                .help(miniOwnShareLabel())
                .accessibilityElement()
                .accessibilityLabel(miniOwnShareLabel())
                .accessibilityAddTraits(.isImage)
                .transition(.opacity)
        }
    }
}
