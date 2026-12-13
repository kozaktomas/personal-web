//! Integration tests for the embedded frontend bundle (design §9, §10): `/assets/js/app.js` and the module script
//! tag in the layout.
//!
//! The bundle exists only after `make frontend` (`make check` always builds it first). Without it these tests print
//! why they are skipped and pass, so a bare `cargo test` on a fresh checkout still works.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::path::PathBuf;

use axum::Router;
use axum::http::{StatusCode, header};
use common::{get, get_text, selector, test_state};
use kozak_in::assets::version_of;
use kozak_in::build_app;
use scraper::Html as Document;

const IMMUTABLE: &str = "public, max-age=31536000, immutable";

fn app() -> Router {
    build_app(test_state())
}

fn bundle_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frontend/dist/app.js")
}

/// The bundle on disk, or `None` (with a message) when it has not been built.
fn bundle() -> Option<Vec<u8>> {
    let bundle = std::fs::read(bundle_path()).ok();
    if bundle.is_none() {
        eprintln!(
            "skipped: {} is missing, run `make frontend` (make check does)",
            bundle_path().display()
        );
    }
    bundle
}

/// The `src` of every `<script>` in `html`.
fn script_srcs(html: &str) -> Vec<(String, String)> {
    Document::parse_document(html)
        .select(&selector("script"))
        .map(|script| {
            let value = script.value();
            (
                value.attr("type").unwrap_or_default().to_owned(),
                value.attr("src").unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[tokio::test]
async fn bundle_is_served_as_javascript() {
    let Some(on_disk) = bundle() else { return };
    let version = version_of("js/app.js").expect("bundle is not embedded");

    let (response, body) = get(app(), &format!("/assets/js/app.js?v={version}")).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "application/javascript; charset=utf-8"
    );
    assert_eq!(response.headers()[header::CACHE_CONTROL], IMMUTABLE);
    assert!(response.headers().contains_key(header::ETAG));
    assert_eq!(body.as_ref(), on_disk.as_slice());

    let (response, _) = get(app(), "/assets/js/app.js").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "public, max-age=3600"
    );
}

#[tokio::test]
async fn placeholder_is_not_served() {
    let (response, _) = get(app(), "/assets/js/.gitkeep").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn pages_load_the_bundle_as_a_versioned_module() {
    let Some(_) = bundle() else { return };
    let version = version_of("js/app.js").unwrap();
    let expected = vec![(
        "module".to_owned(),
        format!("/assets/js/app.js?v={version}"),
    )];
    for uri in ["/resume", "/", "/contact", "/talks", "/my-setup"] {
        let (_, html) = get_text(app(), uri).await;
        assert_eq!(script_srcs(&html), expected, "{uri}");
        // At the end of <body>, after the footer.
        let tag = html.find("<script type=\"module\"").unwrap();
        assert!(
            html[tag..].trim_end().ends_with("</body>\n</html>"),
            "{uri}"
        );
    }
}

#[tokio::test]
async fn error_page_loads_no_script() {
    // templates/error.html has no navigation and no widgets.
    let (response, html) = get_text(app(), "/nope").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert!(script_srcs(&html).is_empty());
}

#[tokio::test]
async fn pages_have_no_script_tag_without_the_bundle() {
    if version_of("js/app.js").is_some() {
        eprintln!("skipped: the bundle is embedded");
        return;
    }
    let (_, html) = get_text(app(), "/resume").await;
    assert!(script_srcs(&html).is_empty());
}
