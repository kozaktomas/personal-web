//! Security headers on every response (design §8.1).
//!
//! All values live in this file: the eight fixed headers in [`SECURITY_HEADERS`], the Content-Security-Policy
//! in [`CSP_DIRECTIVES`] (one entry per directive, so extending it is a one-line change). The middleware also
//! strips `Server` / `X-Powered-By` and adds a default `Cache-Control` when the handler did not set one.

use std::sync::LazyLock;

use axum::extract::Request;
use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
use axum::middleware::Next;
use axum::response::Response;

/// Content-Security-Policy directives, joined with `"; "` into the header value.
pub const CSP_DIRECTIVES: &[&str] = &[
    "default-src 'none'",
    "script-src 'self'",
    "style-src 'self'",
    "img-src 'self' https://imageshack.com https://imagizer.imageshack.com https://64.media.tumblr.com \
     https://66.media.tumblr.com",
    "font-src 'self'",
    "connect-src 'self'",
    "frame-src https://www.youtube-nocookie.com",
    "form-action 'self'",
    "base-uri 'none'",
    "frame-ancestors 'none'",
    "manifest-src 'self'",
];

/// Fixed security headers other than the CSP (name, value).
pub const SECURITY_HEADERS: &[(&str, &str)] = &[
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

/// `Cache-Control` for HTML responses that did not set their own.
pub const CACHE_CONTROL_HTML: &str = "no-cache";

/// `Cache-Control` for responses under `/api/` that did not set their own.
pub const CACHE_CONTROL_API: &str = "no-store";

/// Path prefix of the JSON API.
const API_PREFIX: &str = "/api/";

/// Headers that reveal the server software; removed from every response.
const REMOVED_HEADERS: &[&str] = &["server", "x-powered-by"];

/// The CSP header value: [`CSP_DIRECTIVES`] joined with `"; "`.
#[must_use]
pub fn content_security_policy() -> String {
    CSP_DIRECTIVES.join("; ")
}

/// Pre-built header values, validated once. The directives are ASCII literals (checked by a unit test), so the
/// fallback to the strictest policy is unreachable in practice but keeps this panic-free.
static HEADERS: LazyLock<Vec<(HeaderName, HeaderValue)>> = LazyLock::new(|| {
    let csp = HeaderValue::from_str(&content_security_policy())
        .unwrap_or_else(|_| HeaderValue::from_static("default-src 'none'"));
    std::iter::once((header::CONTENT_SECURITY_POLICY, csp))
        .chain(SECURITY_HEADERS.iter().map(|&(name, value)| {
            (
                HeaderName::from_static(name),
                HeaderValue::from_static(value),
            )
        }))
        .collect()
});

/// Middleware (`axum::middleware::from_fn`) adding the security headers to the response of `next`.
pub async fn security_headers(request: Request, next: Next) -> Response {
    let is_api = request.uri().path().starts_with(API_PREFIX);
    let mut response = next.run(request).await;
    apply(response.headers_mut(), is_api);
    response
}

/// Sets the security headers (overwriting any handler value), removes server-identifying headers and adds the
/// default `Cache-Control` when none is set: `no-store` under `/api/`, `no-cache` for `text/html`.
fn apply(headers: &mut HeaderMap, is_api: bool) {
    for (name, value) in HEADERS.iter() {
        headers.insert(name.clone(), value.clone());
    }
    for name in REMOVED_HEADERS {
        headers.remove(*name);
    }
    if !headers.contains_key(header::CACHE_CONTROL) {
        let default = if is_api {
            Some(CACHE_CONTROL_API)
        } else if is_html(headers) {
            Some(CACHE_CONTROL_HTML)
        } else {
            None
        };
        if let Some(value) = default {
            headers.insert(header::CACHE_CONTROL, HeaderValue::from_static(value));
        }
    }
}

/// True when the `Content-Type` media type is `text/html` (parameters such as `charset` ignored).
fn is_html(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case("text/html"))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    /// The CSP exactly as written in design §8.1.
    const DESIGN_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' \
        https://imageshack.com https://imagizer.imageshack.com https://64.media.tumblr.com \
        https://66.media.tumblr.com; font-src 'self'; connect-src 'self'; frame-src https://www.youtube-nocookie.com; \
        form-action 'self'; base-uri 'none'; frame-ancestors 'none'; manifest-src 'self'";

    #[test]
    fn csp_equals_design() {
        assert_eq!(content_security_policy(), DESIGN_CSP);
    }

    #[test]
    fn csp_is_a_valid_header_value() {
        let value = HeaderValue::from_str(&content_security_policy()).unwrap();
        assert_eq!(HEADERS[0].1, value);
    }

    #[test]
    fn all_eight_headers_are_set_and_overwrite_handler_values() {
        let mut headers = HeaderMap::new();
        headers.insert("x-frame-options", HeaderValue::from_static("SAMEORIGIN"));
        apply(&mut headers, false);
        assert_eq!(HEADERS.len(), 8);
        assert_eq!(headers["x-frame-options"], "DENY");
        assert_eq!(headers[header::CONTENT_SECURITY_POLICY], DESIGN_CSP);
        for (name, value) in SECURITY_HEADERS {
            assert_eq!(headers[*name], *value, "{name}");
        }
    }

    #[test]
    fn server_identifying_headers_are_removed() {
        let mut headers = HeaderMap::new();
        headers.insert(header::SERVER, HeaderValue::from_static("hyper"));
        headers.insert("x-powered-by", HeaderValue::from_static("Express"));
        apply(&mut headers, false);
        assert!(!headers.contains_key(header::SERVER));
        assert!(!headers.contains_key("x-powered-by"));
    }

    #[test]
    fn html_gets_no_cache() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        );
        apply(&mut headers, false);
        assert_eq!(headers[header::CACHE_CONTROL], CACHE_CONTROL_HTML);
    }

    #[test]
    fn api_gets_no_store() {
        let mut headers = HeaderMap::new();
        headers.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/json"),
        );
        apply(&mut headers, true);
        assert_eq!(headers[header::CACHE_CONTROL], CACHE_CONTROL_API);
    }

    #[test]
    fn other_content_gets_no_cache_control() {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain"));
        apply(&mut headers, false);
        assert!(!headers.contains_key(header::CACHE_CONTROL));
    }

    #[test]
    fn handler_cache_control_is_kept() {
        let mut headers = HeaderMap::new();
        headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html"));
        headers.insert(
            header::CACHE_CONTROL,
            HeaderValue::from_static("public, max-age=31536000, immutable"),
        );
        apply(&mut headers, false);
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
    }
}
