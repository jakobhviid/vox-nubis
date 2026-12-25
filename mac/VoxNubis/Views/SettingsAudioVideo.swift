import AppKit
import AVFoundation
import SwiftUI
import VoxCore

/// Settings, Audio and Video: Microphone with a live level meter, Speakers with Play Test Sound, Camera with a live
/// preview (pop-up menus, System Default first, kept by name as Linux keeps them); Noise Suppression; Video Effects…
/// and Mic Mode…, the system's own menus; the call's strip of people. The meter and the preview run only while the
/// tab shows. Calls on the Mac come with step 12, which uses what is chosen here.
struct AudioVideoSettings: View {
    private let settings = SettingsModel.shared
    @State private var meter = MicrophoneMeter()
    @State private var microphones: [String] = []
    @State private var speakers: [String] = []
    @State private var cameras: [String] = []
    @State private var microphoneAllowed = AVCaptureDevice.authorizationStatus(for: .audio)
    @State private var cameraAllowed = AVCaptureDevice.authorizationStatus(for: .video)

    var body: some View {
        Form {
            SettingsProblem(settings: settings)
            Section {
                devicePicker(settings.title("microphone"), choices: microphones,
                             chosen: Binding(get: { settings.app.microphone }, set: { name in settings.change { $0.microphone = name } }))
                LabeledContent(tr("Input Level", comment: "Settings, Audio and Video: the microphone's level meter, and its name for VoiceOver.")) {
                    if microphoneAllowed == .authorized {
                        Gauge(value: meter.level) { EmptyView() }
                            .gaugeStyle(.accessoryLinearCapacity)
                            .tint(.green)
                            .frame(width: 220)
                            .accessibilityLabel(tr("Input Level", comment: "Settings, Audio and Video: the microphone's level meter, and its name for VoiceOver."))
                            .accessibilityValue(tr("{percent} percent", ["percent": Int(meter.level * 100)], comment: "What VoiceOver says of the microphone's level meter. {percent} is a number from 0 to 100."))
                    } else {
                        Text(notAllowed("microphone", microphoneAllowed)).foregroundStyle(.secondary)
                    }
                }
                Picker(selection: Binding(get: { settings.app.noiseSuppression }, set: { choice in settings.change { $0.noiseSuppression = choice } })) {
                    Text("macOS").tag(NoiseSuppression.system)
                    Text("RNNoise").tag(NoiseSuppression.rnNoise)
                    Text("WebRTC").tag(NoiseSuppression.webRtc)
                    Text(tr("Off", comment: "Settings, Audio and Video, Noise Suppression: none.")).tag(NoiseSuppression.off)
                } label: {
                    Text(settings.title("noise-suppression"))
                    Text(tr("macOS is the system's voice processing, whose Mic Mode is chosen in Control Center.", comment: "Settings, Audio and Video, under Noise Suppression. Mic Mode and Control Center as macOS names them."))
                }
                LabeledContent {
                    Button(settings.title("mic-mode")) { SystemCaptureMenus.show(.microphoneModes, camera: nil) }
                } label: {
                    Text(tr("Standard, Voice Isolation or Wide Spectrum, while the microphone is in use", comment: "Settings, Audio and Video, under Mic Mode: macOS's own modes, as macOS names them."))
                }
            }
            Section {
                devicePicker(settings.title("speakers"), choices: speakers,
                             chosen: Binding(get: { settings.app.speakers }, set: { name in settings.change { $0.speakers = name } }))
                LabeledContent {
                    Button(tr("Play Test Sound", comment: "Settings, Audio and Video: plays a chime on the chosen speakers.")) { Devices.playTestSound(on: settings.app.speakers) }
                } label: {
                    Text(tr("A short chime on the chosen speakers", comment: "Settings, Audio and Video, under Play Test Sound."))
                }
            }
            Section {
                devicePicker(settings.title("camera"), choices: cameras,
                             chosen: Binding(get: { settings.app.camera }, set: { name in settings.change { $0.camera = name } }))
                Group {
                    if cameraAllowed == .authorized && cameras.isEmpty {
                        Text(tr("No camera connected", comment: "Settings, Audio and Video, where the camera's preview would be.")).foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else if cameraAllowed == .authorized {
                        CameraPreview(camera: settings.app.camera)
                            .accessibilityLabel(tr("Camera Preview", comment: "What VoiceOver calls the camera's picture in Settings, Audio and Video."))
                    } else {
                        Text(notAllowed("camera", cameraAllowed)).foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
                .frame(width: 256, height: 144)
                .background(.black.opacity(0.85))
                .clipShape(RoundedRectangle(cornerRadius: 8))
                .frame(maxWidth: .infinity)
                LabeledContent {
                    Button(settings.title("video-effects")) { SystemCaptureMenus.show(.videoEffects, camera: Devices.camera(named: settings.app.camera)) }
                } label: {
                    Text(tr("Portrait, Studio Light and Reactions, while the camera is in use", comment: "Settings, Audio and Video, under Video Effects: macOS's own effects, as macOS names them."))
                }
            }
            Section {
                Picker(selection: Binding(get: { settings.app.peopleStrip }, set: { strip in settings.change { $0.peopleStrip = strip } })) {
                    Text(tr("Automatic", comment: "Settings, Audio and Video: where the call's people strip goes beside a shared screen; the window's shape decides.")).tag(PeopleStrip.automatic)
                    Text(tr("At the Side", comment: "Settings, Audio and Video: the call's people strip beside a shared screen.")).tag(PeopleStrip.side)
                    Text(tr("Below", comment: "Settings, Audio and Video: the call's people strip under a shared screen.")).tag(PeopleStrip.below)
                } label: {
                    Text(settings.title("people-strip"))
                    Text(tr("Beside or under a shared screen, on a wide window or a narrow one.", comment: "Settings, Audio and Video, under the people strip's choice."))
                }
                SettingToggle(title: settings.title("mini-window-when-hidden"),
                              line: tr("The mini window also shows while the call's window is minimized, hidden, covered or on another Space. A closed call window always shows it.", comment: "Settings, Audio and Video, under the setting for the small call window. Space is macOS's Mission Control space."),
                              isOn: Binding(get: { settings.app.miniWindowWhenHidden }, set: { on in
                                  settings.change { $0.miniWindowWhenHidden = on }
                                  CallWindowWatch.shared.update()
                              }))
            }
        }
        .onAppear { start() }
        .onDisappear { meter.stop() }
        .onChange(of: settings.app.microphone) { if microphoneAllowed == .authorized { meter.start(settings.app.microphone) } }
        .onReceive(NotificationCenter.default.publisher(for: AVCaptureDevice.wasConnectedNotification)) { _ in listDevices() }
        .onReceive(NotificationCenter.default.publisher(for: AVCaptureDevice.wasDisconnectedNotification)) { _ in listDevices() }
    }

    /// A pop-up menu of devices, System Default first; a kept device that is not connected stays listed, so the
    /// choice is not lost while it is away.
    private func devicePicker(_ title: String, choices: [String], chosen: Binding<String>) -> some View {
        Picker(title, selection: chosen) {
            Text(tr("System Default", comment: "Settings, Audio and Video: a device choice that follows the system's.")).tag("")
            Divider()
            ForEach(choices, id: \.self) { Text($0).tag($0) }
            if !chosen.wrappedValue.isEmpty && !choices.contains(chosen.wrappedValue) {
                Text(tr("{device} (Not Connected)", ["device": chosen.wrappedValue], comment: "Settings, Audio and Video: a chosen device that is not connected. {device} is its name.")).tag(chosen.wrappedValue)
            }
        }
    }

    private func notAllowed(_ device: String, _ status: AVAuthorizationStatus) -> String {
        let camera = device == "camera"
        if status == .notDetermined {
            return camera ? tr("Asking for the camera…", comment: "Settings, Audio and Video, while macOS asks whether the app may use the camera.")
                : tr("Asking for the microphone…", comment: "Settings, Audio and Video, while macOS asks whether the app may use the microphone.")
        }
        return camera ? tr("Not allowed: System Settings, Privacy & Security, Camera", comment: "Settings, Audio and Video, when the camera is not allowed: where macOS allows it, as its System Settings names the places.")
            : tr("Not allowed: System Settings, Privacy & Security, Microphone", comment: "Settings, Audio and Video, when the microphone is not allowed: where macOS allows it, as its System Settings names the places.")
    }

    private func listDevices() {
        microphones = Devices.microphones()
        speakers = Devices.speakers().map(\.name)
        cameras = Devices.cameras()
    }

    /// The devices listed, and the meter and preview started once macOS allows them (asked here the first time).
    private func start() {
        listDevices()
        Task {
            if microphoneAllowed == .notDetermined {
                _ = await AVCaptureDevice.requestAccess(for: .audio)
                microphoneAllowed = AVCaptureDevice.authorizationStatus(for: .audio)
            }
            if microphoneAllowed == .authorized { meter.start(settings.app.microphone) }
            if cameraAllowed == .notDetermined {
                _ = await AVCaptureDevice.requestAccess(for: .video)
                cameraAllowed = AVCaptureDevice.authorizationStatus(for: .video)
            }
        }
    }
}

/// Video Effects… and Mic Mode…: the system's own menus for the camera and the microphone in use. The app is made the
/// active one first (the system shows them for the frontmost app using the device), and what the camera's format
/// takes is logged, so a menu that shows nothing can be told from one that was not asked for.
enum SystemCaptureMenus {
    @MainActor static func show(_ menu: AVCaptureDevice.SystemUserInterface, camera: AVCaptureDevice?) {
        NSApp.activate()
        if let camera {
            let format = camera.activeFormat
            Log.app.info("""
                settings: Video Effects for \(camera.localizedName, privacy: .public): in use \(camera.isInUseByAnotherApplication ? "elsewhere too" : "here", privacy: .public), \
                portrait \(format.isPortraitEffectSupported, privacy: .public), studio light \(format.isStudioLightSupported, privacy: .public), \
                reactions \(format.reactionEffectsSupported, privacy: .public), center stage \(format.isCenterStageSupported, privacy: .public)
                """)
        } else {
            Log.app.info("settings: \(menu == .videoEffects ? "Video Effects with no camera" : "Mic Mode", privacy: .public) asked")
        }
        AVCaptureDevice.showSystemUserInterface(menu)
    }
}
