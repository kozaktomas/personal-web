//! kozak.in: the personal website of Tomáš Kozák, served by a single axum application.
//!
//! The binding design contract is `docs/rewrite/design.md`.

#![forbid(unsafe_code)]

pub mod assets;
pub mod client_ip;
pub mod clock;
pub mod config;
pub mod content;
pub mod domain;
pub mod error;
pub mod middleware;
pub mod notify;
pub mod ratelimit;
pub mod routes;
pub mod server;
pub mod state;
pub mod telemetry;
pub mod templates;

use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use tower::ServiceBuilder;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::timeout::TimeoutLayer;

pub use crate::state::AppState;

/// Maximum request body size in bytes (design §8.2).
pub const BODY_LIMIT_BYTES: usize = 16 * 1024;

/// Maximum time to produce a response; longer requests get `408` (design §8.2).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// Builds the complete HTTP application of the public listener for the given state.
pub fn build_app(state: AppState) -> Router {
    apply_layers(routes::router(state))
}

/// Builds the application of the metrics listener (`METRICS_ADDR`): only `GET /metrics`, rendered from the
/// process-wide recorder ([`telemetry::metrics_handle`]).
///
/// It gets the security headers (design §8.1 says every response), panic → 500 and the request timeout, but not
/// the access log or the HTTP metrics: Prometheus scrapes every few seconds and would drown both.
pub fn build_metrics_app() -> Router {
    routes::metrics::router(telemetry::metrics_handle()).layer(
        ServiceBuilder::new()
            .layer(axum::middleware::from_fn(
                middleware::security_headers::security_headers,
            ))
            .layer(CatchPanicLayer::custom(error::panic_response))
            .layer(RequestBodyLimitLayer::new(BODY_LIMIT_BYTES))
            .layer(TimeoutLayer::with_status_code(
                StatusCode::REQUEST_TIMEOUT,
                REQUEST_TIMEOUT,
            )),
    )
}

/// Wraps `router` in the global middleware stack (design §8.1, §8.2).
///
/// Separate from [`build_app`] so tests can add extra routes (e.g. one that panics) before the layers.
/// Order, outermost first — every response, including those produced by the inner layers, passes the outer ones:
///
/// 1. security headers (also on 408/413/500),
/// 2. request id (so the access log and the response carry it),
/// 3. access log (sees the final status, incl. 408/413/500),
/// 4. HTTP metrics ([`middleware::metrics::track`], also sees 408/413/500; the route template comes from the
///    `route_layer` in [`routes::router`]),
/// 5. compression (gzip/br for text-like types, [`middleware::compression`]; inside the access log so the log
///    records the handler's status, outside the inner layers so 408/413/500 bodies are covered too),
/// 6. panic → 500 ([`error::panic_response`]),
/// 7. JSON 413 for `/api/` ([`routes::contact::payload_too_large_json`], wraps the body limit),
/// 8. body limit → 413,
/// 9. timeout → 408 (innermost because `Timeout` needs a response body with `Default`, which the body-limit
///    response body does not implement; the order of these two does not change behaviour).
///
/// Also installs the metrics recorder ([`telemetry::metrics_handle`]) if that has not happened yet.
pub fn apply_layers(router: Router) -> Router {
    let _ = telemetry::metrics_handle();
    router.layer(
        ServiceBuilder::new()
            .layer(axum::middleware::from_fn(
                middleware::security_headers::security_headers,
            ))
            .layer(axum::middleware::from_fn(
                middleware::request_id::request_id,
            ))
            .layer(axum::middleware::from_fn(
                middleware::access_log::access_log,
            ))
            .layer(axum::middleware::from_fn(middleware::metrics::track))
            .layer(middleware::compression::layer())
            .layer(CatchPanicLayer::custom(error::panic_response))
            .layer(axum::middleware::from_fn(
                routes::contact::payload_too_large_json,
            ))
            .layer(RequestBodyLimitLayer::new(BODY_LIMIT_BYTES))
            .layer(TimeoutLayer::with_status_code(
                StatusCode::REQUEST_TIMEOUT,
                REQUEST_TIMEOUT,
            )),
    )
}
