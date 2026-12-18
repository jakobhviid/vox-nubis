//! Link previews looked up from this computer, against a tiny web server inside the test: the page's head read,
//! its picture fetched, no credentials sent.

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// Serves `/` with the page and `/cover.png` with a few bytes, and keeps each request's head.
async fn serve(page: &'static str) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let kept = requests.clone();
    tokio::spawn(async move {
        loop {
            let Ok((mut stream, _)) = listener.accept().await else { break };
            let kept = kept.clone();
            tokio::spawn(async move {
                let mut buffer = vec![0u8; 8192];
                let read = stream.read(&mut buffer).await.unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).to_string();
                kept.lock().unwrap().push(request.clone());
                let (kind, body): (&str, Vec<u8>) = if request.starts_with("GET /cover.png") { ("image/png", b"\x89PNG fake".to_vec()) } else { ("text/html", page.as_bytes().to_vec()) };
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = stream.write_all(head.as_bytes()).await;
                let _ = stream.write_all(&body).await;
            });
        }
    });
    (address, requests)
}

#[tokio::test]
async fn a_page_is_read_and_its_picture_fetched_without_credentials() {
    let (address, requests) = serve(r#"<html><head><meta property="og:title" content="A test page"><meta name="twitter:image" content="/cover.png"></head></html>"#).await;
    let head = talk_api::pages::look_up(&format!("{address}/")).await.unwrap();
    assert_eq!(head.title.as_deref(), Some("A test page"));
    let picture = head.image.clone().unwrap();
    assert_eq!(picture, format!("{address}/cover.png"));
    assert_eq!(talk_api::pages::picture(&picture).await.unwrap(), b"\x89PNG fake");
    for request in requests.lock().unwrap().iter() {
        let lower = request.to_ascii_lowercase();
        assert!(!lower.contains("authorization:") && !lower.contains("cookie:"), "{request}");
    }
}
