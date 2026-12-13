//! Request id (design §8.2): taken from the client's `X-Request-Id` when it is safe, generated otherwise.
//!
//! The id is stored in the request extensions as [`RequestId`] (read by the access log and later by handlers)
//! and echoed in the `X-Request-Id` response header.

use std::fmt::{self, Write as _};

use axum::extract::Request;
use axum::http::{HeaderName, HeaderValue};
use axum::middleware::Next;
use axum::response::Response;

/// Name of the request/response header carrying the id.
pub const REQUEST_ID_HEADER: HeaderName = HeaderName::from_static("x-request-id");

/// Minimum length of an accepted client id.
const MIN_LEN: usize = 8;

/// Maximum length of an accepted client id.
const MAX_LEN: usize = 64;

/// Number of random bytes of a generated id (hex-encoded → 32 characters).
const GENERATED_BYTES: usize = 16;

/// The id of the current request, stored in the request extensions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestId(String);

impl RequestId {
    /// The id as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RequestId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// True when `value` matches `^[A-Za-z0-9-]{8,64}$` (ASCII only).
#[must_use]
pub fn is_valid_request_id(value: &str) -> bool {
    (MIN_LEN..=MAX_LEN).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// A fresh id: 16 random bytes as 32 lowercase hex characters.
#[must_use]
pub fn generate_request_id() -> String {
    let mut bytes = [0_u8; GENERATED_BYTES];
    rand::fill(&mut bytes[..]);
    let mut id = String::with_capacity(GENERATED_BYTES * 2);
    for byte in bytes {
        // Writing into a String cannot fail.
        let _ = write!(id, "{byte:02x}");
    }
    id
}

/// Middleware (`axum::middleware::from_fn`): resolves the id, stores it in the extensions, echoes it.
pub async fn request_id(mut request: Request, next: Next) -> Response {
    let id = request
        .headers()
        .get(&REQUEST_ID_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| is_valid_request_id(v))
        .map_or_else(generate_request_id, str::to_owned);
    // Both sources are restricted to [A-Za-z0-9-], so this never fails; skip the header rather than panic.
    let header = HeaderValue::from_str(&id).ok();
    request.extensions_mut().insert(RequestId(id));

    let mut response = next.run(request).await;
    if let Some(header) = header {
        response.headers_mut().insert(REQUEST_ID_HEADER, header);
    }
    response
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn accepts_valid_ids() {
        assert!(is_valid_request_id("abcdEFGH-1234"));
        assert!(is_valid_request_id("12345678"));
        assert!(is_valid_request_id(&"a".repeat(64)));
        assert!(is_valid_request_id(&"-".repeat(8)));
    }

    #[test]
    fn rejects_invalid_ids() {
        assert!(!is_valid_request_id(""));
        assert!(!is_valid_request_id("abcdefg"), "7 chars");
        assert!(!is_valid_request_id(&"a".repeat(65)), "65 chars");
        assert!(!is_valid_request_id("abc def12"));
        assert!(!is_valid_request_id("<script>"));
        assert!(!is_valid_request_id("abcdéfgh"), "non-ASCII");
        assert!(!is_valid_request_id("ščřžýáíé"), "non-ASCII, 8 chars");
        assert!(!is_valid_request_id("abc_defgh"));
        assert!(!is_valid_request_id("abcdefgh\n"));
    }

    #[test]
    fn generated_ids_are_32_hex_and_unique() {
        let a = generate_request_id();
        let b = generate_request_id();
        assert_eq!(a.len(), 32);
        assert!(
            a.bytes()
                .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
        );
        assert!(is_valid_request_id(&a));
        assert_ne!(a, b);
    }
}
