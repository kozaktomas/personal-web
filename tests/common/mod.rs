//! Helpers shared by the integration tests (`mod common;` in a test crate).
//!
//! Not every test crate uses every helper, hence the `dead_code` allowance.

#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{Request, Response};
use http_body_util::BodyExt;
use kozak_in::AppState;
use kozak_in::clock::FixedClock;
use kozak_in::config::Config;
use kozak_in::content::Content;
use scraper::{ElementRef, Html, Selector};
use tower::ServiceExt;

/// Test configuration (production mode, fake secrets) plus `extra` overrides.
pub fn config_with(extra: &[(&str, &str)]) -> Config {
    let mut vars = HashMap::from([
        (
            "CAPTCHA_SECRET".to_owned(),
            "test-secret-0123456789abcdefghijklmnop".to_owned(),
        ),
        (
            "DISCORD_WEBHOOK_URL".to_owned(),
            "https://discord.invalid/api/webhooks/1/test-token".to_owned(),
        ),
    ]);
    for (key, value) in extra {
        vars.insert((*key).to_owned(), (*value).to_owned());
    }
    Config::from_map(&vars).unwrap()
}

/// Test state with the system clock.
pub fn test_state() -> AppState {
    AppState::new(config_with(&[]), Content::load().unwrap())
}

/// Test state frozen at `now` (RFC 3339, e.g. `2026-12-10T12:00:00Z`).
pub fn state_at(now: &str) -> AppState {
    test_state().with_clock(Arc::new(FixedClock::new(now.parse().unwrap())))
}

/// Sends `request` and returns the response head (empty body) and the collected body.
pub async fn send(app: Router, request: Request<Body>) -> (Response<Body>, Bytes) {
    let response = app.oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.unwrap().to_bytes();
    (Response::from_parts(parts, Body::empty()), bytes)
}

/// `GET uri`.
pub async fn get(app: Router, uri: &str) -> (Response<Body>, Bytes) {
    send(app, Request::get(uri).body(Body::empty()).unwrap()).await
}

/// `GET uri` with the body as a string.
pub async fn get_text(app: Router, uri: &str) -> (Response<Body>, String) {
    let (response, body) = get(app, uri).await;
    (response, String::from_utf8(body.to_vec()).unwrap())
}

/// Asset base URL in the reference HTML: the original site served its assets from a separate host.
pub const REFERENCE_ASSET_BASE: &str = "https://static.kozak.in/static/kozak-in/public/";

/// A file of `docs/rewrite/reference/` (production HTML of the original site).
pub fn reference_html(name: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("docs/rewrite/reference")
            .join(name),
    )
    .unwrap()
}

/// Parses a CSS selector (panics on a typo).
pub fn selector(css: &str) -> Selector {
    Selector::parse(css).unwrap()
}

/// Trimmed, whitespace-collapsed text of every element matching `css`.
pub fn texts(html: &Html, css: &str) -> Vec<String> {
    html.select(&selector(css))
        .map(|element| {
            element
                .text()
                .collect::<String>()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

/// Fails on inline code (design §8.1): a `<script>` without `src`, any `style` attribute, any `on[a-z]+`
/// attribute and any attribute value starting with `javascript:`.
#[track_caller]
pub fn assert_no_inline_code(html: &str) {
    let document = Html::parse_document(html);
    for element in document
        .root_element()
        .descendants()
        .filter_map(ElementRef::wrap)
    {
        let el = element.value();
        assert!(
            !(el.name() == "script" && el.attr("src").is_none()),
            "inline <script> without src: {}",
            element.html()
        );
        for (name, value) in el.attrs() {
            assert_ne!(name, "style", "style attribute on <{}>", el.name());
            let is_handler = name.len() > 2
                && name.starts_with("on")
                && name[2..].bytes().all(|b| b.is_ascii_lowercase());
            assert!(
                !is_handler,
                "event handler attribute {name} on <{}>",
                el.name()
            );
            assert!(
                !value
                    .trim_start()
                    .to_ascii_lowercase()
                    .starts_with("javascript:"),
                "javascript: URL in {name} on <{}>",
                el.name()
            );
        }
    }
}

/// The element outline of the subtree under the first element matching `root`: one entry per descendant element
/// in document order, `tag.class1.class2` (classes in source order). Subtrees whose root matches any of `skip`
/// are left out (e.g. the live banner and the flash message wrappers).
///
/// Used to compare a rendered page with its production reference without depending on text, attributes or
/// whitespace.
pub fn element_outline(html: &str, root: &str, skip: &[&str]) -> Vec<String> {
    let document = Html::parse_document(html);
    let skip: Vec<Selector> = skip.iter().map(|css| selector(css)).collect();
    let root = document
        .select(&selector(root))
        .next()
        .unwrap_or_else(|| panic!("no element matches {root}"));
    let mut out = Vec::new();
    outline_children(root, &skip, &mut out);
    out
}

fn outline_children(element: ElementRef<'_>, skip: &[Selector], out: &mut Vec<String>) {
    for child in element.children().filter_map(ElementRef::wrap) {
        if skip.iter().any(|s| s.matches(&child)) {
            continue;
        }
        let mut entry = child.value().name().to_owned();
        for class in child.value().attr("class").unwrap_or("").split_whitespace() {
            entry.push('.');
            entry.push_str(class);
        }
        out.push(entry);
        outline_children(child, skip, out);
    }
}

/// Asserts that the outline of `root` in `rendered` equals the one in the reference file `reference`.
#[track_caller]
pub fn assert_same_outline(rendered: &str, reference: &str, root: &str, skip: &[&str]) {
    let expected = element_outline(&reference_html(reference), root, skip);
    let actual = element_outline(rendered, root, skip);
    assert!(!expected.is_empty(), "empty reference outline for {root}");
    if actual != expected {
        let first = actual
            .iter()
            .zip(&expected)
            .position(|(a, e)| a != e)
            .unwrap_or_else(|| actual.len().min(expected.len()));
        panic!(
            "outline of {root} differs from {reference} at element {first}: rendered {:?}, reference {:?} \
             (lengths {} vs {})",
            actual.get(first),
            expected.get(first),
            actual.len(),
            expected.len()
        );
    }
}

/// Every `href`/`src` value starting with `/assets/` in `html`.
pub fn asset_links(html: &str) -> Vec<String> {
    let document = Html::parse_document(html);
    document
        .root_element()
        .descendants()
        .filter_map(ElementRef::wrap)
        .flat_map(|element| {
            ["href", "src"]
                .into_iter()
                .filter_map(move |attr| element.value().attr(attr))
        })
        .filter(|value| value.starts_with("/assets/"))
        .map(str::to_owned)
        .collect()
}
