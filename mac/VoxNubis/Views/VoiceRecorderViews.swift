import SwiftUI
import VoxCore

/// The composer's record button (docs/mac-design.md, "The composer"): Messages' waveform, inside the field where the
/// send arrow shows once there is something to send. Held, it records until let go; clicked (or pressed from the
/// keyboard or VoiceOver), it records until clicked again. It stays in place while it records (a red Stop) and while the
/// recording is reviewed (the send arrow), so a held press is never cut short by the field changing under it.
struct RecordButton: View {
    let voice: VoiceRecorderModel
    @State private var pressed = false
    /// The mouse's release, watched from the press: SwiftUI drops the gesture without an end when the button turns into
    /// Stop under it, so a held press would never be let go.
    @State private var releaseWatch: Any?

    private var label: String {
        switch voice.state {
        case .recording, .finishing: voice.words.stop
        case .review, .sending: voice.words.send
        default: voice.words.record
        }
    }

    private var waiting: Bool {
        switch voice.state {
        case .finishing, .sending: true
        default: false
        }
    }

    var body: some View {
        Group {
            switch voice.state {
            case .recording, .finishing:
                Image(systemName: "stop.circle.fill").font(.system(size: 22)).symbolRenderingMode(.palette).foregroundStyle(.white, Color.red)
            case .review, .sending:
                Image(systemName: "arrow.up.circle.fill").font(.system(size: 22)).symbolRenderingMode(.palette).foregroundStyle(.white, Color.accentColor)
            default:
                Image(systemName: "waveform").font(.system(size: 15, weight: .medium)).foregroundStyle(.secondary).frame(width: 22, height: 22)
            }
        }
        .contentShape(Rectangle())
        .opacity(waiting ? 0.5 : 1)
        .gesture(DragGesture(minimumDistance: 0)
            .onChanged { _ in
                guard !pressed else { return }
                pressed = true
                releaseWatch = NSEvent.addLocalMonitorForEvents(matching: .leftMouseUp) { event in
                    letGo()
                    return event
                }
                voice.press()
            }
            .onEnded { _ in letGo() })
        .allowsHitTesting(!waiting)
        .focusable(interactions: .activate)
        .onKeyPress(keys: [.space, .return]) { _ in
            voice.click()
            return .handled
        }
        .padding(.bottom, 4)
        .help(voice.busy ? label : voice.words.recordTooltip)
        .accessibilityElement()
        .accessibilityLabel(label)
        .accessibilityAddTraits(.isButton)
        .accessibilityAction { voice.click() }
        .onDisappear { if let releaseWatch { NSEvent.removeMonitor(releaseWatch) } }
    }

    /// The press ends, once, from the gesture or the mouse's release.
    private func letGo() {
        guard pressed else { return }
        pressed = false
        if let releaseWatch { NSEvent.removeMonitor(releaseWatch) }
        releaseWatch = nil
        voice.release()
    }
}

/// The recorder in the field's place while it records and while the recording is reviewed: Delete, then a red dot and
/// the waveform of what the microphone hears, or Play and the recording's waveform filling as it plays, then the time.
/// Escape deletes, as Delete does.
struct RecorderBar: View {
    let voice: VoiceRecorderModel

    var body: some View {
        HStack(spacing: 10) {
            Button { voice.cancel() } label: {
                Image(systemName: "trash").font(.system(size: 14)).foregroundStyle(.secondary).frame(width: 22, height: 22).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .keyboardShortcut(.cancelAction)
            .help(voice.words.delete + " (Esc)")
            .accessibilityLabel(voice.words.delete)
            if voice.reviewing {
                Button { voice.togglePlaying() } label: {
                    Image(systemName: voice.playing ? "pause.fill" : "play.fill").font(.system(size: 14, weight: .semibold)).frame(width: 22, height: 22).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(voice.playing ? voice.words.pause : voice.words.play)
                .accessibilityLabel(voice.playing ? voice.words.pause : voice.words.play)
            } else {
                Circle().fill(Color.red).frame(width: 8, height: 8).accessibilityHidden(true)
            }
            LevelBars(levels: voice.levels, progress: voice.reviewing ? voice.progress : 1)
                .frame(height: 22)
                .frame(maxWidth: .infinity)
                .accessibilityElement()
                .accessibilityLabel(voice.reviewing ? "" : voice.words.level)
                .accessibilityValue(voice.reviewing ? "" : "\(Int((voice.levels.last ?? 0) * 100)) %")
                .accessibilityHidden(voice.reviewing)
            Text(voice.time)
                .font(.system(size: 12).monospacedDigit())
                .foregroundStyle(.secondary)
                .frame(minWidth: 40, alignment: .trailing)
        }
        .frame(minHeight: 30)
    }
}

/// Levels as bars, the played part (`progress`, 0 to 1) solid and the rest faint, as a voice message's bubble draws its
/// waveform.
private struct LevelBars: View {
    let levels: [Double]
    let progress: Double

    var body: some View {
        Canvas { context, size in
            let count = levels.count
            guard count > 0 else { return }
            let step = size.width / CGFloat(count)
            let width = max(min(step - 2, 3), 1)
            for (index, level) in levels.enumerated() {
                let height = max(3, CGFloat(level) * size.height)
                let rect = CGRect(x: CGFloat(index) * step + (step - width) / 2, y: (size.height - height) / 2, width: width, height: height)
                let played = (Double(index) + 0.5) / Double(count) <= progress
                context.fill(Path(roundedRect: rect, cornerRadius: width / 2), with: .color(Color.primary.opacity(played ? 0.8 : 0.3)))
            }
        }
    }
}
