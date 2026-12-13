//! Integration tests for embedded assets (design §9): bodies, caching, ETags, path safety, compression and the
//! security headers on asset responses.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::path::Path;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{Method, Request, Response, StatusCode, header};
use http_body_util::BodyExt;
use kozak_in::assets::{asset_url, version_of};
use kozak_in::config::Config;
use kozak_in::content::Content;
use kozak_in::{AppState, build_app};
use tower::ServiceExt;

const IMMUTABLE: &str = "public, max-age=31536000, immutable";
const SHORT: &str = "public, max-age=3600";

fn app() -> Router {
    let vars = HashMap::from([
        (
            "CAPTCHA_SECRET".to_owned(),
            "test-secret-0123456789abcdefghijklmnop".to_owned(),
        ),
        (
            "DISCORD_WEBHOOK_URL".to_owned(),
            "https://discord.invalid/api/webhooks/1/test-token".to_owned(),
        ),
    ]);
    build_app(AppState::new(
        Config::from_map(&vars).unwrap(),
        Content::load().unwrap(),
    ))
}

async fn send(request: Request<Body>) -> (Response<Body>, Bytes) {
    let response = app().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (Response::from_parts(parts, Body::empty()), bytes)
}

async fn get(uri: &str) -> (Response<Body>, Bytes) {
    send(Request::get(uri).body(Body::empty()).unwrap()).await
}

fn on_disk(path: &str) -> Vec<u8> {
    std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("assets")
            .join(path),
    )
    .unwrap()
}

fn header_value(response: &Response<Body>, name: header::HeaderName) -> &str {
    response.headers()[name].to_str().unwrap()
}

fn raleway_woff2() -> String {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/fonts/raleway");
    let name = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .find(|name| name.ends_with(".woff2"))
        .unwrap();
    format!("fonts/raleway/{name}")
}

#[tokio::test]
async fn serves_files_byte_identical_with_content_type() {
    let font = raleway_woff2();
    let cases = [
        (
            "/assets/css/main.css".to_owned(),
            "css/main.css".to_owned(),
            "text/css; charset=utf-8",
        ),
        (
            "/assets/images/me.jpg".to_owned(),
            "images/me.jpg".to_owned(),
            "image/jpeg",
        ),
        (format!("/assets/{font}"), font.clone(), "font/woff2"),
        (
            "/files/dp.pdf".to_owned(),
            "files/dp.pdf".to_owned(),
            "application/pdf",
        ),
        (
            "/favicon.ico".to_owned(),
            "favicon.ico".to_owned(),
            "image/x-icon",
        ),
    ];
    for (uri, path, content_type) in cases {
        let (response, body) = get(&uri).await;
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
        assert_eq!(
            header_value(&response, header::CONTENT_TYPE),
            content_type,
            "{uri}"
        );
        assert_eq!(body.as_ref(), on_disk(&path).as_slice(), "{uri}");
        assert!(response.headers().contains_key(header::ETAG), "{uri}");
    }
}

#[tokio::test]
async fn pdf_is_inline() {
    let (response, _) = get("/files/bp.pdf").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        header_value(&response, header::CONTENT_DISPOSITION),
        "inline"
    );
}

#[tokio::test]
async fn cache_control_depends_on_version() {
    let url = asset_url("css/main.css");
    assert!(url.contains("?v="));
    let (response, _) = get(&url).await;
    assert_eq!(header_value(&response, header::CACHE_CONTROL), IMMUTABLE);

    for uri in [
        "/assets/css/main.css?v=0000000000",
        "/assets/css/main.css",
        "/assets/css/main.css?v=",
    ] {
        let (response, _) = get(uri).await;
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
        assert_eq!(
            header_value(&response, header::CACHE_CONTROL),
            SHORT,
            "{uri}"
        );
    }

    let version = version_of("files/dp.pdf").unwrap();
    let (response, _) = get(&format!("/files/dp.pdf?v={version}")).await;
    assert_eq!(header_value(&response, header::CACHE_CONTROL), IMMUTABLE);
}

#[tokio::test]
async fn etag_and_if_none_match() {
    let (response, _) = get("/assets/css/main.css").await;
    let etag = header_value(&response, header::ETAG).to_owned();
    let version = version_of("css/main.css").unwrap();
    assert_eq!(etag.len(), 18);
    assert!(etag.starts_with(&format!("\"{version}")));

    let request = Request::get(asset_url("css/main.css"))
        .header(header::IF_NONE_MATCH, &etag)
        .body(Body::empty())
        .unwrap();
    let (response, body) = send(request).await;
    assert_eq!(response.status(), StatusCode::NOT_MODIFIED);
    assert!(body.is_empty());
    assert_eq!(header_value(&response, header::ETAG), etag);
    assert_eq!(header_value(&response, header::CACHE_CONTROL), IMMUTABLE);

    let request = Request::get("/assets/css/main.css")
        .header(header::IF_NONE_MATCH, "\"0000000000000000\"")
        .body(Body::empty())
        .unwrap();
    let (response, body) = send(request).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(body.as_ref(), on_disk("css/main.css").as_slice());
}

#[tokio::test]
async fn head_has_headers_without_body() {
    let request = Request::builder()
        .method(Method::HEAD)
        .uri("/assets/images/me.jpg")
        .body(Body::empty())
        .unwrap();
    let (response, body) = send(request).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(body.is_empty());
    assert_eq!(header_value(&response, header::CONTENT_TYPE), "image/jpeg");
    assert!(response.headers().contains_key(header::ETAG));
}

#[tokio::test]
async fn unsafe_and_unknown_paths_are_404() {
    for uri in [
        "/assets/../Cargo.toml",
        "/assets/%2e%2e/Cargo.toml",
        "/assets/%2E%2E/Cargo.toml",
        "/assets/css/..%2fmain.css",
        "/assets/css/../css/main.css",
        "/assets/./css/main.css",
        "/assets/css//main.css",
        "/assets//etc/passwd",
        "/assets/css%5cmain.css",
        "/assets/css/main.css%00",
        "/assets/%ff%fe",
        "/assets/",
        "/assets",
        "/assets/css",
        "/assets/css/",
        "/assets/nope.css",
        "/files/nope.pdf",
        "/files/..%2fcss%2fmain.css",
        "/files/%2e%2e",
        "/files/",
        // Double encoding: decoded once, `%2e` stays literal text, so these are just unknown names.
        "/assets/%252e%252e/Cargo.toml",
        "/assets/css/%252e%252e%252fmain.css",
        "/files/%252e%252e%252fCargo.toml",
        // Unicode look-alike dots (U+2024 one dot leader, U+FF0E fullwidth full stop, U+3002) and an overlong
        // UTF-8 dot (`%c0%ae`, invalid UTF-8 → path rejection → 404).
        "/assets/%e2%80%a4%e2%80%a4/Cargo.toml",
        "/assets/%ef%bc%8e%ef%bc%8e/Cargo.toml",
        "/assets/%e3%80%82%e3%80%82/Cargo.toml",
        "/assets/%c0%ae%c0%ae/Cargo.toml",
        "/files/%c0%ae%c0%ae%2fCargo.toml",
        // Backslash variants and absolute paths.
        "/assets/..%5cCargo.toml",
        "/assets/css%5c..%5c..%5cCargo.toml",
        "/files/..%5cCargo.toml",
        "/assets/%2fetc%2fpasswd",
        "/files/%2fetc%2fpasswd",
        "/assets/..%2f..%2fsrc%2fmain.rs",
        "/assets/css/..%2f..%2fCargo.toml",
    ] {
        let (response, body) = get(uri).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
        let body = String::from_utf8(body.to_vec()).unwrap();
        assert!(body.contains("<h1>404</h1>"), "{uri}: {body}");
    }
}

#[tokio::test]
async fn css_is_gzip_compressed_on_request() {
    let request = Request::get("/assets/css/main.css")
        .header(header::ACCEPT_ENCODING, "gzip")
        .body(Body::empty())
        .unwrap();
    let (response, body) = send(request).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(header_value(&response, header::CONTENT_ENCODING), "gzip");
    assert!(body.len() < on_disk("css/main.css").len());
    assert!(response.headers().contains_key(header::ETAG));

    let request = Request::get("/assets/css/main.css")
        .header(header::ACCEPT_ENCODING, "br")
        .body(Body::empty())
        .unwrap();
    let (response, _) = send(request).await;
    assert_eq!(header_value(&response, header::CONTENT_ENCODING), "br");
}

#[tokio::test]
async fn binary_assets_are_not_compressed() {
    let font = raleway_woff2();
    for uri in [
        format!("/assets/{font}"),
        "/assets/images/me.jpg".to_owned(),
        "/files/dp.pdf".to_owned(),
        "/favicon.ico".to_owned(),
    ] {
        let request = Request::get(&uri)
            .header(header::ACCEPT_ENCODING, "gzip, br")
            .body(Body::empty())
            .unwrap();
        let (response, _) = send(request).await;
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
        assert!(
            !response.headers().contains_key(header::CONTENT_ENCODING),
            "{uri}"
        );
    }
}

#[tokio::test]
async fn security_headers_on_asset_responses() {
    for uri in [
        "/assets/css/main.css",
        "/files/dp.pdf",
        "/favicon.ico",
        "/assets/nope.css",
    ] {
        let (response, _) = get(uri).await;
        for name in [
            "content-security-policy",
            "strict-transport-security",
            "x-content-type-options",
            "x-frame-options",
            "referrer-policy",
            "permissions-policy",
            "cross-origin-opener-policy",
            "cross-origin-resource-policy",
        ] {
            assert!(response.headers().contains_key(name), "{uri}: {name}");
        }
    }
}
