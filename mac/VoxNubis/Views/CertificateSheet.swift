import AppKit
import SecurityInterface
import SwiftUI
import VoxCore

/// A certificate the system does not trust (docs/mac-design.md, "Other parts, briefly"; ARCHITECTURE.md,
/// "Certificates"): Linux's details and words, Show Certificate… (the system's own panel), and Cancel as the default.
/// Trusting it trusts its fingerprint for that host in Vox Nubis alone, never in the system's trust settings
/// (PRINCIPLES.md, 6).
struct CertificateSheet: View {
    let certificate: Certificate
    let trust: () -> Void
    let cancel: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack(alignment: .top, spacing: 12) {
                Image(systemName: "exclamationmark.lock.fill")
                    .font(.system(size: 32)).foregroundStyle(.orange)
                    .accessibilityHidden(true)
                VStack(alignment: .leading, spacing: 6) {
                    Text(heading).font(.headline)
                    Text(first).fixedSize(horizontal: false, vertical: true)
                    Text("Trust it only if its fingerprint below matches the one your server's administrator gave you. If it does not, someone may be between you and the server.")
                        .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }
            Form {
                LabeledContent("Server", value: certificate.host)
                if certificate.usedFor == .clientPush {
                    LabeledContent("Used For", value: "Client Push (updates as they happen)")
                }
                LabeledContent("Subject", value: certificate.subject)
                LabeledContent("Issuer", value: certificate.selfSigned ? "The certificate itself (self-signed)" : certificate.issuer)
                LabeledContent("Valid", value: "From \(date(certificate.notBefore)) until \(date(certificate.notAfter))")
                if !certificate.forHost {
                    LabeledContent("Made For", value: "\(certificate.names.isEmpty ? "no names" : certificate.names.joined(separator: ", ")), not \(certificate.host)")
                }
                if certificate.outOfDate {
                    LabeledContent("Warning", value: "It is not valid today")
                }
                LabeledContent("Fingerprint (SHA-256)") {
                    Text(twoLines(certificate.fingerprint))
                        .font(.system(.caption, design: .monospaced))
                        .multilineTextAlignment(.trailing)
                        .textSelection(.enabled)
                }
            }
            .formStyle(.grouped)
            .scrollDisabled(true)
            .scrollContentBackground(.hidden)
            HStack {
                Button("Show Certificate…", action: show)
                    .disabled(certificate.der.isEmpty)
                Spacer()
                Button("Cancel", action: cancel)
                    .keyboardShortcut(.defaultAction)
                Button("Trust This Certificate", action: trust)
            }
        }
        .padding(20)
        .frame(width: 560)
        .fixedSize(horizontal: false, vertical: true)
        .onExitCommand(perform: cancel)
    }

    private var heading: String {
        certificate.trustedBefore == nil ? "Untrusted Certificate" : "Certificate Changed"
    }

    private var first: String {
        if certificate.trustedBefore != nil {
            return "The certificate of \(certificate.host) is not the one you trusted for it before."
        }
        if let problem = certificate.problem {
            return "This system does not trust the certificate of \(certificate.host): \(problem)."
        }
        return "The certificate of \(certificate.host) is not trusted."
    }

    /// The system's certificate panel, which shows every field and the chain, and changes nothing.
    private func show() {
        guard let reference = SecCertificateCreateWithData(nil, certificate.der as CFData) else { return }
        SFCertificatePanel.shared()?.runModal(forCertificates: [reference], showGroup: false)
    }

    private func date(_ seconds: Int64) -> String {
        Date(timeIntervalSince1970: TimeInterval(seconds)).formatted(date: .long, time: .omitted)
    }

    /// The fingerprint's 32 pairs in two lines of 16, to compare by eye.
    private func twoLines(_ fingerprint: String) -> String {
        let pairs = fingerprint.split(separator: ":")
        return stride(from: 0, to: pairs.count, by: 16)
            .map { pairs[$0..<min($0 + 16, pairs.count)].joined(separator: ":") }
            .joined(separator: "\n")
    }
}

/// Open at Login, offered once after the first sign-in (docs/mac-design.md, "Other parts, briefly"); Settings keeps
/// the switch (step 9).
struct OpenAtLoginSheet: View {
    let name: String
    let answer: (Bool) -> Void

    var body: some View {
        VStack(spacing: 14) {
            Image(nsImage: NSApp.applicationIconImage)
                .resizable().frame(width: 64, height: 64)
                .accessibilityHidden(true)
            Text("Open \(name) at login?").font(.headline)
            Text("Messages and calls reach this Mac only while \(name) runs.")
                .multilineTextAlignment(.center)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Button("Not Now") { answer(false) }
                    .keyboardShortcut(.cancelAction)
                Button("Open at Login") { answer(true) }
                    .keyboardShortcut(.defaultAction)
            }
            .padding(.top, 4)
        }
        .padding(24)
        .frame(width: 340)
    }
}
