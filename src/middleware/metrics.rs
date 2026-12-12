//! HTTP metrics (design §4): `http_requests_total{method,route,status}` and
//! `http_request_duration_seconds{method,route}`.
//!
//! `route` is the matched path template (`/assets/{*path}`), never the raw path, so the label set stays bounded;
//! requests that match no route (the 404 fallback) are `unmatched`. axum only knows the matched route after
//! routing, which happens inside the router, while the outer middleware stack runs before it. So two pieces work
//! together:
//!
//! - [`track`] (outer, in [`crate::apply_layers`]) puts an empty [`RouteSlot`] into the request extensions and
//!   records the metrics once the response is there — also for responses produced by outer layers (408, 413,
//!   panics → 500);
//! - [`mark_route`] (a `route_layer` in [`crate::routes::router`], so it only runs for matched routes) fills the
//!   slot with axum's [`MatchedPath`].

use std::sync::{Arc, OnceLock};
use std::time::Instant;

use axum::extract::{MatchedPath, Request};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::Response;

use crate::telemetry::{HTTP_REQUEST_DURATION_SECONDS, HTTP_REQUESTS_TOTAL};

/// `route` label of requests that matched no route.
pub const UNMATCHED: &str = "unmatched";

/// Shared slot for the matched route of one request, written by [`mark_route`], read by [`track`].
#[derive(Debug, Clone, Default)]
pub struct RouteSlot(Arc<OnceLock<MatchedPath>>);

/// Middleware (`axum::middleware::from_fn`) recording the request metrics after the response is produced.
pub async fn track(mut request: Request, next: Next) -> Response {
    let start = Instant::now();
    let method = method_label(request.method());
    let slot = RouteSlot::default();
    request.extensions_mut().insert(slot.clone());

    let response = next.run(request).await;

    let route = slot
        .0
        .get()
        .map_or_else(|| UNMATCHED.to_owned(), |path| path.as_str().to_owned());
    let status = response.status().as_u16().to_string();
    metrics::counter!(
        HTTP_REQUESTS_TOTAL,
        "method" => method,
        "route" => route.clone(),
        "status" => status
    )
    .increment(1);
    metrics::histogram!(
        HTTP_REQUEST_DURATION_SECONDS,
        "method" => method,
        "route" => route
    )
    .record(start.elapsed().as_secs_f64());
    response
}

/// Route-layer middleware copying axum's [`MatchedPath`] into the request's [`RouteSlot`] (if [`track`] runs).
pub async fn mark_route(request: Request, next: Next) -> Response {
    if let (Some(slot), Some(path)) = (
        request.extensions().get::<RouteSlot>(),
        request.extensions().get::<MatchedPath>(),
    ) {
        let _ = slot.0.set(path.clone());
    }
    next.run(request).await
}

/// The `method` label: standard methods by name, anything else `other` (bounded label values).
fn method_label(method: &Method) -> &'static str {
    match *method {
        Method::GET => "GET",
        Method::HEAD => "HEAD",
        Method::POST => "POST",
        Method::PUT => "PUT",
        Method::DELETE => "DELETE",
        Method::PATCH => "PATCH",
        Method::OPTIONS => "OPTIONS",
        Method::CONNECT => "CONNECT",
        Method::TRACE => "TRACE",
        _ => "other",
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn custom_methods_are_bucketed() {
        assert_eq!(method_label(&Method::GET), "GET");
        assert_eq!(method_label(&Method::TRACE), "TRACE");
        assert_eq!(
            method_label(&Method::from_bytes(b"PROPFIND").unwrap()),
            "other"
        );
    }
}
