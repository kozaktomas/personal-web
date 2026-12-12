//! Mapping of failures to HTTP responses.
//!
//! For now only the panic response lives here; the HTML error page and JSON errors for `/api` (design §6.1)
//! replace the plain-text body later without touching the layer setup in [`crate::apply_layers`].

use std::any::Any;

use axum::body::Body;
use axum::http::{HeaderValue, Response, StatusCode, header};

use crate::routes::TEXT_PLAIN;

/// Body of the response sent when a handler panics.
pub const INTERNAL_SERVER_ERROR_BODY: &str = "Internal Server Error";

/// Response for a caught panic (used by `CatchPanicLayer`): `500 text/plain`, never the panic message.
///
/// The panic payload is logged at ERROR (it comes from our own code, not from the client), the response body
/// is fixed so no internals leak to the client.
#[must_use]
pub fn panic_response(err: Box<dyn Any + Send + 'static>) -> Response<Body> {
    let detail = err
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| err.downcast_ref::<&str>().copied())
        .unwrap_or("non-string panic payload");
    tracing::error!(panic = detail, "handler panicked");

    let mut response = Response::new(Body::from(INTERNAL_SERVER_ERROR_BODY));
    *response.status_mut() = StatusCode::INTERNAL_SERVER_ERROR;
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static(TEXT_PLAIN));
    response
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use http_body_util::BodyExt;

    use super::*;

    #[tokio::test]
    async fn panic_response_is_plain_500_without_the_panic_message() {
        let response = panic_response(Box::new(String::from("secret detail")));
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(response.headers()[header::CONTENT_TYPE], TEXT_PLAIN);
        let body = response.into_body().collect().await.unwrap().to_bytes();
        assert_eq!(&body[..], INTERNAL_SERVER_ERROR_BODY.as_bytes());
    }

    #[test]
    fn panic_response_accepts_any_payload() {
        assert_eq!(
            panic_response(Box::new("static str")).status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
        assert_eq!(
            panic_response(Box::new(42_u32)).status(),
            StatusCode::INTERNAL_SERVER_ERROR
        );
    }
}
