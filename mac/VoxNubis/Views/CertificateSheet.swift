import AppKit
import SecurityInterface
import SwiftUI
import VoxCore

/// A certificate the system does not trust (docs/mac-design.md, "Other parts, briefly"; ARCHITECTURE.md,
/// "Certificates"): Linux's details and words, Show Certificate… (the system's own panel), and no default button, so
/// Return does nothing and the fingerprint is read first (HIG, Alerts: "avoid making any button the default button";
/// docs/mac-design.md, "macOS 27's look"). Escape cancels.
/// Trusting it trusts its fingerprint for that host in Vox Nubis alone, never in the system's trust settings
/// (PRINCIPLES.md, 6).
struct CertificateSheet: View {
    let certificate: Certificate
    /// The Server row: the host, with the port it was reached at (`AccountModel.certificateServer`).
    let server: String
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
                    Text(tr("Trust it only if its fingerprint below matches the one your server's administrator gave you. If it does not, someone may be between you and the server.", comment: "The sheet about a server's certificate the system does not trust, under its first line."))
                        .foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                }
            }
            Form {
                LabeledContent(tr("Server", comment: "A row of the certificate sheet: the server's host name."), value: server)
                if certificate.usedFor == .clientPush {
                    LabeledContent(tr("Used For", comment: "A row of the certificate sheet: what the server with this certificate is used for."), value: tr("Client Push (updates as they happen)", comment: "The certificate sheet's Used For row, for the Client Push server."))
                }
                LabeledContent(tr("Subject", comment: "A row of the certificate sheet: whom the certificate was issued to."), value: certificate.subject)
                LabeledContent(tr("Issuer", comment: "A row of the certificate sheet: who issued the certificate."), value: certificate.selfSigned ? tr("The certificate itself (self-signed)", comment: "The certificate sheet's Issuer row, for a self-signed certificate.") : certificate.issuer)
                LabeledContent(tr("Valid", comment: "A row of the certificate sheet: the dates the certificate is valid between."), value: tr("From {start} until {end}", ["start": date(certificate.notBefore), "end": date(certificate.notAfter)], comment: "The dates a certificate is valid between. {start} and {end} are dates (5 March 2026)."))
                if !certificate.forHost {
                    LabeledContent(tr("Made For", comment: "A row of the certificate sheet: the names the certificate was made for, which do not include the server's."), value: tr("{names}, not {host}", ["names": certificate.names.isEmpty ? tr("no names", comment: "The names a certificate was made for, where it names none.") : certificate.names.joined(separator: ", "), "host": certificate.host], comment: "The names a certificate was made for, which do not include the server's: {names} are those names, {host} the server's."))
                }
                if certificate.outOfDate {
                    LabeledContent(tr("Warning", comment: "A row of the certificate sheet, for a certificate out of date."), value: tr("It is not valid today", comment: "The certificate sheet's Warning row."))
                }
                LabeledContent(tr("Fingerprint (SHA-256)", comment: "A row of the certificate sheet: the certificate's fingerprint.")) {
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
                Button(tr("Show Certificate…", comment: "The certificate sheet's button that shows the whole certificate in the system's panel."), action: show)
                    .disabled(certificate.der.isEmpty)
                Spacer()
                Button(tr("Cancel", comment: "The button that closes a sheet without doing anything."), action: cancel)
                Button(tr("Trust This Certificate", comment: "The certificate sheet's button that trusts the certificate by its fingerprint."), action: trust)
            }
        }
        .padding(20)
        .frame(width: 560)
        .fixedSize(horizontal: false, vertical: true)
        .onExitCommand(perform: cancel)
    }

    private var heading: String {
        certificate.trustedBefore == nil ? tr("Untrusted Certificate", comment: "The certificate sheet's heading.") : tr("Certificate Changed", comment: "The certificate sheet's heading when a certificate trusted before was replaced.")
    }

    private var first: String {
        if certificate.trustedBefore != nil {
            return tr("The certificate of {host} is not the one you trusted for it before.", ["host": certificate.host], comment: "The certificate sheet's first line. {host} is the server's name.")
        }
        if let problem = certificate.problem {
            return tr("This system does not trust the certificate of {host}: {problem}.", ["host": certificate.host, "problem": problem], comment: "The certificate sheet's first line. {host} is the server's name, {problem} why the system refuses it.")
        }
        return tr("The certificate of {host} is not trusted.", ["host": certificate.host], comment: "The certificate sheet's first line. {host} is the server's name.")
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
