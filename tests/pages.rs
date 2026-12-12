//! Integration tests for the HTML pages, error pages, redirects, sitemap and robots (design §6, §6.1, §8.1).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::Html;
use axum::routing::get;
use common::{
    assert_no_inline_code, assert_same_outline, asset_links, config_with, get_text, selector, send,
    state_at, test_state, texts,
};
use kozak_in::content::Content;
use kozak_in::error::{AppError, INTERNAL_ERROR_MESSAGE};
use kozak_in::{AppState, apply_layers, build_app, routes};
use scraper::Html as Document;

const HTML: &str = "text/html; charset=utf-8";
const NOW: &str = "2026-12-10T12:00:00Z";

fn app() -> Router {
    build_app(state_at(NOW))
}

/// The production router plus a route that fails with `AppError::Internal`, wrapped in the production layers.
fn app_with_failing_route() -> Router {
    let router = routes::router(state_at(NOW)).route(
        "/boom",
        get(|| async { Err::<Html<String>, _>(AppError::Internal("secret db detail".to_owned())) }),
    );
    apply_layers(router)
}

async fn page(uri: &str) -> (StatusCode, String) {
    let (response, body) = get_text(app(), uri).await;
    (response.status(), body)
}

#[tokio::test]
async fn home_renders_with_layout() {
    let (response, body) = get_text(app(), "/").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], HTML);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-cache");
    assert!(
        body.contains("<title>About me | Tomas Kozak</title>"),
        "{body}"
    );
    for needle in [
        "Professional Details",
        "Tomáš Kozák",
        "Years",
        "About Me",
        "Computers Are My Thing",
        "09645870",
    ] {
        assert!(body.contains(needle), "missing {needle:?}");
    }

    let document = Document::parse_document(&body);
    assert_eq!(
        texts(&document, "nav ul.main-nav > li"),
        ["ABOUT ME", "RESUMÉ", "CONTACT", "MY SETUP", "TALKS"]
    );
    let hrefs: Vec<_> = document
        .select(&selector("nav ul.main-nav > li > a"))
        .map(|a| a.value().attr("href").unwrap().to_owned())
        .collect();
    assert_eq!(hrefs, ["/", "/resume", "/contact", "/my-setup", "/talks"]);
    assert_eq!(texts(&document, "nav li.active"), ["ABOUT ME"]);

    let sidebar = texts(&document, ".side-bar .personal-info li");
    assert!(sidebar.contains(&"Age 35".to_owned()), "{sidebar:?}");
    assert!(
        sidebar.contains(&"Experience 17 Years".to_owned()),
        "{sidebar:?}"
    );
    let about = texts(&document, ".about-me .personal-info li");
    assert!(about.contains(&"Age 35".to_owned()), "{about:?}");
    assert!(
        about.contains(&"Experience 17 Years".to_owned()),
        "{about:?}"
    );
    assert_eq!(
        texts(&document, "footer .rights p"),
        ["© 2026 Tomas Kozak. Source code"]
    );

    let resume_link: Vec<_> = document
        .select(&selector(".about-me a[href=\"/resume\"]"))
        .map(|a| a.text().collect::<String>())
        .collect();
    assert_eq!(resume_link, ["Check my resumé."]);
}

#[tokio::test]
async fn age_and_year_follow_the_clock() {
    let (_, body) = get_text(build_app(state_at("2031-05-01T08:00:00Z")), "/").await;
    let document = Document::parse_document(&body);
    let sidebar = texts(&document, ".side-bar .personal-info li");
    assert!(sidebar.contains(&"Age 40".to_owned()), "{sidebar:?}");
    assert!(
        sidebar.contains(&"Experience 22 Years".to_owned()),
        "{sidebar:?}"
    );
    assert_eq!(
        texts(&document, "footer .rights p"),
        ["© 2031 Tomas Kozak. Source code"]
    );
}

#[tokio::test]
async fn home_outline_matches_production() {
    let (_, body) = page("/").await;
    // The live banner and flash message wrappers are the only `.col-md-12` children of the row.
    assert_same_outline(
        &body,
        "home.html",
        "#content",
        &["#content .row > .col-md-12"],
    );
}

#[tokio::test]
async fn my_setup_outline_matches_production() {
    let (_, body) = page("/my-setup").await;
    assert_same_outline(
        &body,
        "my-setup.html",
        "#content",
        &["#content .row > .col-md-12"],
    );
}

#[tokio::test]
async fn home_body_matches_production_byte_for_byte() {
    // The rendered <body> equals production's once asset URLs are normalized and the dropped vendor scripts are
    // removed (Latte `|strip` is ported 1:1, so even the whitespace matches).
    let normalize = |html: &str| {
        let body = &html[html.find("<body>").unwrap()..];
        let mut out = String::new();
        let mut rest = body.replace(
            "https://static.kozak.in/static/kozak-in/public/",
            "/assets/",
        );
        while let Some(start) = rest.find("<script") {
            let end = rest[start..].find("</script>").unwrap() + start + "</script>".len();
            out.push_str(&rest[..start]);
            rest = rest[end..].trim_start_matches(' ').to_owned();
        }
        out.push_str(&rest);
        let mut cleaned = String::new();
        let mut parts = out.split("?v=");
        cleaned.push_str(parts.next().unwrap());
        for part in parts {
            cleaned.push_str(&part[10..]);
        }
        cleaned
    };
    for (uri, reference) in [("/", "home.html"), ("/my-setup", "my-setup.html")] {
        let (_, body) = page(uri).await;
        assert_eq!(
            normalize(&body),
            normalize(&common::reference_html(reference)),
            "{uri}"
        );
    }
}

#[tokio::test]
async fn my_setup_renders() {
    let (response, body) = get_text(app(), "/my-setup").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], HTML);
    assert!(body.contains("<title>My setup | Tomas Kozak</title>"));
    let document = Document::parse_document(&body);
    assert_eq!(
        texts(&document, "#content .col-md-8 h5.tittle"),
        ["My setup"]
    );
    assert_eq!(texts(&document, "nav li.active"), ["MY SETUP"]);
}

#[tokio::test]
async fn pages_answer_head() {
    for uri in ["/", "/resume", "/contact", "/my-setup", "/talks"] {
        let request = Request::builder()
            .method(Method::HEAD)
            .uri(uri)
            .body(Body::empty())
            .unwrap();
        let (response, body) = send(app(), request).await;
        assert_eq!(response.status(), StatusCode::OK, "{uri}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], HTML);
        assert!(body.is_empty());
    }
}

#[tokio::test]
async fn speeches_redirects_to_talks() {
    let (response, _) = get_text(app(), "/speeches").await;
    assert_eq!(response.status(), StatusCode::MOVED_PERMANENTLY);
    assert_eq!(response.headers()[header::LOCATION], "/talks");
}

#[tokio::test]
async fn trailing_slash_redirects_to_the_path_without_it() {
    for (uri, location) in [
        ("/my-setup/", "/my-setup"),
        ("/resume/", "/resume"),
        ("/contact/", "/contact"),
        ("/talks/", "/talks"),
        ("/speeches/", "/speeches"),
    ] {
        let (response, _) = get_text(app(), uri).await;
        assert_eq!(response.status(), StatusCode::MOVED_PERMANENTLY, "{uri}");
        assert_eq!(response.headers()[header::LOCATION], location, "{uri}");
    }
}

#[tokio::test]
async fn unknown_path_shows_the_404_page() {
    let (response, body) = get_text(app(), "/nope").await;
    assert_eq!(response.status(), StatusCode::NOT_FOUND);
    assert_eq!(response.headers()[header::CONTENT_TYPE], HTML);
    let document = Document::parse_document(&body);
    assert_eq!(texts(&document, "title"), ["Error page | Tomas Kozak"]);
    assert_eq!(texts(&document, "h1"), ["404"]);
    assert_eq!(texts(&document, "h2"), ["This page has been stolen!"]);
    let links: Vec<_> = document
        .select(&selector("a"))
        .map(|a| {
            (
                a.value().attr("href").unwrap().to_owned(),
                a.text().collect::<String>(),
            )
        })
        .collect();
    assert_eq!(links, [("/".to_owned(), "Go To Homepage".to_owned())]);
    assert_same_outline(&body, "not-found.html", "body", &[]);
}

#[tokio::test]
async fn unknown_api_path_returns_json_404() {
    for uri in ["/api", "/api/v1/nope", "/api/live"] {
        let (response, body) = get_text(app(), uri).await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
        assert_eq!(body, r#"{"status":"error","message":"Not found"}"#);
    }
    // Only the /api prefix as a whole segment.
    let (response, _) = get_text(app(), "/apiary").await;
    assert_eq!(response.headers()[header::CONTENT_TYPE], HTML);
}

#[tokio::test]
async fn internal_error_shows_the_500_page_without_details() {
    let (response, body) = get_text(app_with_failing_route(), "/boom").await;
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(response.headers()[header::CONTENT_TYPE], HTML);
    assert!(response.headers().contains_key("x-request-id"));
    let document = Document::parse_document(&body);
    assert_eq!(texts(&document, "h1"), ["500"]);
    assert_eq!(texts(&document, "h2"), [INTERNAL_ERROR_MESSAGE]);
    assert!(!body.contains("secret db detail"));
}

#[tokio::test]
async fn sitemap_lists_the_pages() {
    let state = AppState::new(
        config_with(&[("PUBLIC_BASE_URL", "https://kozak.in")]),
        Content::load().unwrap(),
    );
    let (response, body) = get_text(build_app(state), "/sitemap.xml").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/xml");
    assert!(body.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">"));
    let locs: Vec<_> = body
        .split("<loc>")
        .skip(1)
        .map(|part| part.split("</loc>").next().unwrap())
        .collect();
    assert_eq!(
        locs,
        [
            "https://kozak.in",
            "https://kozak.in/resume",
            "https://kozak.in/contact",
            "https://kozak.in/my-setup",
            "https://kozak.in/talks"
        ]
    );
    assert_eq!(body.matches("<url>").count(), 5);
}

#[tokio::test]
async fn robots_txt_is_exact() {
    let state = AppState::new(
        config_with(&[("PUBLIC_BASE_URL", "https://kozak.in")]),
        Content::load().unwrap(),
    );
    let (response, body) = get_text(build_app(state), "/robots.txt").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/plain; charset=utf-8"
    );
    assert_eq!(
        body,
        "User-agent: *\nAllow: /\nSitemap: https://kozak.in/sitemap.xml\n"
    );
}

#[tokio::test]
async fn every_asset_link_resolves() {
    let mut checked = 0;
    for uri in ["/", "/resume", "/contact", "/my-setup", "/talks", "/nope"] {
        let (_, body) = page(uri).await;
        let links = asset_links(&body);
        assert!(!links.is_empty(), "{uri} has no asset links");
        for link in links {
            let (response, _) = common::get(build_app(test_state()), &link).await;
            assert_eq!(response.status(), StatusCode::OK, "{link} on {uri}");
            assert_eq!(
                response.headers()[header::CACHE_CONTROL],
                "public, max-age=31536000, immutable",
                "{link} is not versioned with the current hash"
            );
            checked += 1;
        }
    }
    // 8 stylesheets + 3 favicons + photo on each page, 4 on the error page.
    assert!(checked >= 20, "checked only {checked}");
}

#[tokio::test]
async fn pages_contain_no_inline_code() {
    for uri in ["/", "/resume", "/contact", "/my-setup", "/talks", "/nope"] {
        let (_, body) = page(uri).await;
        assert_no_inline_code(&body);
    }
}

#[test]
fn no_inline_code_helper_detects_violations() {
    let bad = [
        "<script>alert(1)</script>",
        "<p style=\"color:red\">x</p>",
        "<img src=\"/a.png\" onerror=\"x()\">",
        "<a href=\"javascript:alert(1)\">x</a>",
        "<a href=\" JavaScript:alert(1)\">x</a>",
    ];
    for html in bad {
        let result = std::panic::catch_unwind(|| assert_no_inline_code(html));
        assert!(result.is_err(), "not detected: {html}");
    }
    assert_no_inline_code(
        "<script type=\"module\" src=\"/assets/js/app.js\"></script><a href=\"/x\" data-on=\"1\">x</a>",
    );
}

#[test]
fn outline_helper_skips_and_reports_classes() {
    let html = "<div id=\"r\"><p class=\"a b\"><span></span></p><div class=\"skip\"><i></i></div><br></div>";
    assert_eq!(
        common::element_outline(html, "#r", &[".skip"]),
        ["p.a.b", "span", "br"]
    );
}
