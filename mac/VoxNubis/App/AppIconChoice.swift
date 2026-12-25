import AppKit
import SwiftUI
import VoxCore

/// The app icon's designs on the Mac, by the fill of the square under the cloud (`FILLS` in mac/make-icons.py): Grey,
/// the bundle's icon, first. A design is added as a case here, its fill in make-icons.py and its PNG sets drawn with
/// `--render`; Settings lays the designs out side by side, so a new one takes its place there by itself.
enum AppIconDesign: String, CaseIterable, Identifiable, Sendable {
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

/// The time a design is drawn for: by day, its light fill, or by night, its dark one (the bundle's icon's light and
/// dark appearances), as Linux's App Icon names its drawings.
enum AppIconTime: String, CaseIterable, Identifiable, Sendable {
    case day
    case night

    var id: String { rawValue }

    var title: String {
        switch self {
        case .day: tr("By Day", comment: "Settings, Appearance, App Icon: one of two choices under a mode's icons, the icon drawn by day (light), the other By Night (dark).")
        case .night: tr("By Night", comment: "Settings, Appearance, App Icon: one of two choices under a mode's icons, the icon drawn by night (dark), the other By Day (light).")
        }
    }
}

/// One of the app icon's looks: a design by day or by night, named as a user default (`grey`, `sky-night`). Each build
/// carries a PNG set of each look, named after its app icon (mac/make-icons.py `--render`): AppIcon-Grey,
/// AppIcon-GreyDark, AppIcon-Sky and AppIcon-SkyDark, and the same after AppIconDev in Vox Nubis Dev. They are compiled
/// as alternate app icons (`ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES`), which is how `NSImage(named:)` finds them.
struct AppIconLook: RawRepresentable, Hashable, Identifiable, Sendable {
    var design: AppIconDesign
    var time: AppIconTime

    /// The bundle's icon in the light appearance, and in the dark.
    static let grey = AppIconLook(design: .grey, time: .day)
    static let greyNight = AppIconLook(design: .grey, time: .night)

    /// Every look, design by design.
    static let all: [AppIconLook] = AppIconDesign.allCases.flatMap { design in
        AppIconTime.allCases.map { AppIconLook(design: design, time: $0) }
    }

    init(design: AppIconDesign, time: AppIconTime = .day) {
        self.design = design
        self.time = time
    }

    init?(rawValue: String) {
        guard let look = Self.all.first(where: { $0.rawValue == rawValue }) else { return nil }
        self = look
    }

    var rawValue: String { design.rawValue + (time == .night ? "-night" : "") }

    var id: String { rawValue }

    /// Its PNG set in a build whose app icon is `buildIcon`: AppIcon-Sky, AppIcon-SkyDark.
    func iconName(in buildIcon: String = AppIconChoice.buildIcon) -> String {
        buildIcon + "-" + design.rawValue.prefix(1).uppercased() + design.rawValue.dropFirst() + (time == .night ? "Dark" : "")
    }
}

/// The app icon's looks (Settings, Appearance, App Icon; docs/mac-design.md, "Settings"), as Verso's Mac app chooses
/// its own: one for light mode and one for dark mode. macOS has no alternate app icons for Finder and Launchpad, and
/// changing the bundle would break its signature, so the look is the picture the Dock and the app switcher show while
/// Vox Nubis runs (`applicationIconImage`), set at launch and whenever the choice or the appearance changes. The choices
/// are user defaults of the app's, as Verso keeps its own, not settings of the core's file: they mean nothing on Linux,
/// whose App Icon has drawings of its own.
enum AppIconChoice {
    static let lightKey = "appIcon.light"
    static let darkKey = "appIcon.dark"
    /// The one choice for both modes of the versions before: `sky` stands for Sky by day and by night.
    static let earlierKey = "appIcon.look"

    /// The look in light mode: Grey by day, the bundle's own, unless another is chosen.
    static var light: AppIconLook {
        AppIconLook(rawValue: UserDefaults.standard.string(forKey: lightKey) ?? "") ?? .grey
    }

    /// The look in dark mode: Grey by night, the bundle's own, unless another is chosen.
    static var dark: AppIconLook {
        AppIconLook(rawValue: UserDefaults.standard.string(forKey: darkKey) ?? "") ?? .greyNight
    }

    /// The build's icon name: AppIcon, or AppIconDev for Vox Nubis Dev (project.yml's APP_ICON).
    static var buildIcon: String {
        Bundle.main.object(forInfoDictionaryKey: "CFBundleIconName") as? String ?? "AppIcon"
    }

    /// The look's picture, from its PNG set in this build.
    static func picture(_ look: AppIconLook) -> NSImage? {
        NSImage(named: look.iconName())
    }

    /// What the bundle's own icon shows in that mode: Grey, by day or by night.
    static func bundleIcon(dark: Bool) -> AppIconLook {
        dark ? .greyNight : .grey
    }

    /// Sky chosen in a version with one choice for both modes stays Sky in each, by day and by night; the earlier key
    /// goes. Grey, the default then as now, needs nothing kept.
    static func carryOver(_ defaults: UserDefaults = .standard) {
        guard let earlier = defaults.string(forKey: earlierKey) else { return }
        if earlier == AppIconDesign.sky.rawValue, defaults.string(forKey: lightKey) == nil, defaults.string(forKey: darkKey) == nil {
            defaults.set(AppIconLook(design: .sky).rawValue, forKey: lightKey)
            defaults.set(AppIconLook(design: .sky, time: .night).rawValue, forKey: darkKey)
        }
        defaults.removeObject(forKey: earlierKey)
    }

    /// The app's appearance, which AppKit keeps on the main actor.
    @MainActor static var isDark: Bool {
        NSApplication.shared.effectiveAppearance.bestMatch(from: [.aqua, .darkAqua]) == .darkAqua
    }

    @MainActor private static var appearanceObservation: NSKeyValueObservation?

    /// As Vox Nubis starts: an earlier choice carried over, then the chosen look in the Dock, and again whenever the
    /// system's appearance changes.
    @MainActor static func applyAtLaunch() {
        carryOver()
        apply()
        appearanceObservation = NSApplication.shared.observe(\.effectiveAppearance) { _, _ in
            Task { @MainActor in apply() }
        }
    }

    /// The look of the system's appearance in the Dock and the app switcher; where it is what the bundle's own icon
    /// shows, the bundle's icon itself, with the system's own looks of it.
    @MainActor static func apply() {
        let dark = isDark
        let look = dark ? self.dark : light
        if look == bundleIcon(dark: dark) {
            NSApplication.shared.applicationIconImage = nil
        } else if let image = picture(look) {
            NSApplication.shared.applicationIconImage = image
        }
    }
}

/// App Icon in Settings, Appearance: a row for light mode and one for dark mode, each with the designs side by side as
/// drawn by that row's time, the chosen one ringed in the accent as System Settings marks its Appearance, and By Day or
/// By Night under them; under the rows, that Finder and Launchpad keep Grey.
struct AppIconChoiceSection: View {
    let title: String
    @AppStorage(AppIconChoice.lightKey) private var light = AppIconLook.grey
    @AppStorage(AppIconChoice.darkKey) private var dark = AppIconLook.greyNight
    /// The looks' pictures: the build's catalog, or the PNG sets for the offline check.
    var picture: (AppIconLook) -> NSImage? = AppIconChoice.picture

    var body: some View {
        Section {
            AppIconLookRow(title: tr("Light Mode", comment: "Settings, Appearance, App Icon: the label of the row that chooses the app's icon while the Mac is in light mode."), look: $light, picture: picture)
            AppIconLookRow(title: tr("Dark Mode", comment: "Settings, Appearance, App Icon: the label of the row that chooses the app's icon while the Mac is in dark mode."), look: $dark, picture: picture)
        } header: {
            Text(title)
        } footer: {
            Text(tr("The Dock and the app switcher show them while Vox Nubis runs, as the Mac is in light or dark mode. Finder and Launchpad keep Grey.", comment: "Settings, Appearance, under App Icon. Grey is the name of the icon's first look."))
                .font(.caption)
                .foregroundStyle(.secondary)
        }
        .onChange(of: light) { AppIconChoice.apply() }
        .onChange(of: dark) { AppIconChoice.apply() }
    }
}

/// One mode's look: the designs as drawn by its time, and By Day or By Night as a small segmented control.
struct AppIconLookRow: View {
    let title: String
    @Binding var look: AppIconLook
    let picture: (AppIconLook) -> NSImage?

    var body: some View {
        LabeledContent(title) {
            VStack(alignment: .trailing, spacing: 6) {
                HStack(alignment: .top, spacing: 4) {
                    ForEach(AppIconDesign.allCases) { design in
                        let shown = AppIconLook(design: design, time: look.time)
                        AppIconChoiceTile(title: design.title, chosen: design == look.design, picture: picture(shown)) {
                            look.design = design
                        }
                    }
                }
                Picker(tr("Time of Day", comment: "Settings, Appearance, App Icon: the hidden label, read by VoiceOver, of the choice of the icon drawn By Day or By Night."), selection: $look.time) {
                    ForEach(AppIconTime.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .controlSize(.small)
                .fixedSize()
            }
        }
    }
}

/// One design: its icon at 48 points, ringed in the accent round its square while chosen, and its name under it.
struct AppIconChoiceTile: View {
    let title: String
    let chosen: Bool
    let picture: NSImage?
    let action: () -> Void

    /// A Mac icon's square is 824 of its 1024 points, in the middle, its corners 185 round: the ring follows the
    /// square rather than the image's edge.
    private static let side: CGFloat = 48
    private static let square = side * 824 / 1024
    private static let gap: CGFloat = 3

    var body: some View {
        Button(action: action) {
            VStack(spacing: 3) {
                Image(nsImage: picture ?? NSImage())
                    .resizable()
                    .frame(width: Self.side, height: Self.side)
                    .overlay {
                        RoundedRectangle(cornerRadius: Self.square * 185 / 824 + Self.gap, style: .continuous)
                            .strokeBorder(chosen ? Color.accentColor : .clear, lineWidth: 2.5)
                            .frame(width: Self.square + 2 * Self.gap + 2.5, height: Self.square + 2 * Self.gap + 2.5)
                    }
                Text(title)
                    .font(.caption)
                    .foregroundStyle(chosen ? .primary : .secondary)
            }
            .frame(width: 54)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
        .accessibilityAddTraits(chosen ? .isSelected : [])
    }
}
