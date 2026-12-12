//! HTTP handlers for embedded assets (design §6, §9): `/assets/{*path}`, `/files/{name}` and `/favicon.ico`.
//!
//! Rules: unsafe paths (see [`assets::is_safe_path`]) and unknown files → 404; `ETag` + `If-None-Match` → 304;
//! `Cache-Control` is immutable for a year only when the `v` query parameter equals the current hash, otherwise
//! one hour. `HEAD` is answered by axum from the `GET` handler (same headers, no body).

use axum::body::Body;
use axum::extract::Path;
use axum::extract::rejection::PathRejection;
use axum::http::{HeaderMap, HeaderValue, Response, StatusCode, Uri, header};

use crate::assets::{self, Asset};

/// `Cache-Control` for a request whose `v` matches the asset's current hash.
pub const CACHE_CONTROL_IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// `Cache-Control` for a request without `v` or with a stale one.
pub const CACHE_CONTROL_SHORT: &str = "public, max-age=3600";

/// `GET /assets/{*path}`: any file under `assets/`.
pub async fn asset(
    uri: Uri,
    headers: HeaderMap,
    path: Result<Path<String>, PathRejection>,
) -> Response<Body> {
    match path {
        Ok(Path(path)) => serve(&path, &uri, &headers),
        // Invalid percent-encoding (e.g. not UTF-8): nothing to serve.
        Err(_) => super::not_found_response(),
    }
}

/// `GET /files/{name}`: a file from `assets/files/` (the thesis PDFs linked from the resumé).
pub async fn file(
    uri: Uri,
    headers: HeaderMap,
    name: Result<Path<String>, PathRejection>,
) -> Response<Body> {
    match name {
        // `{name}` never spans a `/` in the raw path, but a decoded `%2F` could.
        Ok(Path(name)) if !name.contains('/') => serve(&format!("files/{name}"), &uri, &headers),
        _ => super::not_found_response(),
    }
}

/// `GET /favicon.ico`.
pub async fn favicon(uri: Uri, headers: HeaderMap) -> Response<Body> {
    serve("favicon.ico", &uri, &headers)
}

/// Serves the asset at `path` (relative to `assets/`, percent-decoded) or the 404 response.
fn serve(path: &str, uri: &Uri, request_headers: &HeaderMap) -> Response<Body> {
    let Some(asset) = assets::is_safe_path(path)
        .then(|| assets::lookup(path))
        .flatten()
    else {
        return super::not_found_response();
    };

    let cache_control = if query_param(uri, "v") == Some(asset.hashes.version.as_str()) {
        CACHE_CONTROL_IMMUTABLE
    } else {
        CACHE_CONTROL_SHORT
    };
    let not_modified = if_none_match_matches(request_headers, &asset.hashes.etag);

    let Asset {
        data,
        content_type,
        hashes,
    } = asset;
    let mut response = if not_modified {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        response
    } else {
        let mut response = Response::new(Body::from(data));
        let headers = response.headers_mut();
        if let Ok(value) = HeaderValue::from_str(&content_type) {
            headers.insert(header::CONTENT_TYPE, value);
        }
        if content_type == "application/pdf" {
            headers.insert(
                header::CONTENT_DISPOSITION,
                HeaderValue::from_static("inline"),
            );
        }
        response
    };
    let headers = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&hashes.etag) {
        headers.insert(header::ETAG, value);
    }
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(cache_control),
    );
    response
}

/// Value of the first query parameter `name` (raw, not percent-decoded: hashes are plain hex).
fn query_param<'a>(uri: &'a Uri, name: &str) -> Option<&'a str> {
    uri.query()?.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        (key == name).then_some(value)
    })
}

/// Whether any `If-None-Match` header matches `etag` (weak comparison, RFC 9110 §13.1.2; `*` matches).
fn if_none_match_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .map(str::trim)
        .any(|candidate| {
            candidate == "*" || candidate.strip_prefix("W/").unwrap_or(candidate) == etag
        })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn query_param_finds_the_value() {
        let uri: Uri = "/assets/a.css?x=1&v=abc&v=def".parse().unwrap();
        assert_eq!(query_param(&uri, "v"), Some("abc"));
        assert_eq!(query_param(&uri, "x"), Some("1"));
        assert_eq!(query_param(&uri, "y"), None);
        let uri: Uri = "/assets/a.css?v".parse().unwrap();
        assert_eq!(query_param(&uri, "v"), Some(""));
        let uri: Uri = "/assets/a.css".parse().unwrap();
        assert_eq!(query_param(&uri, "v"), None);
    }

    #[test]
    fn if_none_match_comparison() {
        let etag = "\"0123456789abcdef\"";
        let check = |values: &[&str]| {
            let mut headers = HeaderMap::new();
            for value in values {
                headers.append(header::IF_NONE_MATCH, HeaderValue::from_str(value).unwrap());
            }
            if_none_match_matches(&headers, etag)
        };
        assert!(check(&[etag]));
        assert!(check(&["W/\"0123456789abcdef\""]));
        assert!(check(&["\"other\", \"0123456789abcdef\""]));
        assert!(check(&["\"other\"", etag]));
        assert!(check(&["*"]));
        assert!(!check(&[]));
        assert!(!check(&["\"other\""]));
        assert!(!check(&["0123456789abcdef"]));
    }
}
