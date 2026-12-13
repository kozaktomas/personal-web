//! The metrics listener (`METRICS_ADDR`, design §5): `GET /metrics` in the Prometheus text format 0.0.4 and
//! nothing else. It is a separate router on a separate port, so the public listener (and the tunnel in front of
//! it) never exposes the metrics.

use axum::Router;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use metrics_exporter_prometheus::PrometheusHandle;

use super::TEXT_PLAIN;

/// `Content-Type` of the Prometheus text exposition format.
pub const PROMETHEUS_CONTENT_TYPE: &str = "text/plain; version=0.0.4; charset=utf-8";

/// The router of the metrics listener, rendering from `handle`.
pub fn router(handle: PrometheusHandle) -> Router {
    Router::new()
        .route("/metrics", get(metrics))
        .fallback(not_found)
        .with_state(handle)
}

/// `GET /metrics`.
async fn metrics(State(handle): State<PrometheusHandle>) -> Response {
    // Drains histogram samples into their buckets; also run periodically by `main` (crate docs: "Upkeep").
    handle.run_upkeep();
    (
        [(header::CONTENT_TYPE, PROMETHEUS_CONTENT_TYPE)],
        handle.render(),
    )
        .into_response()
}

/// Anything else: plain-text 404.
async fn not_found() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, TEXT_PLAIN)],
        "Not found\n",
    )
        .into_response()
}
