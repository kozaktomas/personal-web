//! Integration tests for `/healthz` and the fallback for unknown paths.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use kozak_in::config::Config;
use kozak_in::content::Content;
use kozak_in::{AppState, build_app};
use tower::ServiceExt;

fn test_state() -> AppState {
    let vars = HashMap::from([
        (
            "CAPTCHA_SECRET".to_owned(),
            "test-secret-0123456789abcdefghijklmnop".to_owned(),
        ),
        (
            "DISCORD_WEBHOOK_URL".to_owned(),
            "https://discord.invalid/api/webhooks/1/test-token".to_owned(),
        ),
    ]);
    AppState::new(Config::from_map(&vars).unwrap(), Content::load().unwrap())
}

async fn send(method: Method, uri: &str) -> (StatusCode, Option<String>, String) {
    let request = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap();
    let response = build_app(test_state()).oneshot(request).await.unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_owned());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (
        status,
        content_type,
        String::from_utf8(body.to_vec()).unwrap(),
    )
}

#[tokio::test]
async fn healthz_returns_ok() {
    let (status, content_type, body) = send(Method::GET, "/healthz").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type.as_deref(), Some("text/plain; charset=utf-8"));
    assert_eq!(body, "ok");
}

#[tokio::test]
async fn healthz_supports_head() {
    let (status, _, body) = send(Method::HEAD, "/healthz").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.is_empty());
}

#[tokio::test]
async fn unknown_path_returns_404() {
    let (status, content_type, body) = send(Method::GET, "/nope").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(content_type.as_deref(), Some("text/html; charset=utf-8"));
    assert!(body.contains("<h1>404</h1>"), "{body}");
}
