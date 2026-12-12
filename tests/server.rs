//! Integration tests for the accept loop (`kozak_in::server`) over real TCP: header read timeout (slowloris),
//! idle keep-alive connections, `ConnectInfo` for the per-IP rate limit, and graceful shutdown during a slow
//! request (design §8.2, `docs/security-review.md` items 7 and 15).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use axum::routing::get;
use common::test_state;
use kozak_in::server::{HEADER_READ_TIMEOUT, serve_with_header_timeout};
use kozak_in::{REQUEST_TIMEOUT, apply_layers, build_app, routes};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::JoinHandle;

/// Short header timeout so the tests stay fast; production uses [`HEADER_READ_TIMEOUT`].
const TEST_HEADER_TIMEOUT: Duration = Duration::from_millis(300);

/// A running server: its address, the shutdown trigger and the task of the accept loop.
struct Server {
    addr: SocketAddr,
    shutdown: Option<oneshot::Sender<()>>,
    task: JoinHandle<std::io::Result<()>>,
}

impl Server {
    async fn start(app: Router) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let (tx, rx) = oneshot::channel::<()>();
        let task = tokio::spawn(serve_with_header_timeout(
            listener,
            app,
            async {
                let _ = rx.await;
            },
            TEST_HEADER_TIMEOUT,
        ));
        Self {
            addr,
            shutdown: Some(tx),
            task,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    async fn stop(mut self) {
        let _ = self.shutdown.take().unwrap().send(());
        tokio::time::timeout(Duration::from_secs(5), self.task)
            .await
            .expect("server did not shut down")
            .unwrap()
            .unwrap();
    }
}

/// Reads until the peer closes the connection; fails if that takes longer than `limit`.
async fn read_until_closed(stream: &mut TcpStream, limit: Duration) -> Vec<u8> {
    let mut received = Vec::new();
    tokio::time::timeout(limit, async {
        let mut buf = [0_u8; 1024];
        loop {
            match stream.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => received.extend_from_slice(&buf[..n]),
            }
        }
    })
    .await
    .expect("the server kept the connection open");
    received
}

#[test]
fn production_header_timeout_equals_the_request_timeout() {
    assert_eq!(HEADER_READ_TIMEOUT, REQUEST_TIMEOUT);
}

#[tokio::test]
async fn serves_the_app() {
    let server = Server::start(build_app(test_state())).await;
    let response = reqwest::get(server.url("/healthz")).await.unwrap();
    assert_eq!(response.status(), 200);
    assert!(response.headers().contains_key("content-security-policy"));
    assert_eq!(response.text().await.unwrap(), "ok");
    server.stop().await;
}

#[tokio::test]
async fn slowloris_connection_is_closed_after_the_header_timeout() {
    let server = Server::start(build_app(test_state())).await;
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    // An incomplete request head, then silence (a slowloris client would trickle more bytes now and then).
    stream
        .write_all(b"GET / HTTP/1.1\r\nHost: localhost\r\nX-Slow: 1")
        .await
        .unwrap();
    let received = read_until_closed(&mut stream, TEST_HEADER_TIMEOUT * 10).await;
    // hyper may answer 408 before closing; it must never serve the page.
    let text = String::from_utf8_lossy(&received);
    assert!(!text.contains("200 OK"), "{text}");
    server.stop().await;
}

#[tokio::test]
async fn idle_connection_is_closed_after_the_header_timeout() {
    let server = Server::start(build_app(test_state())).await;
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    let received = read_until_closed(&mut stream, TEST_HEADER_TIMEOUT * 10).await;
    assert!(
        !String::from_utf8_lossy(&received).contains("200 OK"),
        "unexpected response"
    );
    server.stop().await;
}

#[tokio::test]
async fn idle_keep_alive_connection_is_closed_after_the_header_timeout() {
    let server = Server::start(build_app(test_state())).await;
    let mut stream = TcpStream::connect(server.addr).await.unwrap();
    stream
        .write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\n\r\n")
        .await
        .unwrap();
    // The response arrives, then the connection idles and must be closed by the server.
    let received = read_until_closed(&mut stream, TEST_HEADER_TIMEOUT * 10).await;
    let text = String::from_utf8_lossy(&received);
    assert!(text.starts_with("HTTP/1.1 200 OK"), "{text}");
    assert_eq!(text.matches("HTTP/1.1").count(), 1, "{text}");
    server.stop().await;
}

#[tokio::test]
async fn peer_address_reaches_the_handlers() {
    let app = Router::new().route(
        "/peer",
        get(|ConnectInfo(peer): ConnectInfo<SocketAddr>| async move { peer.ip().to_string() }),
    );
    let server = Server::start(app).await;
    let body = reqwest::get(server.url("/peer"))
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(body, "127.0.0.1");
    server.stop().await;
}

#[tokio::test]
async fn per_ip_rate_limit_applies_over_tcp() {
    let server = Server::start(build_app(test_state())).await;
    let client = reqwest::Client::new();
    let mut statuses = Vec::new();
    for _ in 0..6 {
        let response = client
            .post(server.url("/api/v1/contact"))
            .header("content-type", "text/plain")
            .body("x")
            .send()
            .await
            .unwrap();
        statuses.push(response.status().as_u16());
    }
    // Five per IP and window (design §8.3); the sixth is limited because the peer address is known.
    assert_eq!(statuses, [415, 415, 415, 415, 415, 429]);
    server.stop().await;
}

#[tokio::test]
async fn graceful_shutdown_completes_a_slow_request() {
    let router = routes::router(test_state()).route(
        "/slow",
        get(|| async {
            tokio::time::sleep(Duration::from_millis(700)).await;
            "finished"
        }),
    );
    let server = Server::start(apply_layers(router)).await;
    let url = server.url("/slow");
    let request = tokio::spawn(async move { reqwest::get(url).await });
    // Let the request reach the handler, then ask the server to stop (what SIGTERM does in main).
    tokio::time::sleep(Duration::from_millis(200)).await;
    let addr = server.addr;
    server.stop().await;

    let response = request.await.unwrap().unwrap();
    assert_eq!(response.status(), 200);
    assert_eq!(response.text().await.unwrap(), "finished");
    // The listener is closed: new connections are refused.
    assert!(TcpStream::connect(addr).await.is_err());
}
