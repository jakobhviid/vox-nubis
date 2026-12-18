//! Signing in to a server with a self-signed certificate, against the lab server (`lab/nextcloud-server`): the lab is
//! plain HTTP behind its tunnel, so each test puts a TLS proxy of its own in front of it, on `localhost` with a
//! certificate made for the test. Sign-in stops with the certificate's details, continues once it is trusted, the
//! account's requests and Client Push go through it, and another certificate for the same host is refused. Ignored
//! in a normal `cargo test`:
//!
//! ```sh
//! set -a; . lab/nextcloud-server/.env.local; set +a
//! cargo test -p vox-core --test certificates_contract -- --ignored --test-threads=1
//! ```

#![cfg(feature = "tls")]

use std::net::SocketAddr;
use std::sync::Arc;
use talk_api::push;
use talk_api::{Client, Credentials, Trust};
use tokio_rustls::rustls;
use vox_core::account::{self, SignInError};

fn env(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| panic!("{key} is not set: source lab/nextcloud-server/.env.local"))
}

fn credentials(user: &str) -> Credentials {
    let upper = user.to_uppercase();
    Credentials { login_name: env(&format!("NC_{upper}_USER")), app_password: env(&format!("NC_{upper}_APP_PASSWORD")) }
}

fn user_agent() -> String {
    vox_core::product::user_agent("certificate tests")
}

/// Where a lab URL's host and port are, from here (the lab's URLs all name their port).
fn address_of(url: &str) -> SocketAddr {
    let authority = url.split("://").nth(1).and_then(|rest| rest.split('/').next()).unwrap();
    std::net::ToSocketAddrs::to_socket_addrs(authority).unwrap().next().unwrap()
}

/// A self-signed certificate for `localhost`, and its fingerprint.
struct Certificate {
    acceptor: tokio_rustls::TlsAcceptor,
    sha256: String,
}

fn certificate() -> Certificate {
    use sha2::Digest;
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_string()]).unwrap();
    let der = generated.cert.der().clone();
    let sha256 = sha2::Sha256::digest(der.as_ref()).iter().map(|byte| format!("{byte:02x}")).collect();
    let key = rustls::pki_types::PrivateKeyDer::try_from(generated.signing_key.serialize_der()).unwrap();
    #[allow(deprecated)]
    let provider = rustls::crypto::ring::default_provider();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der], key)
        .unwrap();
    Certificate { acceptor: tokio_rustls::TlsAcceptor::from(Arc::new(config)), sha256 }
}

/// Listens on `127.0.0.1`, ends TLS with the certificate, and passes the bytes to `target`. Its port.
async fn proxy(certificate: &Certificate, target: SocketAddr) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let acceptor = certificate.acceptor.clone();
    tokio::spawn(async move {
        loop {
            let Ok((socket, _)) = listener.accept().await else { return };
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(socket).await else { return };
                let Ok(mut upstream) = tokio::net::TcpStream::connect(target).await else { return };
                let _ = tokio::io::copy_bidirectional(&mut tls, &mut upstream).await;
            });
        }
    });
    port
}

#[tokio::test]
#[ignore]
async fn sign_in_stops_for_an_untrusted_certificate_and_continues_once_trusted() {
    let certificate = certificate();
    let port = proxy(&certificate, address_of(&env("NEXTCLOUD_URL"))).await;
    let server = format!("https://localhost:{port}");

    let refused = account::begin_sign_in(&server, &user_agent(), &[]).await.err().expect("sign-in stops");
    let presented = refused.untrusted_certificate().expect("for the certificate").clone();
    assert!(matches!(refused, SignInError::Api(talk_api::Error::UntrustedCertificate(_))));
    assert_eq!(presented.host, "localhost");
    assert_eq!(presented.sha256, certificate.sha256);
    assert!(presented.is_self_signed() && presented.is_for_host() && !presented.is_out_of_date(vox_core::now_seconds()));
    assert_eq!(presented.problem.as_deref(), Some("it is not issued by an authority this system trusts"));
    assert!(presented.trusted_before.is_none());

    // The person checked the fingerprint and trusts it: sign-in continues to the browser.
    let trusted = vec![presented.to_trusted()];
    let pending = account::begin_sign_in(&server, &user_agent(), &trusted).await.unwrap();
    assert!(pending.login_url().contains("/login/v2/flow/"), "{}", pending.login_url());

    // The app password the browser would hand back, and the account made from it keeps the certificate.
    let client = Client::new_trusting(&server, &user_agent(), Trust::new(trusted.clone())).unwrap().signed_in(credentials("alice"));
    let (account, kept) = account::sign_in_with(&client, credentials("alice")).await.unwrap();
    assert_eq!(account.trusted_certificates, trusted);
    assert_eq!(account.server, format!("{server}/"));

    // The client the app makes from the kept account on its next start.
    let client = account.client(kept, &user_agent()).unwrap();
    assert!(!client.conversations(None).await.unwrap().conversations.is_empty());

    // Client Push through a TLS proxy of its own, on the same host with the same certificate.
    let push_port = proxy(&certificate, address_of(&env("NC_PUSH_WS_URL"))).await;
    let mut endpoints = client.capabilities().await.unwrap().push.expect("the lab server has Client Push");
    endpoints.websocket = format!("wss://localhost:{push_port}/ws").parse().unwrap();
    assert!(endpoints.usable_by(&client));
    push::connect(&client, &endpoints).await.unwrap();
    // Without the certificate the WebSocket itself is refused (no pre-authentication: straight to the push server).
    let untrusting = Client::new(&server, &user_agent()).unwrap().signed_in(credentials("alice"));
    let websocket_only = push::PushEndpoints { pre_auth: None, ..endpoints };
    let refused = push::connect(&untrusting, &websocket_only).await.err().expect("refused");
    assert_eq!(refused.untrusted_certificate().map(|presented| presented.sha256.as_str()), Some(certificate.sha256.as_str()));
}

#[tokio::test]
#[ignore]
async fn another_certificate_for_a_trusted_host_is_refused() {
    let first = certificate();
    let second = certificate();
    let nextcloud = address_of(&env("NEXTCLOUD_URL"));
    let first_port = proxy(&first, nextcloud).await;
    let second_port = proxy(&second, nextcloud).await;

    let presented = account::begin_sign_in(&format!("https://localhost:{first_port}"), &user_agent(), &[]).await.err().unwrap().untrusted_certificate().unwrap().clone();
    let trusted = vec![presented.to_trusted()];
    let client = Client::new_trusting(&format!("https://localhost:{first_port}"), &user_agent(), Trust::new(trusted.clone())).unwrap().signed_in(credentials("alice"));
    let (mut account, credentials) = account::sign_in_with(&client, credentials("alice")).await.unwrap();

    // The same host ("localhost") now presents another certificate: refused, never accepted silently, and the error
    // says which certificate was trusted for it.
    account.server = format!("https://localhost:{second_port}/");
    let changed = account.client(credentials.clone(), &user_agent()).unwrap().capabilities().await.expect_err("refused");
    let changed = changed.untrusted_certificate().expect("for the certificate");
    assert_eq!(changed.sha256, second.sha256);
    assert_eq!(changed.trusted_before.as_deref(), Some(first.sha256.as_str()));
    let again = account::begin_sign_in(&account.server, &user_agent(), &trusted).await.err().unwrap();
    assert_eq!(again.untrusted_certificate().unwrap().trusted_before.as_deref(), Some(first.sha256.as_str()));

    // Trusting the new one replaces the old: the first is refused from then on.
    account.trust_certificate(changed.to_trusted());
    assert_eq!(account.trusted_certificates.len(), 1);
    account.client(credentials.clone(), &user_agent()).unwrap().capabilities().await.unwrap();
    account.server = format!("https://localhost:{first_port}/");
    let old = account.client(credentials, &user_agent()).unwrap().capabilities().await.expect_err("refused");
    assert_eq!(old.untrusted_certificate().unwrap().sha256, first.sha256);
}
