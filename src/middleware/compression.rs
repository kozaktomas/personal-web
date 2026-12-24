//! Response compression (gzip, brotli) for text-like responses (design §9).
//!
//! Only text-like media types are compressed: `text/*` (HTML, CSS, plain text), JavaScript, JSON, XML and SVG.
//! Fonts (woff2 is already compressed), raster images and PDFs are sent as they are — compressing them costs CPU
//! for little or no gain.

use axum::http::{Extensions, HeaderMap, StatusCode, Version, header};
use tower_http::compression::CompressionLayer;
use tower_http::compression::predicate::{And, Predicate, SizeAbove};

/// Responses smaller than this many bytes are not compressed (same as tower-http's default).
pub const MIN_SIZE_BYTES: u64 = 32;

/// Media types outside `text/*` that are compressed.
const COMPRESSIBLE_MEDIA_TYPES: &[&str] = &[
    "application/javascript",
    "application/json",
    "application/manifest+json",
    "application/xml",
    "image/svg+xml",
];

/// The compression predicate: text-like content type and a body of at least [`MIN_SIZE_BYTES`].
pub type CompressionPredicate =
    And<SizeAbove, fn(StatusCode, Version, &HeaderMap, &Extensions) -> bool>;

/// Builds the compression layer (gzip + brotli, text-like types only).
#[must_use]
pub fn layer() -> CompressionLayer<CompressionPredicate> {
    let text_like: fn(StatusCode, Version, &HeaderMap, &Extensions) -> bool = has_compressible_type;
    CompressionLayer::new()
        .gzip(true)
        .br(true)
        .no_deflate()
        .no_zstd()
        .compress_when(SizeAbove::new(MIN_SIZE_BYTES).and(text_like))
}

/// Predicate adapter over [`is_compressible`] for the response's `Content-Type`.
fn has_compressible_type(
    _status: StatusCode,
    _version: Version,
    headers: &HeaderMap,
    _extensions: &Extensions,
) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(is_compressible)
}

/// Whether a `Content-Type` value denotes a text-like media type worth compressing.
#[must_use]
pub fn is_compressible(content_type: &str) -> bool {
    let essence = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    essence.starts_with("text/") || COMPRESSIBLE_MEDIA_TYPES.contains(&essence.as_str())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn text_like_types_are_compressible() {
        for content_type in [
            "text/html; charset=utf-8",
            "text/css; charset=utf-8",
            "text/plain",
            "Text/CSS",
            "application/javascript; charset=utf-8",
            "application/json",
            "application/xml",
            "image/svg+xml",
        ] {
            assert!(is_compressible(content_type), "{content_type}");
        }
    }

    #[test]
    fn binary_types_are_not_compressible() {
        for content_type in [
            "font/woff2",
            "font/woff",
            "font/ttf",
            "application/vnd.ms-fontobject",
            "image/png",
            "image/jpeg",
            "image/x-icon",
            "application/pdf",
            "application/octet-stream",
            "",
        ] {
            assert!(!is_compressible(content_type), "{content_type}");
        }
    }
}
