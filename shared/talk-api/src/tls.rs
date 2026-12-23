//! Which server certificates a client accepts (ARCHITECTURE.md, "Certificates"; SECURITY.md).
//!
//! A certificate the system trusts is accepted, as anywhere else. One it does not (self-signed, or issued by a
//! private authority) is accepted only where the person has trusted that exact certificate for that host, after
//! checking its fingerprint: a [`TrustedCertificate`], the host and the SHA-256 of the leaf certificate's DER. Each
//! host has one at most, as Talk's desktop app keeps them. Anything else is refused with what the person needs to
//! decide, [`PresentedCertificate`], in [`Error::UntrustedCertificate`](crate::Error::UntrustedCertificate).
//!
//! A [`Trust`] is shared by a client and all its clones, so trusting or forgetting a certificate applies at once to
//! every connection they make after it: requests, Client Push and the High Performance Backend.

use serde::{Deserialize, Serialize};
use std::sync::{Arc, RwLock};

/// A certificate the person trusted for a host, after checking its fingerprint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrustedCertificate {
    /// The host name (or IP address, without brackets) it is trusted for, in lower case.
    pub host: String,
    /// The SHA-256 of the leaf certificate's DER, 64 lower-case hex digits.
    pub sha256: String,
    /// Its subject and when it expires (seconds since the epoch), to show in Preferences.
    #[serde(default)]
    pub subject: String,
    #[serde(default)]
    pub not_after: i64,
}

/// The certificate a server presented, as the person is shown it before trusting it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PresentedCertificate {
    /// The host it was presented for: the name connected to, or an IP address without brackets.
    pub host: String,
    pub subject: String,
    pub issuer: String,
    /// When it is valid from and until, in seconds since the epoch.
    pub not_before: i64,
    pub not_after: i64,
    /// The names it is made for (its subject alternative names: DNS names and IP addresses).
    pub names: Vec<String>,
    /// The SHA-256 of its DER, 64 lower-case hex digits.
    pub sha256: String,
    /// Why the system does not trust it; `None` when it does. The apps put it in words (`vox_core::failure`).
    pub problem: Option<Distrust>,
    /// The fingerprint trusted for this host before, when that is another: the server's certificate changed.
    pub trusted_before: Option<String>,
    /// The certificate itself, DER-encoded: for a platform's own viewer (the Mac's `SFCertificatePanel`).
    pub der: Vec<u8>,
}

/// Why the system does not trust a certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Distrust {
    /// Not issued by an authority the system trusts (self-signed, or a private authority).
    UnknownIssuer,
    Expired,
    NotValidYet,
    /// Not made for the host connected to.
    NotForHost,
    Revoked,
    BadSignature,
    /// An authority's certificate, used as the server's own.
    AuthorityAsServer,
    /// Anything else: the system cannot check it.
    Unchecked,
}

impl Distrust {
    /// In English, for the log (the apps show their own words).
    pub fn english(self, host: &str) -> String {
        match self {
            Distrust::UnknownIssuer => "it is not issued by an authority this system trusts".into(),
            Distrust::Expired => "it has expired".into(),
            Distrust::NotValidYet => "it is not valid yet".into(),
            Distrust::NotForHost => format!("it is not made for {host}"),
            Distrust::Revoked => "it was revoked".into(),
            Distrust::BadSignature => "its signature is wrong".into(),
            Distrust::AuthorityAsServer => "it is an authority's certificate, used as the server's own".into(),
            Distrust::Unchecked => "the system cannot check it".into(),
        }
    }
}

impl PresentedCertificate {
    /// The certificate to keep once the person trusts it.
    pub fn to_trusted(&self) -> TrustedCertificate {
        TrustedCertificate { host: self.host.clone(), sha256: self.sha256.clone(), subject: self.subject.clone(), not_after: self.not_after }
    }

    /// The fingerprint as people compare it: upper-case hex in pairs, `AB:CD:...`.
    pub fn fingerprint(&self) -> String {
        grouped_fingerprint(&self.sha256)
    }

    /// Whether it signed itself (its issuer is its subject).
    pub fn is_self_signed(&self) -> bool {
        self.subject == self.issuer
    }

    /// Whether it has expired, or is not valid yet, at `now` (seconds since the epoch).
    pub fn is_out_of_date(&self, now: i64) -> bool {
        now < self.not_before || now > self.not_after
    }

    /// Whether it is made for its host: one of its names is the host, or a wildcard (`*.example.com`) covers it. A
    /// certificate without subject alternative names counts its common name, as browsers once did, since many
    /// self-made certificates have nothing else.
    pub fn is_for_host(&self) -> bool {
        let host = self.host.to_ascii_lowercase();
        let names: Vec<String> = if self.names.is_empty() { common_name(&self.subject).into_iter().collect() } else { self.names.clone() };
        names.iter().any(|name| name_matches(&name.to_ascii_lowercase(), &host))
    }
}

/// A SHA-256 fingerprint in hex, as people compare it: upper case, in pairs separated by colons.
pub fn grouped_fingerprint(sha256: &str) -> String {
    let upper = sha256.to_ascii_uppercase();
    let pairs: Vec<&str> = upper.as_bytes().chunks(2).map(|pair| std::str::from_utf8(pair).unwrap_or("??")).collect();
    pairs.join(":")
}

fn common_name(subject: &str) -> Option<String> {
    subject.split(',').map(str::trim).find_map(|part| part.strip_prefix("CN=")).map(str::to_string)
}

fn name_matches(name: &str, host: &str) -> bool {
    match name.strip_prefix("*.") {
        Some(suffix) => host.split_once('.').is_some_and(|(label, rest)| !label.is_empty() && rest == suffix),
        None => name == host,
    }
}

/// The certificates a client trusts beyond the system's, shared by the client and its clones.
#[derive(Clone, Debug, Default)]
pub struct Trust {
    inner: Arc<TrustInner>,
}

#[derive(Debug, Default)]
struct TrustInner {
    certificates: Arc<RwLock<Vec<TrustedCertificate>>>,
    #[cfg(feature = "tls")]
    configs: std::sync::OnceLock<verify::Configs>,
}

impl Trust {
    pub fn new(certificates: Vec<TrustedCertificate>) -> Self {
        let trust = Self::default();
        for certificate in certificates {
            trust.trust(certificate);
        }
        trust
    }

    /// The trusted certificates, in the order they were trusted.
    pub fn certificates(&self) -> Vec<TrustedCertificate> {
        self.inner.certificates.read().map(|list| list.clone()).unwrap_or_default()
    }

    /// Trusts a certificate for its host, in place of any trusted for that host before.
    pub fn trust(&self, certificate: TrustedCertificate) {
        let certificate = TrustedCertificate { host: normalise_host(&certificate.host), sha256: certificate.sha256.to_ascii_lowercase(), ..certificate };
        if let Ok(mut list) = self.inner.certificates.write() {
            list.retain(|known| known.host != certificate.host);
            list.push(certificate);
        }
    }

    /// Stops trusting the certificate for a host.
    pub fn forget(&self, host: &str) {
        let host = normalise_host(host);
        if let Ok(mut list) = self.inner.certificates.write() {
            list.retain(|known| known.host != host);
        }
    }

    /// The fingerprint trusted for a host, if any.
    pub fn trusted_for(&self, host: &str) -> Option<String> {
        let host = normalise_host(host);
        self.inner.certificates.read().ok()?.iter().find(|known| known.host == host).map(|known| known.sha256.clone())
    }

    /// The rustls configuration for HTTP (ALPN `h2` and `http/1.1`), for reqwest.
    #[cfg(feature = "tls")]
    pub(crate) fn http_config(&self) -> rustls::ClientConfig {
        (*self.configs().http).clone()
    }

    /// The rustls configuration for WebSockets (no ALPN: they are HTTP/1.1 upgrades).
    #[cfg(feature = "tls")]
    pub(crate) fn websocket_config(&self) -> Arc<rustls::ClientConfig> {
        self.configs().websocket.clone()
    }

    #[cfg(feature = "tls")]
    fn configs(&self) -> &verify::Configs {
        self.inner.configs.get_or_init(|| verify::Configs::new(verify::Verifier::system(self.inner.certificates.clone())))
    }
}

/// A host as rustls names it: lower case, without a trailing dot, and an IPv6 address without brackets.
pub(crate) fn normalise_host(host: &str) -> String {
    host.trim().trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_ascii_lowercase()
}

/// What the person needs to decide about a refused certificate, found in an error's chain: reqwest's and
/// tungstenite's errors carry rustls's, inside `std::io::Error`s whose `source` skips what they wrap.
#[cfg(feature = "tls")]
pub(crate) fn find_untrusted(error: &(dyn std::error::Error + 'static)) -> Option<PresentedCertificate> {
    if let Some(rustls::Error::InvalidCertificate(rustls::CertificateError::Other(other))) = error.downcast_ref::<rustls::Error>() {
        if let Some(untrusted) = other.0.downcast_ref::<verify::Untrusted>() {
            return Some(untrusted.0.clone());
        }
    }
    if let Some(inner) = error.downcast_ref::<std::io::Error>().and_then(|io| io.get_ref()) {
        if let Some(found) = find_untrusted(inner) {
            return Some(found);
        }
    }
    error.source().and_then(find_untrusted)
}

#[cfg(not(feature = "tls"))]
pub(crate) fn find_untrusted(_error: &(dyn std::error::Error + 'static)) -> Option<PresentedCertificate> {
    None
}

pub(crate) type WebSocket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Opens a WebSocket (`ws://` or `wss://`) that accepts what the trust accepts.
pub(crate) async fn connect_websocket(trust: &Trust, url: &str) -> std::result::Result<WebSocket, tokio_tungstenite::tungstenite::Error> {
    #[cfg(feature = "tls")]
    let connected = tokio_tungstenite::connect_async_tls_with_config(url, None, false, Some(tokio_tungstenite::Connector::Rustls(trust.websocket_config()))).await;
    #[cfg(not(feature = "tls"))]
    let connected = {
        let _ = trust;
        tokio_tungstenite::connect_async(url).await
    };
    connected.map(|(stream, _)| stream)
}

/// A WebSocket's failure to connect as the crate's error: a refused certificate with its details, anything else as
/// `what` failing.
pub(crate) fn websocket_error(what: &'static str, error: tokio_tungstenite::tungstenite::Error) -> crate::Error {
    match find_untrusted(&error) {
        Some(certificate) => crate::Error::UntrustedCertificate(Box::new(certificate)),
        None => crate::Error::Protocol { what, detail: error.to_string() },
    }
}

/// The certificate a server presents at an `https://` or `wss://` address, without trusting it: the handshake stops
/// once the certificate is read, before anything is sent. `problem` says why the system does not trust it, and
/// `trusted_before` what `trust` has for the host when that is another.
#[cfg(feature = "tls")]
pub async fn presented_certificate(url: &url::Url, trust: &Trust) -> crate::Result<PresentedCertificate> {
    use crate::Error;
    if !matches!(url.scheme(), "https" | "wss") {
        return Err(Error::Address(format!("{url} is not encrypted, so it has no certificate")));
    }
    let host = url.host_str().ok_or_else(|| Error::Address(format!("{url} has no host")))?;
    let port = url.port_or_known_default().unwrap_or(443);
    let name = rustls::pki_types::ServerName::try_from(normalise_host(host)).map_err(|error| Error::Address(format!("{host}: {error}")))?;
    let verifier = Arc::new(verify::Capture::new(verify::Verifier::system(trust.inner.certificates.clone())));
    let config = verify::Configs::config(verifier.clone(), Vec::new());
    let what = "reading the server's certificate";
    let socket = tokio::time::timeout(std::time::Duration::from_secs(10), tokio::net::TcpStream::connect((host.trim_start_matches('[').trim_end_matches(']'), port)))
        .await
        .map_err(|_| Error::Protocol { what, detail: "no answer in time".into() })?
        .map_err(|error| Error::Protocol { what, detail: error.to_string() })?;
    let handshake = tokio_rustls::TlsConnector::from(Arc::new(config)).connect(name, socket);
    let outcome = tokio::time::timeout(std::time::Duration::from_secs(10), handshake).await;
    match verifier.captured() {
        Some(certificate) => Ok(certificate),
        None => Err(match outcome {
            Err(_) => Error::Protocol { what, detail: "no answer in time".into() },
            Ok(Err(error)) => Error::Protocol { what, detail: error.to_string() },
            Ok(Ok(_)) => Error::Protocol { what, detail: "the server presented no certificate".into() },
        }),
    }
}

#[cfg(feature = "tls")]
mod verify {
    use super::{normalise_host, Distrust, PresentedCertificate, TrustedCertificate};
    use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
    use rustls::crypto::CryptoProvider;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
    use rustls::{CertificateError, DigitallySignedStruct, SignatureScheme};
    use std::sync::{Arc, Mutex, OnceLock, RwLock};

    /// The configurations a [`super::Trust`] hands out, built once.
    #[derive(Debug)]
    pub(super) struct Configs {
        pub http: Arc<rustls::ClientConfig>,
        pub websocket: Arc<rustls::ClientConfig>,
    }

    impl Configs {
        pub fn new(verifier: Verifier) -> Self {
            let verifier = Arc::new(verifier);
            Self {
                http: Arc::new(Self::config(verifier.clone(), vec![b"h2".to_vec(), b"http/1.1".to_vec()])),
                websocket: Arc::new(Self::config(verifier, Vec::new())),
            }
        }

        pub fn config(verifier: Arc<dyn ServerCertVerifier>, alpn: Vec<Vec<u8>>) -> rustls::ClientConfig {
            let mut config = rustls::ClientConfig::builder_with_provider(provider())
                .with_safe_default_protocol_versions()
                .expect("ring supports the default protocol versions")
                .dangerous()
                .with_custom_certificate_verifier(verifier)
                .with_no_client_auth();
            config.alpn_protocols = alpn;
            config
        }
    }

    /// ring, as reqwest's own TLS uses: rustls marks it deprecated for lacking post-quantum key exchange, which only
    /// aws-lc-rs has, and its C and assembly would leave the core harder to build everywhere.
    #[allow(deprecated)]
    pub(super) fn provider() -> Arc<CryptoProvider> {
        static PROVIDER: OnceLock<Arc<CryptoProvider>> = OnceLock::new();
        PROVIDER.get_or_init(|| Arc::new(rustls::crypto::ring::default_provider())).clone()
    }

    /// The system's verifier: webpki over the system's root certificates, loaded once. `None` where the system has
    /// none, when only trusted certificates are accepted.
    fn system_verifier() -> Option<Arc<dyn ServerCertVerifier>> {
        static SYSTEM: OnceLock<Option<Arc<dyn ServerCertVerifier>>> = OnceLock::new();
        SYSTEM
            .get_or_init(|| {
                let mut roots = rustls::RootCertStore::empty();
                roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
                let verifier = rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), provider()).build().ok()?;
                Some(verifier as Arc<dyn ServerCertVerifier>)
            })
            .clone()
    }

    /// The refusal of a certificate, carried inside rustls's error to whoever made the connection.
    #[derive(Debug)]
    pub(crate) struct Untrusted(pub PresentedCertificate);

    impl std::fmt::Display for Untrusted {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(formatter, "the certificate of {} is not trusted", self.0.host)
        }
    }

    impl std::error::Error for Untrusted {}

    /// Accepts what the system trusts, then what the person trusted for the exact host by its fingerprint.
    #[derive(Debug)]
    pub(crate) struct Verifier {
        system: Option<Arc<dyn ServerCertVerifier>>,
        trusted: Arc<RwLock<Vec<TrustedCertificate>>>,
    }

    impl Verifier {
        pub fn system(trusted: Arc<RwLock<Vec<TrustedCertificate>>>) -> Self {
            Self { system: system_verifier(), trusted }
        }

        /// With a verifier of a test's own in place of the system's.
        #[cfg(test)]
        pub fn with(system: Option<Arc<dyn ServerCertVerifier>>, trusted: Arc<RwLock<Vec<TrustedCertificate>>>) -> Self {
            Self { system, trusted }
        }

        /// The system's verdict, the fingerprint trusted for the host, and the certificate as presented.
        fn examine(&self, end_entity: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>], server_name: &ServerName<'_>, ocsp: &[u8], now: UnixTime) -> (Result<ServerCertVerified, rustls::Error>, PresentedCertificate) {
            let verdict = match &self.system {
                Some(system) => system.verify_server_cert(end_entity, intermediates, server_name, ocsp, now),
                None => Err(rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer)),
            };
            let host = host_of(server_name);
            let mut presented = describe(&host, end_entity);
            presented.problem = verdict.as_ref().err().map(problem);
            let trusted = self.trusted.read().ok().and_then(|list| list.iter().find(|known| known.host == host).map(|known| known.sha256.clone()));
            presented.trusted_before = trusted.filter(|fingerprint| *fingerprint != presented.sha256);
            (verdict, presented)
        }
    }

    impl ServerCertVerifier for Verifier {
        fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>], server_name: &ServerName<'_>, ocsp: &[u8], now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
            let (verdict, presented) = self.examine(end_entity, intermediates, server_name, ocsp, now);
            if verdict.is_ok() {
                return verdict;
            }
            // The exact certificate the person trusted for this host, and nothing else: its fingerprint covers all
            // of it, names and dates included (SECURITY.md, "Certificates").
            let pinned = self.trusted.read().map(|list| list.iter().any(|known| known.host == presented.host && known.sha256 == presented.sha256)).unwrap_or(false);
            if pinned {
                return Ok(ServerCertVerified::assertion());
            }
            Err(rustls::Error::InvalidCertificate(CertificateError::Other(rustls::OtherError(Arc::new(Untrusted(presented))))))
        }

        // The handshake's signatures are checked against the presented certificate's key either way, so only whoever
        // holds that certificate's private key gets through.
        fn verify_tls12_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signature: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls12_signature(message, certificate, signature, &provider().signature_verification_algorithms)
        }

        fn verify_tls13_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signature: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls13_signature(message, certificate, signature, &provider().signature_verification_algorithms)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            provider().signature_verification_algorithms.supported_schemes()
        }
    }

    /// Reads the presented certificate and stops the handshake, for [`super::presented_certificate`].
    #[derive(Debug)]
    pub(super) struct Capture {
        verifier: Verifier,
        captured: Mutex<Option<PresentedCertificate>>,
    }

    impl Capture {
        pub fn new(verifier: Verifier) -> Self {
            Self { verifier, captured: Mutex::new(None) }
        }

        pub fn captured(&self) -> Option<PresentedCertificate> {
            self.captured.lock().ok()?.clone()
        }
    }

    impl ServerCertVerifier for Capture {
        fn verify_server_cert(&self, end_entity: &CertificateDer<'_>, intermediates: &[CertificateDer<'_>], server_name: &ServerName<'_>, ocsp: &[u8], now: UnixTime) -> Result<ServerCertVerified, rustls::Error> {
            let (_, presented) = self.verifier.examine(end_entity, intermediates, server_name, ocsp, now);
            if let Ok(mut captured) = self.captured.lock() {
                *captured = Some(presented);
            }
            Err(rustls::Error::General("the certificate was only read".into()))
        }

        fn verify_tls12_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signature: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            self.verifier.verify_tls12_signature(message, certificate, signature)
        }

        fn verify_tls13_signature(&self, message: &[u8], certificate: &CertificateDer<'_>, signature: &DigitallySignedStruct) -> Result<HandshakeSignatureValid, rustls::Error> {
            self.verifier.verify_tls13_signature(message, certificate, signature)
        }

        fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
            self.verifier.supported_verify_schemes()
        }
    }

    fn host_of(server_name: &ServerName<'_>) -> String {
        match server_name {
            ServerName::DnsName(name) => normalise_host(name.as_ref()),
            ServerName::IpAddress(address) => std::net::IpAddr::from(*address).to_string(),
            _ => normalise_host(&server_name.to_str()),
        }
    }

    /// Why the system refused a certificate.
    fn problem(error: &rustls::Error) -> Distrust {
        match error {
            rustls::Error::InvalidCertificate(certificate) => match certificate {
                CertificateError::UnknownIssuer => Distrust::UnknownIssuer,
                CertificateError::Expired | CertificateError::ExpiredContext { .. } => Distrust::Expired,
                CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => Distrust::NotValidYet,
                CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => Distrust::NotForHost,
                CertificateError::Revoked => Distrust::Revoked,
                CertificateError::BadSignature => Distrust::BadSignature,
                // webpki's own reasons come wrapped; the common one for a certificate made by hand is named.
                CertificateError::Other(other) if format!("{other:?}").contains("CaUsedAsEndEntity") => Distrust::AuthorityAsServer,
                _ => Distrust::Unchecked,
            },
            _ => Distrust::Unchecked,
        }
    }

    /// A certificate's details. One that cannot be read still has its fingerprint.
    pub(super) fn describe(host: &str, der: &CertificateDer<'_>) -> PresentedCertificate {
        use sha2::Digest;
        let sha256 = sha2::Sha256::digest(der.as_ref()).iter().map(|byte| format!("{byte:02x}")).collect();
        let mut presented = PresentedCertificate {
            host: host.to_string(),
            subject: String::new(),
            issuer: String::new(),
            not_before: 0,
            not_after: 0,
            names: Vec::new(),
            sha256,
            problem: None,
            trusted_before: None,
            der: der.as_ref().to_vec(),
        };
        match x509_parser::parse_x509_certificate(der.as_ref()) {
            Ok((_, certificate)) => {
                presented.subject = certificate.subject().to_string();
                presented.issuer = certificate.issuer().to_string();
                presented.not_before = certificate.validity().not_before.timestamp();
                presented.not_after = certificate.validity().not_after.timestamp();
                if let Ok(Some(alternative)) = certificate.subject_alternative_name() {
                    use x509_parser::extensions::GeneralName;
                    for name in &alternative.value.general_names {
                        match name {
                            GeneralName::DNSName(dns) => presented.names.push(dns.to_string()),
                            GeneralName::IPAddress(bytes) => {
                                let address = match bytes.len() {
                                    4 => <[u8; 4]>::try_from(*bytes).ok().map(std::net::IpAddr::from),
                                    16 => <[u8; 16]>::try_from(*bytes).ok().map(std::net::IpAddr::from),
                                    _ => None,
                                };
                                presented.names.extend(address.map(|address| address.to_string()));
                            }
                            _ => {}
                        }
                    }
                }
            }
            Err(_) => presented.subject = "(a certificate that cannot be read)".into(),
        }
        presented
    }
}

#[cfg(all(test, feature = "tls"))]
mod tests {
    use super::verify::{describe, Verifier};
    use super::*;
    use rustls::client::danger::ServerCertVerifier;
    use rustls::pki_types::{CertificateDer, ServerName, UnixTime};

    fn self_signed(names: &[&str]) -> CertificateDer<'static> {
        let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
        rcgen::generate_simple_self_signed(names).unwrap().cert.der().clone()
    }

    /// A private authority, and a leaf it issued for `name`; the verifier's "system" trusts the authority.
    fn authority_and_leaf(name: &str) -> (Arc<dyn ServerCertVerifier>, CertificateDer<'static>) {
        let authority_key = rcgen::KeyPair::generate().unwrap();
        let mut authority_params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        authority_params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        authority_params.distinguished_name.push(rcgen::DnType::CommonName, "Test authority");
        let authority = authority_params.self_signed(&authority_key).unwrap();
        let issuer = rcgen::Issuer::new(authority_params, authority_key);
        let leaf_key = rcgen::KeyPair::generate().unwrap();
        let leaf = rcgen::CertificateParams::new(vec![name.to_string()]).unwrap().signed_by(&leaf_key, &issuer).unwrap();
        let mut roots = rustls::RootCertStore::empty();
        roots.add(authority.der().clone()).unwrap();
        let system = rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), super::verify::provider()).build().unwrap();
        (system as Arc<dyn ServerCertVerifier>, leaf.der().clone())
    }

    fn verify(verifier: &Verifier, certificate: &CertificateDer<'_>, host: &str) -> Result<(), Box<PresentedCertificate>> {
        let name = ServerName::try_from(host.to_string()).unwrap();
        verifier.verify_server_cert(certificate, &[], &name, &[], UnixTime::now()).map(|_| ()).map_err(|error| Box::new(find_untrusted(&error).expect("a refusal with the certificate's details")))
    }

    fn trusting(list: Vec<TrustedCertificate>) -> Arc<RwLock<Vec<TrustedCertificate>>> {
        Arc::new(RwLock::new(list))
    }

    #[test]
    fn a_certificate_the_system_trusts_is_accepted() {
        let (system, leaf) = authority_and_leaf("cloud.example.test");
        let verifier = Verifier::with(Some(system), trusting(Vec::new()));
        assert!(verify(&verifier, &leaf, "cloud.example.test").is_ok());
        // The system's own checks still hold: another name is refused, with the reason.
        let refused = verify(&verifier, &leaf, "other.example.test").unwrap_err();
        assert_eq!(refused.problem, Some(super::Distrust::NotForHost));
    }

    #[test]
    fn a_self_signed_certificate_is_refused_with_its_details() {
        let certificate = self_signed(&["nextcloud.home.test"]);
        let verifier = Verifier::with(None, trusting(Vec::new()));
        let refused = verify(&verifier, &certificate, "nextcloud.home.test").unwrap_err();
        assert_eq!(refused.host, "nextcloud.home.test");
        assert_eq!(refused.sha256, describe("x", &certificate).sha256);
        assert_eq!(refused.sha256.len(), 64);
        assert_eq!(refused.names, vec!["nextcloud.home.test".to_string()]);
        assert!(refused.subject.contains("rcgen"), "{}", refused.subject);
        assert!(refused.is_self_signed() && refused.is_for_host());
        assert!(refused.not_before < refused.not_after);
        assert_eq!(refused.problem, Some(super::Distrust::UnknownIssuer));
        assert_eq!(refused.trusted_before, None);
    }

    #[test]
    fn a_trusted_certificate_is_accepted_for_its_host_alone() {
        let certificate = self_signed(&["nextcloud.home.test"]);
        let presented = describe("nextcloud.home.test", &certificate);
        let verifier = Verifier::with(None, trusting(vec![presented.to_trusted()]));
        assert!(verify(&verifier, &certificate, "nextcloud.home.test").is_ok());
        assert!(verify(&verifier, &certificate, "NextCloud.Home.Test").is_ok(), "host names are compared in lower case");
        let elsewhere = verify(&verifier, &certificate, "elsewhere.test").unwrap_err();
        assert_eq!(elsewhere.trusted_before, None, "nothing was trusted for that host");
    }

    #[test]
    fn a_changed_certificate_is_refused_and_says_what_was_trusted() {
        let first = self_signed(&["nextcloud.home.test"]);
        let second = self_signed(&["nextcloud.home.test"]);
        let trusted = describe("nextcloud.home.test", &first).to_trusted();
        let verifier = Verifier::with(None, trusting(vec![trusted.clone()]));
        let refused = verify(&verifier, &second, "nextcloud.home.test").unwrap_err();
        assert_eq!(refused.trusted_before.as_deref(), Some(trusted.sha256.as_str()));
        assert_ne!(refused.sha256, trusted.sha256);
    }

    #[test]
    fn a_trusted_certificate_is_the_exact_one_whatever_its_names() {
        // Made for another name (or reached by its IP address): the fingerprint the person checked covers its names,
        // so it is accepted for the host it was trusted for, and the dialog says it is not made for it.
        let certificate = self_signed(&["nextcloud.local"]);
        let presented = describe("192.168.1.10", &certificate);
        assert!(!presented.is_for_host());
        let verifier = Verifier::with(None, trusting(vec![presented.to_trusted()]));
        assert!(verify(&verifier, &certificate, "192.168.1.10").is_ok());
    }

    #[test]
    fn a_system_trusted_certificate_wins_over_an_older_trusted_one() {
        let (system, leaf) = authority_and_leaf("cloud.example.test");
        let old = describe("cloud.example.test", &self_signed(&["cloud.example.test"])).to_trusted();
        let verifier = Verifier::with(Some(system), trusting(vec![old]));
        assert!(verify(&verifier, &leaf, "cloud.example.test").is_ok());
    }

    #[test]
    fn trust_keeps_one_certificate_per_host() {
        let trust = Trust::default();
        let first = TrustedCertificate { host: "Cloud.Example.Test.".into(), sha256: "AA".repeat(32), subject: String::new(), not_after: 0 };
        trust.trust(first);
        assert_eq!(trust.trusted_for("cloud.example.test"), Some("aa".repeat(32)));
        trust.trust(TrustedCertificate { host: "cloud.example.test".into(), sha256: "bb".repeat(32), subject: String::new(), not_after: 0 });
        assert_eq!(trust.certificates().len(), 1);
        assert_eq!(trust.trusted_for("cloud.example.test"), Some("bb".repeat(32)));
        // Clones share it.
        let clone = trust.clone();
        clone.forget("cloud.example.test");
        assert!(trust.certificates().is_empty());
        assert_eq!(normalise_host("[::1]"), "::1");
    }

    #[test]
    fn fingerprints_and_names_read_as_people_compare_them() {
        assert_eq!(grouped_fingerprint("0a1b2c"), "0A:1B:2C");
        assert!(name_matches("*.example.test", "cloud.example.test"));
        assert!(!name_matches("*.example.test", "example.test"));
        assert!(!name_matches("*.example.test", "a.cloud.example.test"));
        let common_name_only = PresentedCertificate {
            host: "nextcloud.home.test".into(),
            subject: "CN=nextcloud.home.test, O=Home".into(),
            issuer: "CN=nextcloud.home.test, O=Home".into(),
            not_before: 0,
            not_after: 10,
            names: Vec::new(),
            sha256: String::new(),
            problem: None,
            trusted_before: None,
            der: Vec::new(),
        };
        assert!(common_name_only.is_for_host());
        assert!(common_name_only.is_out_of_date(11) && !common_name_only.is_out_of_date(5));
    }
}
