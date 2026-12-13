//! Integration tests for the global middleware stack: security headers (design §8.1) and request hardening
//! (design §8.2) on success, 404, 405, 408, 413 and 500 responses.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::time::Duration;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{Method, Request, Response, StatusCode, header};
use axum::routing::{get, post};
use http_body_util::BodyExt;
use kozak_in::config::Config;
use kozak_in::content::Content;
use kozak_in::routes;
use kozak_in::{AppState, apply_layers, build_app, build_metrics_app};
use tower::ServiceExt;

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' \
    https://imageshack.com https://imagizer.imageshack.com https://64.media.tumblr.com https://66.media.tumblr.com; \
    font-src 'self'; connect-src 'self'; frame-src https://www.youtube-nocookie.com; form-action 'self'; \
    base-uri 'none'; frame-ancestors 'none'; manifest-src 'self'";

/// The eight headers of design §8.1 with their exact values.
const EXPECTED_HEADERS: [(&str, &str); 8] = [
    ("content-security-policy", CSP),
    (
        "strict-transport-security",
        "max-age=31536000; includeSubDomains",
    ),
    ("x-content-type-options", "nosniff"),
    ("x-frame-options", "DENY"),
    ("referrer-policy", "strict-origin-when-cross-origin"),
    (
        "permissions-policy",
        "camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()",
    ),
    ("cross-origin-opener-policy", "same-origin"),
    ("cross-origin-resource-policy", "same-origin"),
];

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

/// Test-only handler that panics (the return type gives the closure-free handler a concrete output).
async fn panicking() -> &'static str {
    panic!("test panic")
}

/// The production router plus test-only routes, wrapped in the production layers.
fn test_app() -> Router {
    let router = routes::router(test_state())
        .route("/panic", get(panicking))
        .route(
            "/slow",
            get(|| async {
                tokio::time::sleep(Duration::from_secs(30)).await;
                "too late"
            }),
        )
        .route(
            "/echo",
            post(|body: Bytes| async move { body.len().to_string() }),
        )
        .route(
            "/html",
            get(|| async { axum::response::Html("<p>hello</p>") }),
        )
        .route(
            "/api/v1/test",
            get(|| async { ([(header::CONTENT_TYPE, "application/json")], "{}") }),
        )
        .route(
            "/powered",
            get(|| async { ([("server", "hyper"), ("x-powered-by", "Express")], "x") }),
        );
    apply_layers(router)
}

async fn send(app: Router, request: Request<Body>) -> Response<Body> {
    app.oneshot(request).await.unwrap()
}

fn request(method: Method, uri: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .unwrap()
}

#[track_caller]
fn assert_security_headers(response: &Response<Body>) {
    let headers = response.headers();
    for (name, value) in EXPECTED_HEADERS {
        assert_eq!(
            headers.get(name).map(|v| v.to_str().unwrap()),
            Some(value),
            "header {name} on {}",
            response.status()
        );
    }
    assert!(
        !headers.contains_key(header::SERVER),
        "server header present"
    );
    assert!(
        !headers.contains_key("x-powered-by"),
        "x-powered-by present"
    );
    assert!(
        !headers.contains_key(header::SET_COOKIE),
        "set-cookie present"
    );
}

async fn body_string(response: Response<Body>) -> String {
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[tokio::test]
async fn healthz_has_security_headers() {
    let response = send(build_app(test_state()), request(Method::GET, "/healthz")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_security_headers(&response);
    // text/plain outside /api/: no default Cache-Control.
    assert!(!response.headers().contains_key(header::CACHE_CONTROL));
}

/// Every route of `routes::router`, one request each, with the expected status. A new route gets a line here
/// (doc/recipes.md); the test below then proves the global middleware covers it.
const ROUTES: &[(Method, &str, StatusCode)] = &[
    (Method::GET, "/", StatusCode::OK),
    (Method::GET, "/resume", StatusCode::OK),
    (Method::GET, "/contact", StatusCode::OK),
    (Method::POST, "/contact", StatusCode::SEE_OTHER),
    // No Content-Type: the contact API answers 415 before reading the body.
    (
        Method::POST,
        "/api/v1/contact",
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
    ),
    (Method::GET, "/my-setup", StatusCode::OK),
    (Method::GET, "/talks", StatusCode::OK),
    (Method::GET, "/speeches", StatusCode::MOVED_PERMANENTLY),
    (Method::GET, "/resume/", StatusCode::MOVED_PERMANENTLY),
    (Method::GET, "/sitemap.xml", StatusCode::OK),
    (Method::GET, "/robots.txt", StatusCode::OK),
    (Method::GET, "/healthz", StatusCode::OK),
    (Method::GET, "/assets/css/main.css", StatusCode::OK),
    (Method::GET, "/files/bp.pdf", StatusCode::OK),
    (Method::GET, "/favicon.ico", StatusCode::OK),
];

#[tokio::test]
async fn every_route_has_security_headers() {
    for (method, uri, status) in ROUTES {
        let response = send(build_app(test_state()), request(method.clone(), uri)).await;
        assert_eq!(response.status(), *status, "{method} {uri}");
        assert_security_headers(&response);
    }
}

#[tokio::test]
async fn not_found_has_security_headers() {
    let response = send(build_app(test_state()), request(Method::GET, "/nope")).await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_security_headers(&response);
}

#[tokio::test]
async fn method_not_allowed_has_security_headers() {
    let response = send(build_app(test_state()), request(Method::POST, "/healthz")).await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
    assert_security_headers(&response);
}

#[tokio::test]
async fn panic_returns_500_with_security_headers() {
    let response = send(test_app(), request(Method::GET, "/panic")).await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_security_headers(&response);
    assert!(response.headers().contains_key("x-request-id"));
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    let body = body_string(response).await;
    assert!(body.contains("<h1>500</h1>"), "{body}");
    assert!(!body.contains("test panic"));
}

#[tokio::test]
async fn body_over_16_kib_with_content_length_returns_413_with_security_headers() {
    let body = vec![b'a'; 17 * 1024];
    let request = Request::builder()
        .method(Method::POST)
        .uri("/echo")
        .header(header::CONTENT_LENGTH, body.len())
        .body(Body::from(body))
        .unwrap();
    let response = send(test_app(), request).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_security_headers(&response);
}

#[tokio::test]
async fn body_over_16_kib_without_content_length_returns_413_with_security_headers() {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/echo")
        .body(Body::from(vec![b'a'; 17 * 1024]))
        .unwrap();
    assert!(!request.headers().contains_key(header::CONTENT_LENGTH));
    let response = send(test_app(), request).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_security_headers(&response);
}

#[tokio::test]
async fn body_of_16_kib_is_accepted() {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/echo")
        .body(Body::from(vec![b'a'; 16 * 1024]))
        .unwrap();
    let response = send(test_app(), request).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body_string(response).await, "16384");
}

#[tokio::test(start_paused = true)]
async fn slow_handler_returns_408_with_security_headers() {
    let response = send(test_app(), request(Method::GET, "/slow")).await;
    assert_eq!(response.status(), StatusCode::REQUEST_TIMEOUT);
    assert_security_headers(&response);
}

#[tokio::test]
async fn server_identifying_headers_are_removed() {
    let response = send(test_app(), request(Method::GET, "/powered")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_security_headers(&response);
}

#[tokio::test]
async fn html_gets_no_cache_and_api_gets_no_store() {
    let response = send(test_app(), request(Method::GET, "/html")).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    let response = send(test_app(), request(Method::GET, "/api/v1/test")).await;
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
}

#[tokio::test]
async fn valid_request_id_is_echoed() {
    let request = Request::builder()
        .uri("/healthz")
        .header("x-request-id", "valid-id-1234")
        .body(Body::empty())
        .unwrap();
    let response = send(build_app(test_state()), request).await;
    assert_eq!(response.headers()["x-request-id"], "valid-id-1234");
}

#[tokio::test]
async fn invalid_request_id_is_replaced() {
    for invalid in ["short", "<script>alert(1)</script>", "abc def12"] {
        let request = Request::builder()
            .uri("/healthz")
            .header("x-request-id", invalid)
            .body(Body::empty())
            .unwrap();
        let response = send(build_app(test_state()), request).await;
        let id = response.headers()["x-request-id"].to_str().unwrap();
        assert_ne!(id, invalid);
        assert_eq!(id.len(), 32, "{id}");
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
    }
}

#[tokio::test]
async fn missing_request_id_is_generated() {
    let response = send(build_app(test_state()), request(Method::GET, "/healthz")).await;
    let id = response.headers()["x-request-id"].to_str().unwrap();
    assert_eq!(id.len(), 32, "{id}");
    assert!(id.bytes().all(|b| b.is_ascii_hexdigit()), "{id}");
}

#[tokio::test]
async fn metrics_listener_has_security_headers() {
    for (method, uri, status) in [
        (Method::GET, "/metrics", StatusCode::OK),
        (Method::GET, "/nope", StatusCode::NOT_FOUND),
        (Method::POST, "/metrics", StatusCode::METHOD_NOT_ALLOWED),
    ] {
        let response = send(build_metrics_app(), request(method.clone(), uri)).await;
        assert_eq!(response.status(), status, "{method} {uri}");
        assert_security_headers(&response);
    }
}
