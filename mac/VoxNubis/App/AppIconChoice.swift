import AppKit
import SwiftUI
import VoxCore

/// The app icon's look (Settings, Appearance, App Icon; docs/mac-design.md), as Verso's Mac app chooses its own: Grey,
/// the bundle's icon and the default, or Sky, each in the system's light or dark appearance. macOS has no alternate
/// app icons for Finder and Launchpad, and changing the bundle would break its signature, so the look is the picture
/// the Dock and the app switcher show while Vox Nubis runs (`applicationIconImage`), set at launch and whenever the
/// choice or the appearance changes. Sky's pictures are PNG sets the build compiles as alternate app icons
/// (`ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES`, drawn by `mac/make-icons.py --render`). The choice is a user
/// default of the app's, as Verso keeps its own, not a setting of the core's file: it means nothing on Linux.
enum AppIconLook: String, CaseIterable, Identifiable {
    case grey
    case sky

    var id: String { rawValue }

    var title: String {
        switch self {
        case .grey: tr("Grey", comment: "Settings, Appearance, App Icon: the grey look of the app's icon.")
        case .sky: tr("Sky", comment: "Settings, Appearance, App Icon: the sky-blue look of the app's icon.")
        }
    }
}

enum AppIconChoice {
    static let key = "appIcon.look"

    /// The chosen look: Grey unless Sky is chosen.
    static var look: AppIconLook {
        AppIconLook(rawValue: UserDefaults.standard.string(forKey: key) ?? "") ?? .grey
    }

    /// The build's icon name: AppIcon, or AppIconDev for Vox Nubis Dev (project.yml's APP_ICON).
    private static var buildIcon: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleIconName") as? String ?? "AppIcon"
    }

    /// The look's picture in the light or dark appearance: Grey's is the bundle's icon, which follows the appearance
    /// itself; Sky's the PNG set of that appearance.
    static func picture(_ look: AppIconLook, dark: Bool) -> NSImage? {
        switch look {
        case .grey: NSWorkspace.shared.icon(forFile: Bundle.main.bundlePath)
        case .sky: NSImage(named: buildIcon + (dark ? "-SkyDark" : "-Sky"))
        }
    }

    /// The app's appearance, which AppKit keeps on the main actor.
    @MainActor static var isDark: Bool {
        NSApplication.shared.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    }

    @MainActor private static var appearanceObservation: NSKeyValueObservation?

    /// As Vox Nubis starts: the chosen look in the Dock, and again whenever the system's appearance changes.
    @MainActor static func applyAtLaunch() {
        apply()
        appearanceObservation = NSApplication.shared.observe(\.effectiveAppearance) { _, _ in
            Task { @MainActor in apply() }
        }
    }

    /// The chosen look in the Dock and the app switcher; Grey is the bundle's own icon, so no picture.
    @MainActor static func apply() {
        switch look {
        case .grey: NSApplication.shared.applicationIconImage = nil
        case .sky:
            if let image = picture(.sky, dark: isDark) { NSApplication.shared.applicationIconImage = image }
        }
    }
}

/// One look in Settings: its icon at 48 points, ringed in the accent round its square while chosen, as System
/// Settings marks its Appearance, and its name under it.
struct AppIconChoiceTile: View {
    let look: AppIconLook
    let chosen: Bool
    let dark: Bool
    let action: () -> Void

    /// A Mac icon's square is 824 of its 1024 points, in the middle, its corners 185 round: the ring follows the
    /// square rather than the image's edge.
    private static let side: CGFloat = 48
    private static let square = side * 824 / 1024
    private static let gap: CGFloat = 3

    var body: some View {
        Button(action: action) {
            VStack(spacing: 3) {
                Image(nsImage: AppIconChoice.picture(look, dark: dark) ?? NSImage())
                    .resizable()
                    .frame(width: Self.side, height: Self.side)
                    .overlay {
                        RoundedRectangle(cornerRadius: Self.square * 185 / 824 + Self.gap, style: .continuous)
                            .strokeBorder(chosen ? Color.accentColor : .clear, lineWidth: 2.5)
                            .frame(width: Self.square + 2 * Self.gap + 2.5, height: Self.square + 2 * Self.gap + 2.5)
                    }
                Text(look.title)
                    .font(.caption)
                    .foregroundStyle(chosen ? .primary : .secondary)
            }
            .frame(width: 54)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(look.title)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}
