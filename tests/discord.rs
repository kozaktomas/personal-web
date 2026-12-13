//! Discord notifier against a wiremock webhook (design §8.5), plus the notifier wiring in `AppState`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use kozak_in::clock::FixedClock;
use kozak_in::notify::{CapturingNotifier, ContactMessage, DiscordNotifier, Notifier, NotifyError};
use serde_json::{Value, json};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const WEBHOOK_PATH: &str = "/api/webhooks/1/test-token";
const NOW: &str = "2026-12-10T14:05:00Z";

fn message(name: &str, email: &str, content: &str) -> ContactMessage {
    ContactMessage {
        name: name.to_owned(),
        email: email.to_owned(),
        content: content.to_owned(),
    }
}

fn notifier(server: &MockServer) -> DiscordNotifier {
    DiscordNotifier::new(
        &format!("{}{WEBHOOK_PATH}", server.uri()),
        Arc::new(FixedClock::new(NOW.parse().unwrap())),
    )
    .unwrap()
}

/// A webhook answering every POST with `status`.
async fn webhook(status: u16) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(WEBHOOK_PATH))
        .respond_with(ResponseTemplate::new(status))
        .mount(&server)
        .await;
    server
}

/// JSON bodies of all requests the server received, in order.
async fn bodies(server: &MockServer) -> Vec<Value> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|request| serde_json::from_slice(&request.body).unwrap())
        .collect()
}

fn content_of(body: &Value) -> String {
    body["content"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn payload_is_exact() {
    let server = webhook(204).await;
    notifier(&server)
        .notify(&message("Jan", "jan@example.com", "Hello there"))
        .await
        .unwrap();

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(
        requests[0].headers.get("content-type").unwrap(),
        "application/json"
    );
    let body: Value = serde_json::from_slice(&requests[0].body).unwrap();
    assert_eq!(
        body,
        json!({
            "username": "kozak.in BOT",
            "content": "__**NEW MESSAGE - 2026-12-10 15:05**__\n**Name:** Jan\n**Email:** jan@example.com\n\nHello there",
            "allowed_mentions": {"parse": []},
        })
    );
    assert!(content_of(&body).contains("NEW MESSAGE - 2026-12-10 15:05"));
    assert_eq!(body["allowed_mentions"]["parse"], json!([]));
    assert_eq!(body["username"], "kozak.in BOT");
}

#[tokio::test]
async fn mentions_stay_text() {
    let server = webhook(204).await;
    notifier(&server)
        .notify(&message(
            "Jan",
            "jan@example.com",
            "@everyone @here <@123> look",
        ))
        .await
        .unwrap();

    let body = &bodies(&server).await[0];
    assert!(content_of(body).ends_with("\n\n@everyone @here <@123> look"));
    assert_eq!(body["allowed_mentions"], json!({"parse": []}));
}

#[tokio::test]
async fn control_characters_are_cleaned() {
    let server = webhook(204).await;
    notifier(&server)
        .notify(&message(
            "a\nb\u{0007}c",
            "jan@\u{0000}example.com\r\n",
            "line 1\r\nline\u{0000} 2",
        ))
        .await
        .unwrap();

    let content = content_of(&bodies(&server).await[0]);
    assert_eq!(
        content,
        "__**NEW MESSAGE - 2026-12-10 15:05**__\n**Name:** abc\n**Email:** jan@example.com\n\nline 1\nline 2"
    );
}

#[tokio::test]
async fn long_message_is_split_into_ordered_chunks() {
    let server = webhook(204).await;
    let text = "x".repeat(1950);
    notifier(&server)
        .notify(&message("Jan", "jan@example.com", &text))
        .await
        .unwrap();

    let bodies = bodies(&server).await;
    assert_eq!(bodies.len(), 2);
    let chunks: Vec<String> = bodies.iter().map(content_of).collect();
    for (chunk, body) in chunks.iter().zip(&bodies) {
        assert!(
            chunk.chars().count() <= 2000,
            "{} chars",
            chunk.chars().count()
        );
        assert_eq!(body["allowed_mentions"], json!({"parse": []}));
        assert_eq!(body["username"], "kozak.in BOT");
    }
    assert!(chunks[0].starts_with("__**NEW MESSAGE - 2026-12-10 15:05**__\n"));
    let full = format!(
        "__**NEW MESSAGE - 2026-12-10 15:05**__\n**Name:** Jan\n**Email:** jan@example.com\n\n{text}"
    );
    assert_eq!(chunks.concat(), full);
}

#[tokio::test]
async fn server_error_fails() {
    let server = webhook(500).await;
    let result = notifier(&server)
        .notify(&message("Jan", "jan@example.com", "Hello there"))
        .await;
    assert_eq!(result, Err(NotifyError::Status { status: 500 }));
}

#[tokio::test]
async fn first_failing_chunk_stops_the_sending() {
    let server = webhook(500).await;
    let result = notifier(&server)
        .notify(&message("Jan", "jan@example.com", &"x".repeat(5000)))
        .await;
    assert!(result.is_err());
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn slow_webhook_times_out_after_5_seconds() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(204).set_delay(Duration::from_secs(6)))
        .mount(&server)
        .await;

    let started = Instant::now();
    let result = notifier(&server)
        .notify(&message("Jan", "jan@example.com", "Hello there"))
        .await;
    let elapsed = started.elapsed();
    let Err(NotifyError::Transport(reason)) = result else {
        panic!("expected a transport error, got {result:?}");
    };
    assert!(reason.starts_with("timeout"), "{reason}");
    assert!(
        elapsed >= Duration::from_millis(4900) && elapsed < Duration::from_millis(5900),
        "timed out after {elapsed:?}"
    );
}

#[tokio::test]
async fn no_content_succeeds() {
    let server = webhook(204).await;
    let result = notifier(&server)
        .notify(&message("Jan", "jan@example.com", "Hello there"))
        .await;
    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn redirect_is_not_followed() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(WEBHOOK_PATH))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/elsewhere"))
        .mount(&server)
        .await;
    Mock::given(path("/elsewhere"))
        .respond_with(ResponseTemplate::new(204))
        .expect(0)
        .mount(&server)
        .await;

    let result = notifier(&server)
        .notify(&message("Jan", "jan@example.com", "Hello there"))
        .await;
    assert_eq!(result, Err(NotifyError::Status { status: 302 }));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn user_agent_carries_the_crate_version() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(header(
            "user-agent",
            format!("kozak-in/{}", env!("CARGO_PKG_VERSION")).as_str(),
        ))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    notifier(&server)
        .notify(&message("Jan", "jan@example.com", "Hello there"))
        .await
        .unwrap();
}

#[tokio::test]
async fn transport_errors_do_not_leak_the_webhook_token() {
    // Nothing listens on a port that was bound and released again (wiremock pools its servers, so a dropped
    // MockServer keeps answering).
    let uri = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let notifier = DiscordNotifier::new(
        &format!("{uri}{WEBHOOK_PATH}"),
        Arc::new(FixedClock::new(NOW.parse().unwrap())),
    )
    .unwrap();
    let err = notifier
        .notify(&message("Jan", "jan@example.com", "Hello there"))
        .await
        .unwrap_err();
    assert!(matches!(err, NotifyError::Transport(_)), "{err:?}");
    assert!(!err.to_string().contains("test-token"), "{err}");
}

#[tokio::test]
async fn app_state_picks_the_notifier_from_config() {
    assert_eq!(common::test_state().notifier.name(), "discord");
    assert_eq!(common::state_at(NOW).notifier.name(), "discord");

    let dev = kozak_in::config::Config::from_map(&std::collections::HashMap::from([(
        "APP_ENV".to_owned(),
        "development".to_owned(),
    )]))
    .unwrap();
    let state = kozak_in::AppState::new(dev, kozak_in::content::Content::load().unwrap());
    assert_eq!(state.notifier.name(), "log");
}

#[tokio::test]
async fn app_state_accepts_a_capturing_notifier() {
    let capture = Arc::new(CapturingNotifier::new());
    let state = common::test_state().with_notifier(capture.clone());
    let sent = message("Jan", "jan@example.com", "Hello there");
    state.notifier.notify(&sent).await.unwrap();
    assert_eq!(capture.messages(), vec![sent.clone()]);

    capture.set_failing(true);
    assert!(state.notifier.notify(&sent).await.is_err());
    assert_eq!(capture.messages().len(), 1);
}
