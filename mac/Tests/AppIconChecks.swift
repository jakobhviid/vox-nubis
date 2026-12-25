// Offline check of the app icon's choice (AppIconChoice.swift): every look's PNG set is where the app looks for it, in
// the release and in Vox Nubis Dev, each name stands for its look again, project.yml compiles them all as alternate
// icons, the defaults are the bundle's own icon in each mode, and a Sky chosen before carries over. Then Settings'
// section in a hidden window, light and dark, with the defaults and with other looks chosen: it fails when a row does
// not fit the Settings window, and writes build/app-icon-design/*.png to look at.
import AppKit
import SwiftUI
import VoxCore

@main private struct AppIconChecks {
    @MainActor static func main() throws {
        NSApplication.shared.setActivationPolicy(.prohibited)
        let catalog = URL(fileURLWithPath: "VoxNubis/Assets.xcassets", isDirectory: true)
        precondition(AppIconLook.all.count == AppIconDesign.allCases.count * 2 && Set(AppIconLook.all).count == AppIconLook.all.count,
                     "each design by day and by night")
        precondition(AppIconDesign.allCases.first == .grey, "Grey, the bundle's icon, first")
        for build in ["AppIcon", "AppIconDev"] {
            for look in AppIconLook.all {
                let name = look.iconName(in: build)
                precondition(AppIconLook(rawValue: look.rawValue) == look, "\(look.rawValue) must read back")
                precondition(FileManager.default.fileExists(atPath: catalog.appendingPathComponent("\(name).appiconset/Contents.json").path),
                             "\(name) is missing")
            }
        }
        precondition(AppIconLook(design: .sky, time: .night).iconName(in: "AppIcon") == "AppIcon-SkyDark", "the sets' names")
        let alternates = AppIconLook.all.map { $0.iconName(in: "$(APP_ICON)") }
        let project = try String(contentsOf: URL(fileURLWithPath: "project.yml"), encoding: .utf8)
        precondition(project.contains("ASSETCATALOG_COMPILER_ALTERNATE_APPICON_NAMES: " + alternates.joined(separator: " ")),
                     "project.yml must compile all \(alternates.count) as alternate icons")
        precondition(AppIconChoice.bundleIcon(dark: false) == .grey && AppIconChoice.bundleIcon(dark: true) == .greyNight)

        // A domain of its own, removed after, so the check leaves no defaults behind.
        let suite = "dev.hviid.VoxNubis.AppIconChecks"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        defaults.set("sky", forKey: AppIconChoice.earlierKey)
        AppIconChoice.carryOver(defaults)
        precondition(defaults.string(forKey: AppIconChoice.lightKey) == "sky" && defaults.string(forKey: AppIconChoice.darkKey) == "sky-night",
                     "Sky chosen before stays Sky in both modes")
        precondition(defaults.string(forKey: AppIconChoice.earlierKey) == nil, "the earlier key goes")
        defaults.removePersistentDomain(forName: suite)
        defaults.set("grey", forKey: AppIconChoice.earlierKey)
        AppIconChoice.carryOver(defaults)
        precondition(defaults.string(forKey: AppIconChoice.lightKey) == nil && defaults.string(forKey: AppIconChoice.darkKey) == nil,
                     "Grey before is the default now: nothing kept")
        defaults.removePersistentDomain(forName: suite)
        defaults.set("sky", forKey: AppIconChoice.earlierKey)
        defaults.set("grey", forKey: AppIconChoice.lightKey)
        AppIconChoice.carryOver(defaults)
        precondition(defaults.string(forKey: AppIconChoice.lightKey) == "grey" && defaults.string(forKey: AppIconChoice.darkKey) == nil,
                     "a choice made in the two rows wins")
        defaults.removePersistentDomain(forName: suite)

        // The section's pictures from the PNG sets, as the build's catalog has them.
        let picture: (AppIconLook) -> NSImage? = { look in
            NSImage(contentsOf: catalog.appendingPathComponent("\(look.iconName(in: "AppIcon")).appiconset/icon_128x128@2x.png"))
        }
        for look in AppIconLook.all { precondition(picture(look) != nil, "\(look.rawValue)'s picture must load") }
        let output = URL(fileURLWithPath: "build/app-icon-design", isDirectory: true)
        try FileManager.default.createDirectory(at: output, withIntermediateDirectories: true)
        // The Settings window's width; the grouped form's row has its margins inside that.
        let width: CGFloat = 640, height: CGFloat = 330
        let choices: [(String, AppIconLook, AppIconLook)] = [
            ("defaults", .grey, .greyNight),
            ("chosen", AppIconLook(design: .sky, time: .night), AppIconLook(design: .sky)),
        ]
        for (name, light, dark) in choices {
            // The registration domain, which is not written anywhere.
            UserDefaults.standard.register(defaults: [AppIconChoice.lightKey: light.rawValue, AppIconChoice.darkKey: dark.rawValue])
            for darkMode in [false, true] {
                let content = Form { AppIconChoiceSection(title: "App Icon", picture: picture) }
                    .formStyle(.grouped)
                    .frame(width: width, height: height)
                    .environment(\.colorScheme, darkMode ? .dark : .light)
                    .background(Color(nsColor: .windowBackgroundColor))
                let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: width, height: height), styleMask: [.borderless],
                                      backing: .buffered, defer: false)
                let host = NSHostingView(rootView: content)
                host.appearance = NSAppearance(named: darkMode ? .darkAqua : .aqua)
                window.contentView = host
                host.setFrameSize(NSSize(width: width, height: height))
                host.layoutSubtreeIfNeeded()
                RunLoop.main.run(until: Date().addingTimeInterval(0.3))
                host.layoutSubtreeIfNeeded()
                let bitmap = host.bitmapImageRepForCachingDisplay(in: host.bounds)!
                host.cacheDisplay(in: host.bounds, to: bitmap)
                let file = "app-icon-\(name)-\(darkMode ? "dark" : "light").png"
                try bitmap.representation(using: .png, properties: [:])!.write(to: output.appendingPathComponent(file))
            }
        }
        // A row with room for four designs, twice today's, must leave the grouped form's margins free.
        let row = NSHostingView(rootView: LabeledContent("Light Mode") {
            VStack(alignment: .trailing) {
                HStack(alignment: .top, spacing: 4) { ForEach(0..<4, id: \.self) { _ in Text("Design").frame(width: 54) } }
                Picker("Time of Day", selection: .constant(AppIconTime.day)) {
                    ForEach(AppIconTime.allCases) { Text($0.title).tag($0) }
                }
                .pickerStyle(.segmented).labelsHidden().controlSize(.small).fixedSize()
            }
        }.fixedSize())
        precondition(row.fittingSize.width <= width - 60, "a mode's row must fit the Settings window's row")
        print("PASS: every look's set is where the app looks for it, release and Dev, project.yml compiles them, the defaults are the bundle's own, Sky carries over, and the rows fit; build/app-icon-design/ has them, light and dark")
    }
}
