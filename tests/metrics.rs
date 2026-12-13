//! Integration tests for the Prometheus metrics (design §4, §5 `METRICS_ADDR`): the metrics router renders the
//! HTTP and contact metrics, the public router does not expose `/metrics`.
//!
//! The recorder is process-wide, so the tests only assert that series exist, never exact counts.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{get, get_text, send, test_state};
use kozak_in::{build_app, build_metrics_app};

const PROMETHEUS_CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

async fn scrape() -> String {
    let (response, text) = get_text(build_metrics_app(), "/metrics").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        PROMETHEUS_CONTENT_TYPE
    );
    text
}

#[tokio::test]
async fn public_router_does_not_expose_metrics() {
    let app = build_app(test_state());
    let (response, body) = get_text(app.clone(), "/metrics").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(!body.contains("http_requests_total"), "{body}");
    let (response, _) = get(app, "/metrics/").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn metrics_router_serves_only_metrics() {
    let (response, _) = get(build_metrics_app(), "/").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let (response, _) = get(build_metrics_app(), "/healthz").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        build_metrics_app(),
        Request::post("/metrics").body(Body::empty()).unwrap(),
    )
    .await
    .0;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn requests_and_submissions_are_counted() {
    let app = build_app(test_state());
    let (response, _) = get(app.clone(), "/talks").await;
    assert_eq!(response.status(), StatusCode::OK);
    let (response, _) = get(app.clone(), "/assets/css/does-not-exist.css").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let (response, _) = get(app.clone(), "/no/such/page-4711").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    let response = send(
        app.clone(),
        Request::post("/api/v1/contact")
            .header(header::CONTENT_TYPE, "text/plain")
            .body(Body::from("x"))
            .unwrap(),
    )
    .await
    .0;
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);

    let text = scrape().await;
    for series in [
        r#"http_requests_total{method="GET",route="/talks",status="200"}"#,
        r#"http_requests_total{method="GET",route="/assets/{*path}",status="404"}"#,
        r#"http_requests_total{method="GET",route="unmatched",status="404"}"#,
        r#"http_requests_total{method="POST",route="/api/v1/contact",status="415"}"#,
        r#"http_request_duration_seconds_bucket{method="GET",route="/talks",le="0.001"}"#,
        r#"http_request_duration_seconds_count{method="GET",route="/talks"}"#,
        r#"contact_submissions_total{result="unsupported"}"#,
        r#"build_info{version=""#,
    ] {
        assert!(text.contains(series), "missing {series} in\n{text}");
    }
    // Never the raw path of an unmatched request (unbounded label values).
    assert!(!text.contains("page-4711"), "{text}");
    assert!(!text.contains("does-not-exist"), "{text}");
}

#[tokio::test]
async fn rate_limited_submissions_are_counted() {
    use axum::extract::connect_info::MockConnectInfo;
    let app = build_app(test_state()).layer(MockConnectInfo(
        "192.0.2.77:1".parse::<std::net::SocketAddr>().unwrap(),
    ));
    for _ in 0..6 {
        send(
            app.clone(),
            Request::post("/api/v1/contact")
                .header(header::CONTENT_TYPE, "text/plain")
                .body(Body::from("x"))
                .unwrap(),
        )
        .await;
    }
    let text = scrape().await;
    assert!(
        text.contains(r#"contact_submissions_total{result="rate_limited"}"#),
        "{text}"
    );
    assert!(
        text.contains(r#"http_requests_total{method="POST",route="/api/v1/contact",status="429"}"#),
        "{text}"
    );
}
