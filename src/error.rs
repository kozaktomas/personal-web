//! Mapping of failures to HTTP responses (design §6.1).
//!
//! - [`AppError`] is the error type of page handlers: `NotFound` → the 404 page, `Internal` → the 500 page (the
//!   detail is logged at ERROR inside the request span, so the line carries the request id; it never reaches the
//!   client).
//! - [`error_page`] renders `templates/error.html` for any status; it is also used by the router fallback, the
//!   asset handlers and the panic handler ([`panic_response`]).
//! - Unknown `/api/*` paths get [`api_not_found`] (JSON) instead of the HTML page.

use std::any::Any;

use askama::Template;
use axum::body::Body;
use axum::http::{Response, StatusCode, header};
use axum::response::IntoResponse;

use crate::templates::{self, filters};

/// Message of the 404 page.
pub const NOT_FOUND_MESSAGE: &str = "This page has been stolen!";
/// Message of the 500 page.
pub const INTERNAL_ERROR_MESSAGE: &str = "On no! My code is not working properly. It's disaster. But it's open source and you can fix it!";
/// Message for any other error status.
pub const OTHER_ERROR_MESSAGE: &str = "Server error with no cool message";

/// Body of the JSON 404 for unknown `/api/*` paths.
pub const API_NOT_FOUND_BODY: &str = r#"{"status":"error","message":"Not found"}"#;

/// Last-resort body when even the error page cannot be rendered.
const FALLBACK_BODY: &str = "Internal Server Error";

/// Error of a page handler.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// The page does not exist → 404 page.
    #[error("not found")]
    NotFound,
    /// Something failed on our side → 500 page. The string is logged, never shown.
    #[error("internal error: {0}")]
    Internal(String),
}

impl IntoResponse for AppError {
    fn into_response(self) -> axum::response::Response {
        match self {
            Self::NotFound => error_page(StatusCode::NOT_FOUND),
            Self::Internal(detail) => {
                tracing::error!(error = %detail, "internal error");
                error_page(StatusCode::INTERNAL_SERVER_ERROR)
            }
        }
    }
}

/// The message shown on the error page for `status` (design §6.1).
#[must_use]
pub fn message_for(status: StatusCode) -> &'static str {
    match status {
        StatusCode::NOT_FOUND => NOT_FOUND_MESSAGE,
        StatusCode::INTERNAL_SERVER_ERROR => INTERNAL_ERROR_MESSAGE,
        _ => OTHER_ERROR_MESSAGE,
    }
}

/// `templates/error.html`.
#[derive(Debug, Template)]
#[template(path = "error.html")]
struct ErrorPage {
    code: u16,
    message: &'static str,
}

/// The HTML error page for `status` (code in `<h1>`, message in `<h2>`, link to `/`).
///
/// If rendering fails (it has no dynamic input besides the code, so it should not), a plain-text body is sent
/// with the same status.
#[must_use]
pub fn error_page(status: StatusCode) -> axum::response::Response {
    let page = ErrorPage {
        code: status.as_u16(),
        message: message_for(status),
    };
    match templates::render(&page) {
        Ok(html) => (status, html).into_response(),
        Err(err) => {
            tracing::error!(error = %err, "cannot render the error page");
            (
                status,
                [(header::CONTENT_TYPE, crate::routes::TEXT_PLAIN)],
                FALLBACK_BODY,
            )
                .into_response()
        }
    }
}

/// `404` JSON `{"status":"error","message":"Not found"}` for unknown `/api/*` paths.
#[must_use]
pub fn api_not_found() -> axum::response::Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "application/json")],
        API_NOT_FOUND_BODY,
    )
        .into_response()
}

/// Response for a caught panic (used by `CatchPanicLayer`): the 500 error page, never the panic message.
///
/// The panic payload is logged at ERROR (it comes from our own code, not from the client).
#[must_use]
pub fn panic_response(err: Box<dyn Any + Send + 'static>) -> Response<Body> {
    let detail = err
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| err.downcast_ref::<&str>().copied())
        .unwrap_or("non-string panic payload");
    tracing::error!(panic = detail, "handler panicked");

    error_page(StatusCode::INTERNAL_SERVER_ERROR)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use http_body_util::BodyExt;

    use super::*;

    async fn body(response: axum::response::Response) -> String {
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        String::from_utf8(bytes.to_vec()).unwrap()
    }

    #[test]
    fn messages_per_status() {
        assert_eq!(message_for(StatusCode::NOT_FOUND), NOT_FOUND_MESSAGE);
        assert_eq!(
            message_for(StatusCode::INTERNAL_SERVER_ERROR),
            INTERNAL_ERROR_MESSAGE
        );
        assert_eq!(message_for(StatusCode::BAD_GATEWAY), OTHER_ERROR_MESSAGE);
    }

    #[tokio::test]
    async fn error_page_matches_the_production_body() {
        let response = error_page(StatusCode::NOT_FOUND);
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "text/html; charset=utf-8"
        );
        let html = body(response).await;
        // The <body> of docs/rewrite/reference/not-found.html.
        assert!(
            html.contains(
                "<body>\n<div id=\"notfound\"><div class=\"notfound\"><div class=\"notfound-404\"><h1>404</h1></div>\
                 <h2>This page has been stolen!</h2><a href=\"/\">Go To Homepage</a></div></div></body>"
            ),
            "{html}"
        );
        assert!(html.contains("<title>Error page | Tomas Kozak</title>"));
        assert!(html.contains(&crate::assets::asset_url("css/error.css")));
    }

    #[tokio::test]
    async fn panic_response_is_the_500_page_without_the_panic_message() {
        let response = panic_response(Box::new(String::from("secret detail")));
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let html = body(response).await;
        assert!(html.contains("<h1>500</h1>"));
        assert!(html.contains(INTERNAL_ERROR_MESSAGE.replace('\'', "&#39;").as_str()));
        assert!(!html.contains("secret detail"));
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

    #[tokio::test]
    async fn internal_error_hides_the_detail() {
        let response = AppError::Internal("db password is hunter2".to_owned()).into_response();
        assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
        assert!(!body(response).await.contains("hunter2"));
    }

    #[tokio::test]
    async fn api_not_found_is_json() {
        let response = api_not_found();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(body(response).await, API_NOT_FOUND_BODY);
    }
}
