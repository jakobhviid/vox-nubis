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
                LabeledContent("Input Level") {
                    if microphoneAllowed == .authorized {
                        Gauge(value: meter.level) { EmptyView() }
                            .gaugeStyle(.accessoryLinearCapacity)
                            .tint(.green)
                            .frame(width: 220)
                            .accessibilityLabel("Input Level")
                            .accessibilityValue("\(Int(meter.level * 100)) percent")
                    } else {
                        Text(notAllowed("microphone", microphoneAllowed)).foregroundStyle(.secondary)
                    }
                }
                Picker(selection: Binding(get: { settings.app.noiseSuppression }, set: { choice in settings.change { $0.noiseSuppression = choice } })) {
                    Text("macOS").tag(NoiseSuppression.system)
                    Text("RNNoise").tag(NoiseSuppression.rnNoise)
                    Text("WebRTC").tag(NoiseSuppression.webRtc)
                    Text("Off").tag(NoiseSuppression.off)
                } label: {
                    Text(settings.title("noise-suppression"))
                    Text("macOS is the system's voice processing, whose Mic Mode is chosen in Control Center.")
                }
                LabeledContent {
                    Button(settings.title("mic-mode")) { SystemCaptureMenus.show(.microphoneModes, camera: nil) }
                } label: {
                    Text("Standard, Voice Isolation or Wide Spectrum, while the microphone is in use")
                }
            }
            Section {
                devicePicker(settings.title("speakers"), choices: speakers,
                             chosen: Binding(get: { settings.app.speakers }, set: { name in settings.change { $0.speakers = name } }))
                LabeledContent {
                    Button("Play Test Sound") { Devices.playTestSound(on: settings.app.speakers) }
                } label: {
                    Text("A short chime on the chosen speakers")
                }
            }
            Section {
                devicePicker(settings.title("camera"), choices: cameras,
                             chosen: Binding(get: { settings.app.camera }, set: { name in settings.change { $0.camera = name } }))
                Group {
                    if cameraAllowed == .authorized && cameras.isEmpty {
                        Text("No camera connected").foregroundStyle(.secondary)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else if cameraAllowed == .authorized {
                        CameraPreview(camera: settings.app.camera)
                            .accessibilityLabel("Camera Preview")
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
                    Text("Portrait, Studio Light and Reactions, while the camera is in use")
                }
            }
            Section {
                Picker(selection: Binding(get: { settings.app.peopleStrip }, set: { strip in settings.change { $0.peopleStrip = strip } })) {
                    Text("Automatic").tag(PeopleStrip.automatic)
                    Text("At the Side").tag(PeopleStrip.side)
                    Text("Below").tag(PeopleStrip.below)
                } label: {
                    Text(settings.title("people-strip"))
                    Text("Beside or under a shared screen, on a wide window or a narrow one.")
                }
                SettingToggle(title: settings.title("mini-window-when-hidden"),
                              line: "The mini window also shows while the call's window is minimized, hidden, covered or on another Space. A closed call window always shows it.",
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
            Text("System Default").tag("")
            Divider()
            ForEach(choices, id: \.self) { Text($0).tag($0) }
            if !chosen.wrappedValue.isEmpty && !choices.contains(chosen.wrappedValue) {
                Text("\(chosen.wrappedValue) (Not Connected)").tag(chosen.wrappedValue)
            }
        }
    }

    private func notAllowed(_ device: String, _ status: AVAuthorizationStatus) -> String {
        status == .notDetermined ? "Asking for the \(device)…" : "Not allowed: System Settings, Privacy & Security, \(device == "camera" ? "Camera" : "Microphone")"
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
