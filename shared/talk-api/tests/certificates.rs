//! Certificates end to end, against TLS servers in the test with self-signed certificates for `localhost`: a request
//! and Client Push's WebSocket are refused with the certificate's details, accepted once it is trusted, and refused
//! again for another certificate on the same host. Runs in a normal `cargo test`; the same against the lab's
//! Nextcloud is `vox-core`'s `certificates_contract`.

#![cfg(feature = "tls")]

use futures_util::{SinkExt, StreamExt};
use std::sync::Arc;
use talk_api::push::{self, PushEndpoints};
use talk_api::{Client, Credentials, Error, PresentedCertificate};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_rustls::rustls;
use tokio_tungstenite::tungstenite::Message;

const STATUS: &str = r#"{"installed":true,"maintenance":false,"needsDbUpgrade":false,"version":"35.0.4.3","versionstring":"35.0.4","edition":"","productname":"Nextcloud","extendedSupport":false}"#;

/// A TLS server on `localhost` with a certificate of its own: `status.php` over HTTP/1.1, or a push server's
/// WebSocket that authenticates anyone.
struct Server {
    port: u16,
    sha256: String,
}

#[derive(Clone, Copy)]
enum Kind {
    Http,
    Push,
}

async fn serve(kind: Kind) -> Server {
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let der = generated.cert.der().clone();
    let sha256 = sha256_of(der.as_ref());
    let key = rustls::pki_types::PrivateKeyDer::try_from(generated.signing_key.serialize_der()).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der], key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else { return };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                // A refused handshake ends here.
                let Ok(stream) = acceptor.accept(socket).await else { return };
                match kind {
                    Kind::Http => answer_status(stream).await,
                    Kind::Push => answer_push(stream).await,
                }
            });
        }
    });
    Server { port, sha256 }
}

#[allow(deprecated)]
fn provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

fn sha256_of(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|byte| format!("{byte:02x}")).collect()
}

async fn answer_status(mut stream: tokio_rustls::server::TlsStream<tokio::net::TcpStream>) {
    let mut request = Vec::new();
    let mut buffer = [0u8; 1024];
    while !request.windows(4).any(|window| window == b"\r\n\r\n") {
        match stream.read(&mut buffer).await {
            Ok(0) | Err(_) => return,
            Ok(read) => request.extend_from_slice(&buffer[..read]),
        }
    }
    let response = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{STATUS}", STATUS.len());
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
}

async fn answer_push(stream: tokio_rustls::server::TlsStream<tokio::net::TcpStream>) {
    let Ok(mut socket) = tokio_tungstenite::accept_async(stream).await else { return };
    let mut texts = 0;
    while let Some(Ok(message)) = socket.next().await {
        if message.is_text() {
            texts += 1;
            if texts == 2 {
                let _ = socket.send(Message::text("authenticated")).await;
                let _ = socket.send(Message::text("notify_notification")).await;
            }
        }
    }
}

fn refused(error: Error) -> PresentedCertificate {
    match error {
        Error::UntrustedCertificate(certificate) => *certificate,
        other => panic!("not refused for the certificate: {other}"),
    }
}

#[tokio::test]
async fn a_request_is_refused_until_the_certificate_is_trusted() {
    let server = serve(Kind::Http).await;
    let client = Client::new(&format!("https://localhost:{}", server.port), "Vox Nubis (certificate tests)").unwrap();

    let certificate = refused(client.status().await.unwrap_err());
    assert_eq!(certificate.host, "localhost");
    assert_eq!(certificate.sha256, server.sha256);
    assert!(certificate.is_self_signed() && certificate.is_for_host());
    assert_eq!(certificate.problem.as_deref(), Some("it is not issued by an authority this system trusts"));
    assert!(certificate.trusted_before.is_none());
    assert!(client.status().await.unwrap_err().to_string().contains(&certificate.fingerprint()), "the message has the fingerprint");

    // Trusted through the client, it applies to the client and every clone at once.
    let clone = client.clone();
    client.trust().trust(certificate.to_trusted());
    assert_eq!(clone.status().await.unwrap().version_string, "35.0.4");
    assert_eq!(client.signed_in(Credentials { login_name: "alice".into(), app_password: "x".into() }).status().await.unwrap().product_name, "Nextcloud");

    // Another certificate for the same host is refused, and says which one was trusted.
    let other = serve(Kind::Http).await;
    let moved = Client::new_trusting(&format!("https://localhost:{}", other.port), "Vox Nubis (certificate tests)", client.trust().clone()).unwrap();
    let changed = refused(moved.status().await.unwrap_err());
    assert_eq!(changed.sha256, other.sha256);
    assert_eq!(changed.trusted_before.as_deref(), Some(server.sha256.as_str()));
}

#[tokio::test]
async fn the_presented_certificate_is_read_without_trusting_it() {
    let server = serve(Kind::Http).await;
    let client = Client::new(&format!("https://localhost:{}", server.port), "Vox Nubis (certificate tests)").unwrap();
    let certificate = client.presented_certificate().await.unwrap();
    assert_eq!(certificate.sha256, server.sha256);
    assert!(certificate.problem.is_some());
    assert!(client.trust().certificates().is_empty());
    assert!(client.status().await.is_err(), "reading it trusted nothing");
    // A plain address has no certificate.
    assert!(matches!(Client::new("http://localhost:1", "test").unwrap().presented_certificate().await, Err(Error::Address(_))));
}

#[tokio::test]
async fn client_push_is_refused_until_the_certificate_is_trusted() {
    let server = serve(Kind::Push).await;
    let client = Client::new("https://localhost:1", "Vox Nubis (certificate tests)")
        .unwrap()
        .signed_in(Credentials { login_name: "alice".into(), app_password: "x".into() });
    let endpoints = PushEndpoints { websocket: format!("wss://localhost:{}/ws", server.port).parse().unwrap(), pre_auth: None };

    let certificate = refused(push::connect(&client, &endpoints).await.err().expect("refused"));
    assert_eq!(certificate.sha256, server.sha256);

    client.trust().trust(certificate.to_trusted());
    let mut connection = push::connect(&client, &endpoints).await.unwrap();
    assert_eq!(connection.next().await.unwrap(), push::PushEvent::Notification);
}
