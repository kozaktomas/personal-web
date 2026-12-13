//! Access log (design §8.2): one JSON line per request at INFO.
//!
//! Fields: `request_id`, `method`, `path` (without the query string, it may carry data), `status`,
//! `duration_ms`, `user_agent` (at most [`MAX_USER_AGENT_CHARS`] characters). Bodies and other headers
//! (Cookie, Authorization, …) are never logged. The rest of the request runs inside a `request` span carrying the
//! request id, so every log line emitted while handling it carries the id too.

use std::time::Instant;

use axum::extract::Request;
use axum::http::header;
use axum::middleware::Next;
use axum::response::Response;
use tracing::Instrument;

use super::request_id::RequestId;

/// Maximum number of characters of the `User-Agent` header written to the log.
pub const MAX_USER_AGENT_CHARS: usize = 200;

/// Placeholder when the request carries no id (the request-id layer is missing).
const NO_REQUEST_ID: &str = "-";

/// Middleware (`axum::middleware::from_fn`) logging the request after the response is produced.
///
/// Must run inside the request-id layer so [`RequestId`] is in the extensions.
pub async fn access_log(request: Request, next: Next) -> Response {
    let start = Instant::now();
    let request_id = request
        .extensions()
        .get::<RequestId>()
        .map_or_else(|| NO_REQUEST_ID.to_owned(), |id| id.as_str().to_owned());
    let method = request.method().clone();
    let path = request.uri().path().to_owned();
    let user_agent = request
        .headers()
        .get(header::USER_AGENT)
        .map(|v| truncate_chars(&String::from_utf8_lossy(v.as_bytes()), MAX_USER_AGENT_CHARS))
        .unwrap_or_default();

    let span = tracing::info_span!("request", request_id = %request_id);
    let response = next.run(request).instrument(span).await;

    let duration_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    tracing::info!(
        request_id = %request_id,
        method = %method,
        path = %path,
        status = response.status().as_u16(),
        duration_ms,
        user_agent = %user_agent,
        "request"
    );
    response
}

/// The first `max` characters of `value` (whole characters, never splitting a code point).
fn truncate_chars(value: &str, max: usize) -> String {
    value.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::io;
    use std::sync::{Arc, Mutex};

    use axum::Router;
    use axum::body::Body;
    use axum::http::StatusCode;
    use axum::routing::get;
    use tower::ServiceExt;
    use tracing_subscriber::EnvFilter;
    use tracing_subscriber::fmt::MakeWriter;

    use super::*;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Buffer {
        type Writer = Buffer;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[test]
    fn truncate_keeps_whole_characters() {
        assert_eq!(truncate_chars("abc", 200), "abc");
        assert_eq!(truncate_chars(&"ž".repeat(250), 200), "ž".repeat(200));
    }

    #[tokio::test]
    async fn logs_one_json_line_without_query_or_secrets() {
        let buffer = Buffer::default();
        let subscriber = crate::telemetry::subscriber(EnvFilter::new("info"), buffer.clone());
        let _guard = tracing::subscriber::set_default(subscriber);

        let app = Router::new()
            .route(
                "/teapot",
                get(|| async {
                    tracing::info!("inside handler");
                    StatusCode::IM_A_TEAPOT
                }),
            )
            .layer(axum::middleware::from_fn(access_log))
            .layer(axum::middleware::from_fn(
                super::super::request_id::request_id,
            ));
        let request = Request::builder()
            .uri("/teapot?email=someone%40example.invalid")
            .header("x-request-id", "valid-id-1234")
            .header(header::USER_AGENT, format!("agent/{}", "x".repeat(300)))
            .header(header::COOKIE, "session=cookie-value")
            .header(header::AUTHORIZATION, "Bearer auth-value")
            .body(Body::from("body-value"))
            .unwrap();
        let response = app.oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::IM_A_TEAPOT);

        let out = String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "{out}");
        assert!(
            lines[0].contains("\"request_id\":\"valid-id-1234\""),
            "handler line: {}",
            lines[0]
        );

        let line = lines[1];
        assert!(line.starts_with("{\"log_app\":\"kozak_in\""), "{line}");
        assert!(line.contains("\"level\":\"INFO\""), "{line}");
        assert!(line.contains("\"request_id\":\"valid-id-1234\""), "{line}");
        assert!(line.contains("\"method\":\"GET\""), "{line}");
        assert!(line.contains("\"path\":\"/teapot\""), "{line}");
        assert!(line.contains("\"status\":418"), "{line}");
        assert!(line.contains("\"duration_ms\":"), "{line}");
        let expected_ua = format!("\"user_agent\":\"agent/{}\"", "x".repeat(194));
        assert!(line.contains(&expected_ua), "{line}");
        for forbidden in [
            "email",
            "example.invalid",
            "cookie-value",
            "auth-value",
            "body-value",
        ] {
            assert!(!out.contains(forbidden), "{forbidden} leaked: {out}");
        }
    }
}
