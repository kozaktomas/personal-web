//! Liveness endpoint used by the container healthcheck and Kubernetes probes.

use axum::http::header;
use axum::response::IntoResponse;

use super::TEXT_PLAIN;

/// `GET /healthz`: `200 text/plain` body `ok` while the process is up (no external dependencies).
pub async fn healthz() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, TEXT_PLAIN)], "ok")
}
