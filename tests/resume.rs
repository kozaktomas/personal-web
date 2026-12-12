//! Integration tests for the resumé page `/resume` (design §6, facts.md §Pages), rendered from `content/*.toml`.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::collections::HashSet;

use axum::Router;
use axum::http::{StatusCode, header};
use common::{
    assert_no_inline_code, assert_same_outline, asset_links, get, get_text, selector, state_at,
    test_state, texts,
};
use kozak_in::build_app;
use scraper::Html as Document;

const NOW: &str = "2026-12-10T12:00:00Z";

fn app() -> Router {
    build_app(state_at(NOW))
}

async fn resume() -> String {
    let (response, body) = get_text(app(), "/resume").await;
    assert_eq!(response.status(), StatusCode::OK);
    body
}

/// The `.inside-sec` section whose `h5.tittle` heading is `heading`.
fn section<'a>(document: &'a Document, heading: &str) -> scraper::ElementRef<'a> {
    document
        .select(&selector(".inside-sec"))
        .find(|sec| {
            sec.select(&selector(":scope > h5.tittle"))
                .next()
                .is_some_and(|h| h.text().collect::<String>() == heading)
        })
        .unwrap_or_else(|| panic!("no section {heading:?}"))
}

#[tokio::test]
async fn resume_renders_with_title_and_texts() {
    let (response, body) = get_text(app(), "/resume").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    assert!(
        body.contains("<title>Resumé | Tomas Kozak</title>"),
        "{body}"
    );
    for needle in [
        "ShipMonk",
        "Kiwi.com",
        "Dixons Carphone plc",
        "Monitoring",
        "Kubernetes",
        "Seznam.cz",
        "fulfillment",
        "Showmax",
        "Bloomreach",
        "Download Thesis (czech)",
    ] {
        assert!(body.contains(needle), "missing {needle:?}");
    }
    let document = Document::parse_document(&body);
    assert_eq!(texts(&document, "nav li.active"), ["RESUMÉ"]);
}

#[tokio::test]
async fn resume_has_all_entries() {
    let body = resume().await;
    let document = Document::parse_document(&body);
    let exp = selector(".exp");
    for (heading, count) in [
        ("Professional Experience", 8),
        ("Academic Background", 3),
        ("Projects", 1),
    ] {
        assert_eq!(
            section(&document, heading).select(&exp).count(),
            count,
            "{heading}"
        );
    }
    assert_eq!(
        document
            .select(&selector("#accordion .panel > .row"))
            .count(),
        21
    );
    assert_eq!(
        document.select(&selector("img.skill-gif")).count(),
        21,
        "one GIF per skill"
    );
    for img in document.select(&selector("img.skill-gif")) {
        assert_eq!(img.value().attr("loading"), Some("lazy"));
    }
    assert_eq!(
        document
            .select(&selector("#accordion > .ethical:not(.margin-top-30) > a"))
            .count(),
        13
    );
    assert_eq!(
        document
            .select(&selector("#accordion > .ethical.margin-top-30 > a"))
            .count(),
        10
    );
    assert_eq!(
        texts(&document, ".ethical h6"),
        ["Other technologies / techniques / buzzwords", "Less used"]
    );
}

#[tokio::test]
async fn thesis_links_serve_the_pdfs() {
    let body = resume().await;
    let document = Document::parse_document(&body);
    let thesis: Vec<_> = section(&document, "Academic Background")
        .select(&selector("a[href]"))
        .map(|a| a.value().attr("href").unwrap().to_owned())
        .collect();
    assert_eq!(thesis, ["/files/dp.pdf", "/files/bp.pdf"]);
    for href in thesis {
        let (response, pdf) = get(app(), &href).await;
        assert_eq!(response.status(), StatusCode::OK, "{href}");
        assert_eq!(
            response.headers()[header::CONTENT_TYPE],
            "application/pdf",
            "{href}"
        );
        assert!(pdf.starts_with(b"%PDF"), "{href}");
    }
}

#[tokio::test]
async fn every_skill_link_targets_an_existing_panel() {
    let body = resume().await;
    let document = Document::parse_document(&body);
    let ids: HashSet<&str> = document
        .select(&selector("[id]"))
        .map(|el| el.value().attr("id").unwrap())
        .collect();
    let links: Vec<_> = document
        .select(&selector("a[data-toggle=collapse]"))
        .map(|a| a.value().attr("href").unwrap())
        .collect();
    assert_eq!(links.len(), 21);
    for href in links {
        let id = href.strip_prefix('#').unwrap();
        assert!(!id.is_empty() && ids.contains(id), "{href} has no target");
        let panel = document
            .select(&selector(&format!("#{id}")))
            .next()
            .unwrap();
        assert_eq!(panel.value().attr("class"), Some("panel-collapse collapse"));
    }
    assert!(body.contains(r##"href="#ci-cd""##));
    assert!(body.contains(r#"id="ai-and-llms""#));
}

#[tokio::test]
async fn resume_outline_matches_production() {
    let body = resume().await;
    assert_same_outline(
        &body,
        "resume.html",
        "#content",
        &["#content .row > .col-md-12"],
    );
}

#[tokio::test]
async fn resume_content_matches_production_byte_for_byte() {
    // The page column equals production's once asset URLs are normalized and the one intended change (lazy
    // loading of the skill GIFs) is undone.
    let column = |html: &str| {
        let start = html.find(r#"<div class="col-md-8">"#).unwrap();
        let end = html.find(r#"<div class="col-md-4"#).unwrap();
        let normalized = html[start..end]
            .replace(
                "https://static.kozak.in/static/kozak-in/public/",
                "/assets/",
            )
            .replace(r#" loading="lazy""#, "");
        let mut parts = normalized.split("?v=");
        let mut out = parts.next().unwrap().to_owned();
        for part in parts {
            out.push_str(&part[10..]);
        }
        out
    };
    let body = resume().await;
    assert_eq!(
        column(&body),
        column(&common::reference_html("resume.html"))
    );
}

#[tokio::test]
async fn resume_asset_links_resolve() {
    let body = resume().await;
    let links = asset_links(&body);
    // 7 stylesheets, 3 favicons, the photo, 8 job logos, 1 project logo, 1 local GIF.
    assert!(links.len() >= 21, "{links:?}");
    assert!(links.iter().any(|l| l.starts_with("/assets/img/go.gif?v=")));
    for link in links {
        let (response, _) = get(build_app(test_state()), &link).await;
        assert_eq!(response.status(), StatusCode::OK, "{link}");
    }
}

#[tokio::test]
async fn resume_contains_no_inline_code() {
    assert_no_inline_code(&resume().await);
}

#[tokio::test]
async fn resume_trailing_slash_redirects() {
    let (response, _) = get(app(), "/resume/").await;
    assert_eq!(response.status(), StatusCode::MOVED_PERMANENTLY);
    assert_eq!(response.headers()[header::LOCATION], "/resume");
}
