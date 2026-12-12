//! Integration tests for the contact API rate limits (design §7 step 1, §8.3): per client IP 5 / 15 min, global
//! 60 / 1 h, `429` with `Retry-After` and the exact JSON, client IP from connect info or the trusted header.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::connect_info::MockConnectInfo;
use axum::http::{Request, StatusCode, header};
use common::{config_with, send, test_state};
use jiff::SignedDuration;
use kozak_in::clock::FixedClock;
use kozak_in::content::Content;
use kozak_in::middleware::security_headers::SECURITY_HEADERS;
use kozak_in::{AppState, build_app};

const NOW: &str = "2026-12-10T12:00:00Z";
const URI: &str = "/api/v1/contact";
const TOO_MANY: &str =
    r#"{"status":"error","message":"Too many messages. Please try again later."}"#;

fn harness(state: AppState) -> (AppState, Arc<FixedClock>) {
    let clock = Arc::new(FixedClock::new(NOW.parse().unwrap()));
    (state.with_clock(clock.clone()), clock)
}

fn addr(s: &str) -> SocketAddr {
    s.parse().unwrap()
}

/// A JSON POST (an empty object: fails validation with 422 when it gets past the rate limit).
fn post() -> Request<Body> {
    Request::post(URI)
        .header(header::CONTENT_TYPE, "application/json")
        .body(Body::from("{}"))
        .unwrap()
}

/// [`post`] from TCP peer `peer` (connect info in the request extensions, as the server provides it).
fn post_from(peer: &str) -> Request<Body> {
    let mut request = post();
    request.extensions_mut().insert(ConnectInfo(addr(peer)));
    request
}

async fn status(app: &Router, request: Request<Body>) -> StatusCode {
    send(app.clone(), request).await.0.status()
}

#[tokio::test]
async fn sixth_post_from_one_ip_gets_429_with_retry_after() {
    let (state, clock) = harness(test_state());
    let app = build_app(state).layer(MockConnectInfo(addr("192.0.2.1:40000")));

    for i in 0..5 {
        assert_eq!(
            status(&app, post()).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "request {i}"
        );
        clock.advance(SignedDuration::from_secs(60));
    }
    let (response, body) = send(app.clone(), post()).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(std::str::from_utf8(&body).unwrap(), TOO_MANY);
    // The window opened at the first request, 5 minutes ago.
    assert_eq!(response.headers()[header::RETRY_AFTER], "600");
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    for (name, value) in SECURITY_HEADERS {
        assert_eq!(response.headers()[*name], *value, "{name}");
    }

    // Another client is not affected.
    assert_eq!(
        status(&app, post_from("192.0.2.2:40000")).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );

    // After the window the first client may post again.
    clock.advance(SignedDuration::from_secs(600));
    assert_eq!(status(&app, post()).await, StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn rate_limit_comes_before_the_other_checks() {
    let (state, _clock) = harness(test_state());
    let app = build_app(state);
    for _ in 0..5 {
        let mut request = Request::post(URI)
            .header(header::CONTENT_TYPE, "text/plain")
            .body(Body::from("x"))
            .unwrap();
        request
            .extensions_mut()
            .insert(ConnectInfo(addr("192.0.2.1:1")));
        assert_eq!(
            status(&app, request).await,
            StatusCode::UNSUPPORTED_MEDIA_TYPE
        );
    }
    let mut request = Request::post(URI)
        .header(header::CONTENT_TYPE, "text/plain")
        .body(Body::from("x"))
        .unwrap();
    request
        .extensions_mut()
        .insert(ConnectInfo(addr("192.0.2.1:2")));
    assert_eq!(status(&app, request).await, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn global_limit_is_60_per_hour() {
    let (state, _clock) = harness(test_state());
    let app = build_app(state);
    for i in 0..60_u8 {
        assert_eq!(
            status(&app, post_from(&format!("198.51.100.{i}:5000"))).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "request {i}"
        );
    }
    let (response, body) = send(app.clone(), post_from("203.0.113.1:5000")).await;
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(std::str::from_utf8(&body).unwrap(), TOO_MANY);
    assert_eq!(response.headers()[header::RETRY_AFTER], "3600");
}

#[tokio::test]
async fn per_ip_denials_do_not_use_up_the_global_budget() {
    let (state, _clock) = harness(test_state());
    let app = build_app(state);
    for _ in 0..50 {
        status(&app, post_from("192.0.2.1:1")).await;
    }
    // 5 counted for 192.0.2.1, the 45 denied ones refunded: 55 other clients still fit.
    for i in 0..55_u8 {
        assert_eq!(
            status(&app, post_from(&format!("198.51.100.{i}:5000"))).await,
            StatusCode::UNPROCESSABLE_ENTITY,
            "request {i}"
        );
    }
    assert_eq!(
        status(&app, post_from("203.0.113.1:5000")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn get_contact_is_not_limited() {
    let (state, _clock) = harness(test_state());
    let app = build_app(state).layer(MockConnectInfo(addr("192.0.2.1:40000")));
    for _ in 0..10 {
        let response = send(
            app.clone(),
            Request::get("/contact").body(Body::empty()).unwrap(),
        )
        .await
        .0;
        assert_eq!(response.status(), StatusCode::OK);
    }
    // The GETs did not count: the full POST budget is still there.
    for _ in 0..5 {
        assert_eq!(status(&app, post()).await, StatusCode::UNPROCESSABLE_ENTITY);
    }
    assert_eq!(status(&app, post()).await, StatusCode::TOO_MANY_REQUESTS);
    // And the page still works for the limited client.
    let response = send(
        app.clone(),
        Request::get("/contact").body(Body::empty()).unwrap(),
    )
    .await
    .0;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn trusted_header_identifies_the_client() {
    let config = config_with(&[("TRUSTED_CLIENT_IP_HEADER", "CF-Connecting-IP")]);
    let (state, _clock) = harness(AppState::new(config, Content::load().unwrap()));
    // Every request comes from the same tunnel peer.
    let app = build_app(state).layer(MockConnectInfo(addr("10.0.0.1:40000")));
    let from = |client: &str| {
        let mut request = post();
        request
            .headers_mut()
            .insert("cf-connecting-ip", client.parse().unwrap());
        request
    };
    for _ in 0..5 {
        assert_eq!(
            status(&app, from("198.51.100.7")).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    assert_eq!(
        status(&app, from("198.51.100.7")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        status(&app, from("198.51.100.8")).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[tokio::test]
async fn spoofed_header_is_ignored_when_not_configured() {
    let (state, _clock) = harness(test_state());
    let app = build_app(state).layer(MockConnectInfo(addr("192.0.2.1:40000")));
    for i in 0..6 {
        let mut request = post();
        request.headers_mut().insert(
            "cf-connecting-ip",
            format!("198.51.100.{i}").parse().unwrap(),
        );
        let expected = if i < 5 {
            StatusCode::UNPROCESSABLE_ENTITY
        } else {
            StatusCode::TOO_MANY_REQUESTS
        };
        assert_eq!(status(&app, request).await, expected, "request {i}");
    }
}

#[tokio::test]
async fn ipv6_clients_share_their_64() {
    let (state, _clock) = harness(test_state());
    let app = build_app(state);
    for i in 1..=5 {
        assert_eq!(
            status(&app, post_from(&format!("[2001:db8:1:2::{i}]:5000"))).await,
            StatusCode::UNPROCESSABLE_ENTITY
        );
    }
    assert_eq!(
        status(&app, post_from("[2001:db8:1:2:ffff::9]:5000")).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(
        status(&app, post_from("[2001:db8:1:3::1]:5000")).await,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}
