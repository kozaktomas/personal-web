//! Integration tests for the contact page (`GET /contact`, `POST /contact`): form markup, server-side MathML
//! integral, signed captcha token, honeypot and caching.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use common::{assert_no_inline_code, assert_same_outline, get_text, selector, send, test_state};
use jiff::SignedDuration;
use kozak_in::clock::FixedClock;
use kozak_in::domain::captcha::{Challenge, is_known};
use kozak_in::{AppState, build_app};
use scraper::Html as Document;

const NOW: &str = "2026-12-10T12:00:00Z";

/// A test state on a fixed clock, plus the clock to move it.
fn state_and_clock() -> (AppState, Arc<FixedClock>) {
    let clock = Arc::new(FixedClock::new(NOW.parse().unwrap()));
    (test_state().with_clock(clock.clone()), clock)
}

async fn contact(state: &AppState) -> (axum::http::Response<Body>, String) {
    get_text(build_app(state.clone()), "/contact").await
}

fn attr(document: &Document, css: &str, name: &str) -> String {
    document
        .select(&selector(css))
        .next()
        .unwrap_or_else(|| panic!("no element matches {css}"))
        .value()
        .attr(name)
        .unwrap_or_else(|| panic!("{css} has no {name}"))
        .to_owned()
}

/// The challenge in the data attributes of `p.integral`.
fn shown_challenge(document: &Document) -> Challenge {
    let num = |name: &str| attr(document, "p.integral", name).parse::<u16>().unwrap();
    Challenge {
        d3: num("data-d3"),
        d0: num("data-d0"),
        lower: num("data-lower"),
        upper: num("data-upper"),
    }
}

fn token(document: &Document) -> String {
    attr(document, "input[type=hidden][name=captcha_token]", "value")
}

#[tokio::test]
async fn renders_title_texts_and_active_nav() {
    let (state, _) = state_and_clock();
    let (response, body) = contact(&state).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()[header::CONTENT_TYPE],
        "text/html; charset=utf-8"
    );
    assert!(body.contains("<title>Contact me | Tomas Kozak</title>"));
    for needle in [
        "SAY HELLO",
        "Your message",
        "wxfffqt",
        "Pehapkari",
        "+420 730996957",
        "SEND MESSAGE",
        "Result of definite integral",
    ] {
        assert!(body.contains(needle), "missing {needle:?}");
    }
    let document = Document::parse_document(&body);
    assert_eq!(common::texts(&document, "nav li.active"), ["CONTACT"]);
}

#[tokio::test]
async fn form_fields_have_ids_types_and_limits() {
    let (state, _) = state_and_clock();
    let (_, body) = contact(&state).await;
    let document = Document::parse_document(&body);

    let form = "form#contact_form_main.contact-form";
    assert_eq!(attr(&document, form, "method"), "post");
    assert_eq!(attr(&document, form, "action"), "/contact");
    attr(&document, form, "novalidate");

    for id in ["name", "email", "content", "captcha", "button"] {
        let css = format!("{form} #contact_form_main_{id}");
        assert!(
            document.select(&selector(&css)).next().is_some(),
            "missing {css}"
        );
    }
    let field = |id: &str, name: &str| attr(&document, &format!("#contact_form_main_{id}"), name);
    assert_eq!(field("name", "type"), "text");
    assert_eq!(field("name", "maxlength"), "200");
    assert_eq!(field("name", "placeholder"), "Name");
    assert_eq!(field("email", "type"), "text");
    assert_eq!(field("email", "maxlength"), "200");
    assert_eq!(field("email", "placeholder"), "E-mail");
    assert_eq!(field("content", "maxlength"), "2000");
    assert_eq!(field("content", "placeholder"), "Your message");
    assert_eq!(field("captcha", "type"), "number");
    assert_eq!(field("captcha", "min"), "0");
    assert_eq!(field("captcha", "max"), "999999");
    assert_eq!(field("button", "type"), "submit");
    assert_eq!(field("button", "value"), "SEND MESSAGE");
    assert_eq!(field("button", "class"), "contact-form-button");
    assert!(
        document
            .select(&selector("textarea#contact_form_main_content"))
            .next()
            .is_some()
    );

    // The client-side message box is the form's first child.
    let first = document
        .select(&selector(form))
        .next()
        .unwrap()
        .children()
        .find_map(scraper::ElementRef::wrap)
        .unwrap();
    assert_eq!(first.value().id(), Some("contact_form_messages"));
    assert_eq!(first.value().attr("role"), Some("alert"));
    assert_eq!(first.value().attr("aria-live"), Some("polite"));
    assert!(first.inner_html().is_empty());

    assert!(body.contains(
        "<noscript><p class=\"alert alert-danger\">The contact form needs JavaScript. You can also write me an \
         e-mail — see Professional Details.</p></noscript>"
    ));
}

#[tokio::test]
async fn integral_is_mathml_with_a_verifiable_token() {
    let (state, clock) = state_and_clock();
    let (_, body) = contact(&state).await;
    let document = Document::parse_document(&body);

    let challenge = shown_challenge(&document);
    assert!(is_known(&challenge), "{challenge:?}");

    // The integral is the first <p> of its <li>, server-side MathML, no MathJax.
    let li_first_p = document
        .select(&selector("#contact_form_main li"))
        .find(|li| {
            li.select(&selector("#contact_form_main_captcha"))
                .next()
                .is_some()
        })
        .unwrap()
        .select(&selector("p"))
        .next()
        .unwrap();
    assert_eq!(li_first_p.value().attr("class"), Some("integral"));
    let expected = format!(
        "<math display=\"block\"><mrow><msubsup><mo>∫</mo><mn>{lower}</mn><mn>{upper}</mn></msubsup><mo>(</mo>\
         <mn>{d3}</mn><msup><mi>x</mi><mn>3</mn></msup><mo>+</mo><mn>{d0}</mn><mo>)</mo>\
         <mspace width=\"0.3em\"></mspace><mi>d</mi><mi>x</mi></mrow></math>",
        lower = challenge.lower,
        upper = challenge.upper,
        d3 = challenge.d3,
        d0 = challenge.d0,
    );
    assert!(body.contains(&expected), "{body}");
    assert!(!body.contains("MathJax"));
    assert!(!body.contains("\\int"));

    // The token verifies once it is old enough (≥ 3 s) and carries the shown challenge.
    clock.advance(SignedDuration::from_secs(10));
    assert_eq!(state.captcha.verify(&token(&document)), Ok(challenge));
}

#[tokio::test]
async fn every_request_gets_a_new_token_and_no_store() {
    let (state, _) = state_and_clock();
    let (first, first_body) = contact(&state).await;
    let (second, second_body) = contact(&state).await;
    for response in [&first, &second] {
        assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    }
    let first_token = token(&Document::parse_document(&first_body));
    let second_token = token(&Document::parse_document(&second_body));
    assert!(first_token.starts_with("v1."));
    assert_ne!(first_token, second_token);
}

#[tokio::test]
async fn honeypot_and_success_placeholder_exist_without_inline_code() {
    let (state, _) = state_and_clock();
    let (_, body) = contact(&state).await;
    assert_no_inline_code(&body);
    let document = Document::parse_document(&body);

    let wrapper = "#contact_form_main div.hp-field[aria-hidden=true]";
    let input = format!("{wrapper} label input[type=text][name=website]");
    assert_eq!(attr(&document, &input, "tabindex"), "-1");
    assert_eq!(attr(&document, &input, "autocomplete"), "off");
    assert!(common::texts(&document, &format!("{wrapper} label"))[0].starts_with("Website"));

    // The rule that hides it lives in the stylesheet loaded after responsive.css.
    let sheets: Vec<_> = document
        .select(&selector("link[rel=stylesheet]"))
        .map(|link| link.value().attr("href").unwrap().to_owned())
        .collect();
    let responsive = sheets
        .iter()
        .position(|href| href.starts_with("/assets/css/responsive.css?"))
        .unwrap();
    assert!(
        sheets[responsive + 1].starts_with("/assets/css/rewrite.css?v="),
        "{sheets:?}"
    );
    let css = kozak_in::assets::Assets::get("css/rewrite.css").unwrap();
    let css = std::str::from_utf8(&css.data).unwrap();
    assert!(css.contains(".hp-field {"), "{css}");

    // The success placeholder sits first in the layout row, above the page content, hidden and empty.
    let placeholder = document
        .select(&selector("#content .row > #contact_success[hidden]"))
        .next()
        .unwrap();
    assert!(placeholder.inner_html().is_empty());
    let row_first = document
        .select(&selector("#content .container > .row"))
        .next()
        .unwrap()
        .children()
        .find_map(scraper::ElementRef::wrap)
        .unwrap();
    assert_eq!(row_first.value().id(), Some("contact_success"));
}

#[tokio::test]
async fn success_placeholder_is_only_on_the_contact_page() {
    for uri in ["/", "/resume", "/my-setup", "/talks"] {
        let (_, body) = get_text(build_app(test_state()), uri).await;
        assert!(!body.contains("contact_success"), "{uri}");
    }
}

#[tokio::test]
async fn outline_matches_production() {
    let (state, _) = state_and_clock();
    let (_, body) = contact(&state).await;
    assert_same_outline(
        &body,
        "contact.html",
        "#content",
        &[
            // The integral (MathJax source in production, MathML here).
            "#contact_form_main li > p",
            ".hp-field",
            "#contact_form_messages",
            "noscript",
            "#contact_success",
            // The original form's `_token_`, `captchaSerialized`, `_do` vs our `captcha_token`.
            "#contact_form_main > input[type=hidden]",
        ],
    );
}

#[tokio::test]
async fn post_redirects_back_to_the_page() {
    let request = Request::builder()
        .method(Method::POST)
        .uri("/contact")
        .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
        .body(Body::from("name=a&content=hello&captcha=1"))
        .unwrap();
    let (response, _) = send(build_app(test_state()), request).await;
    assert_eq!(response.status(), StatusCode::SEE_OTHER);
    assert_eq!(response.headers()[header::LOCATION], "/contact");
}

#[tokio::test]
async fn head_works() {
    let request = Request::builder()
        .method(Method::HEAD)
        .uri("/contact")
        .body(Body::empty())
        .unwrap();
    let (response, body) = send(build_app(test_state()), request).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert!(body.is_empty());
}
