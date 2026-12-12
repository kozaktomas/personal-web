//! Integration tests for the contact API `POST /api/v1/contact` (design §7): every branch of the check order,
//! the error contract with a fresh challenge, honeypot, notifier and headers.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

mod common;

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, Response, StatusCode, header};
use common::{get_text, selector, send, test_state};
use jiff::SignedDuration;
use kozak_in::clock::FixedClock;
use kozak_in::domain::captcha::{Challenge, solve};
use kozak_in::middleware::security_headers::{CSP_DIRECTIVES, SECURITY_HEADERS};
use kozak_in::notify::{CapturingNotifier, ContactMessage};
use kozak_in::{AppState, build_app};
use serde_json::{Value, json};

const NOW: &str = "2026-12-10T12:00:00Z";
const URI: &str = "/api/v1/contact";

const SUCCESS: &str = r#"{"status":"ok","message":"Wonderful job! Thank You. Your Message has been submitted and I will respond ASAP!"}"#;
const HACK: &str = "It looks like you are trying hack my website. Please try something better!";
const EXPIRED: &str = "Your challenge has expired. Please solve the new one.";
const WRONG: &str = "Your result is incorrect. Have you tried WolframAlpha?";
const NOTIFY_FAILED: &str = "Could not send message to Tomas. Please try to contact him via email.";
const INVALID_INPUT: &str =
    r#"{"status":"error","message":"Invalid form input data. Please try again."}"#;

/// App state on a fixed clock with a capturing notifier, plus handles to both.
struct Harness {
    state: AppState,
    clock: Arc<FixedClock>,
    notifier: Arc<CapturingNotifier>,
}

impl Harness {
    fn new() -> Self {
        Self::with_state(test_state())
    }

    fn with_state(state: AppState) -> Self {
        let clock = Arc::new(FixedClock::new(NOW.parse().unwrap()));
        let notifier = Arc::new(CapturingNotifier::new());
        let state = state
            .with_clock(clock.clone())
            .with_notifier(notifier.clone());
        Self {
            state,
            clock,
            notifier,
        }
    }

    fn advance(&self, secs: i64) {
        self.clock.advance(SignedDuration::from_secs(secs));
    }

    /// A token and its answer, issued now; the clock is then moved 10 s so the token is usable.
    fn challenge(&self) -> (String, i64) {
        let challenge = Challenge {
            d3: 31,
            d0: 3,
            lower: 2,
            upper: 4,
        };
        let token = self.state.captcha.issue(&challenge);
        self.advance(10);
        (token, solve(&challenge))
    }

    /// A complete, valid body for a fresh challenge.
    fn valid_body(&self) -> Value {
        let (token, answer) = self.challenge();
        json!({
            "name": "  Jan Novák ",
            "email": " jan@example.com ",
            "content": "\n Hello Tomáš, nice site! \n",
            "captcha_answer": format!(" {answer} "),
            "captcha_token": token,
            "website": "",
        })
    }

    async fn post_json(&self, body: &Value) -> (Response<Body>, Value) {
        let request = Request::post(URI)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.send_json(request).await
    }

    async fn send_raw(&self, request: Request<Body>) -> (Response<Body>, String) {
        let (response, bytes) = send(build_app(self.state.clone()), request).await;
        (response, String::from_utf8(bytes.to_vec()).unwrap())
    }

    async fn send_json(&self, request: Request<Body>) -> (Response<Body>, Value) {
        let (response, body) = self.send_raw(request).await;
        let value = serde_json::from_str(&body)
            .unwrap_or_else(|err| panic!("response is not JSON ({err}): {body:?}"));
        (response, value)
    }

    /// Asserts the 422/502 contract and that the returned captcha is a fresh, verifiable challenge.
    #[track_caller]
    fn assert_form_error(&self, body: &Value, errors: Value, form_errors: Value) {
        assert_eq!(body["status"], "error");
        assert_eq!(body["errors"], errors, "errors in {body}");
        assert_eq!(body["form_errors"], form_errors, "form_errors in {body}");
        let captcha = &body["captcha"];
        let keys: Vec<&str> = captcha
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(keys.len(), 5, "captcha keys {keys:?}");
        let num = |key: &str| u16::try_from(captcha[key].as_u64().unwrap()).unwrap();
        let shown = Challenge {
            d3: num("d3"),
            d0: num("d0"),
            lower: num("lower"),
            upper: num("upper"),
        };
        // The token must verify once it is old enough (the app's own signer, sharing the replay cache).
        self.advance(10);
        let verified = self
            .state
            .captcha
            .verify(captcha["token"].as_str().unwrap())
            .unwrap();
        assert_eq!(verified, shown);
    }
}

fn post(content_type: Option<&str>, body: impl Into<Body>) -> Request<Body> {
    let mut builder = Request::post(URI);
    if let Some(ct) = content_type {
        builder = builder.header(header::CONTENT_TYPE, ct);
    }
    builder.body(body.into()).unwrap()
}

fn field_errors(pairs: &[(&str, &str)]) -> Value {
    Value::Array(
        pairs
            .iter()
            .map(|(field, message)| json!({"field": field, "message": message}))
            .collect(),
    )
}

#[tokio::test]
async fn happy_path_delivers_trimmed_message() {
    let h = Harness::new();
    let body = h.valid_body();
    let (response, text) = h
        .send_raw(post(Some("application/json"), body.to_string()))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(text, SUCCESS);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    assert_eq!(
        h.notifier.messages(),
        vec![ContactMessage {
            name: "Jan Novák".to_owned(),
            email: "jan@example.com".to_owned(),
            content: "Hello Tomáš, nice site!".to_owned(),
        }]
    );
}

#[tokio::test]
async fn token_scraped_from_the_contact_page_works() {
    let h = Harness::new();
    let (_, html) = get_text(build_app(h.state.clone()), "/contact").await;
    let document = scraper::Html::parse_document(&html);
    let attr = |css: &str, name: &str| {
        document
            .select(&selector(css))
            .next()
            .unwrap()
            .value()
            .attr(name)
            .unwrap()
            .to_owned()
    };
    let num = |name: &str| attr("p.integral", name).parse::<u16>().unwrap();
    let challenge = Challenge {
        d3: num("data-d3"),
        d0: num("data-d0"),
        lower: num("data-lower"),
        upper: num("data-upper"),
    };
    let token = attr("input[type=hidden][name=captcha_token]", "value");
    h.advance(10);
    let (response, body) = h
        .post_json(&json!({
            "name": "", "email": "", "content": "Hello there",
            "captcha_answer": solve(&challenge).to_string(), "captcha_token": token, "website": ""
        }))
        .await;
    assert_eq!(response.status(), StatusCode::OK, "{body}");
    assert_eq!(h.notifier.messages().len(), 1);
}

#[tokio::test]
async fn non_json_content_types_get_415() {
    let h = Harness::new();
    let body = h.valid_body().to_string();
    for ct in [
        Some("text/plain"),
        Some("application/x-www-form-urlencoded"),
        Some("multipart/form-data; boundary=x"),
        None,
    ] {
        let (response, text) = h.send_raw(post(ct, body.clone())).await;
        assert_eq!(
            response.status(),
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "{ct:?}"
        );
        assert_eq!(
            text,
            r#"{"status":"error","message":"Unsupported content type."}"#
        );
    }
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn json_with_charset_is_accepted() {
    let h = Harness::new();
    let body = h.valid_body().to_string();
    let (response, _) = h
        .send_raw(post(Some("application/json; charset=utf-8"), body))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
}

async fn post_with_headers(h: &Harness, headers: &[(&str, &str)]) -> (Response<Body>, String) {
    let mut builder = Request::post(URI).header(header::CONTENT_TYPE, "application/json");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    h.send_raw(
        builder
            .body(Body::from(h.valid_body().to_string()))
            .unwrap(),
    )
    .await
}

#[tokio::test]
async fn origin_checks() {
    let h = Harness::new();
    let forbidden = r#"{"status":"error","message":"Forbidden."}"#;

    let (response, text) = post_with_headers(&h, &[("origin", "https://evil.example")]).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(text, forbidden);

    let (response, text) = post_with_headers(&h, &[("sec-fetch-site", "cross-site")]).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert_eq!(text, forbidden);

    let (response, _) = post_with_headers(&h, &[("origin", "http://localhost:8080")]).await;
    assert_eq!(
        response.status(),
        StatusCode::FORBIDDEN,
        "no localhost in production"
    );
    assert!(h.notifier.messages().is_empty());

    let (response, _) = post_with_headers(&h, &[]).await;
    assert_eq!(
        response.status(),
        StatusCode::OK,
        "no Origin, no Sec-Fetch-Site"
    );

    let (response, _) = post_with_headers(
        &h,
        &[
            ("origin", "https://kozak.in"),
            ("sec-fetch-site", "same-origin"),
        ],
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(h.notifier.messages().len(), 2);
}

#[tokio::test]
async fn development_allows_localhost_origins() {
    let h = Harness::with_state(AppState::new(
        common::config_with(&[("APP_ENV", "development")]),
        kozak_in::content::Content::load().unwrap(),
    ));
    for origin in [
        "http://localhost:8080",
        "http://127.0.0.1:5173",
        "https://kozak.in",
    ] {
        let (response, _) = post_with_headers(&h, &[("origin", origin)]).await;
        assert_eq!(response.status(), StatusCode::OK, "{origin}");
    }
    let (response, _) = post_with_headers(&h, &[("origin", "https://evil.example")]).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn content_type_is_checked_before_origin() {
    let h = Harness::new();
    let request = Request::post(URI)
        .header(header::CONTENT_TYPE, "text/plain")
        .header("origin", "https://evil.example")
        .body(Body::from("x"))
        .unwrap();
    let (response, _) = h.send_raw(request).await;
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test]
async fn oversized_body_gets_413() {
    let h = Harness::new();
    let mut body = h.valid_body();
    body["content"] = Value::String("x".repeat(17 * 1024));
    let text = body.to_string();

    // Streamed (no Content-Length): the handler hits the limit while reading.
    let (response, json_body) = h
        .send_raw(post(Some("application/json"), text.clone()))
        .await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json_body, INVALID_INPUT);

    // With Content-Length: RequestBodyLimitLayer answers first; still JSON.
    let request = Request::post(URI)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CONTENT_LENGTH, text.len())
        .body(Body::from(text))
        .unwrap();
    let (response, json_body) = h.send_raw(request).await;
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(json_body, INVALID_INPUT);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn malformed_json_gets_400_with_the_generic_message() {
    let h = Harness::new();
    let valid = h.valid_body();
    let mut unknown = valid.clone();
    unknown["extra"] = json!("x");
    let mut number = valid.clone();
    number["captcha_answer"] = json!(42);
    let mut null = valid.clone();
    null["name"] = Value::Null;
    for body in [
        "{".to_owned(),
        String::new(),
        "[]".to_owned(),
        r#"["a", "b", "c", "1", "t", ""]"#.to_owned(),
        r#"{"name": "a", "name": "b", "content": "Hello", "captcha_answer": "1", "captcha_token": "x", "website": ""}"#
            .to_owned(),
        "\"text\"".to_owned(),
        format!("{valid} trailing"),
        unknown.to_string(),
        number.to_string(),
        null.to_string(),
    ] {
        let (response, text) = h
            .send_raw(post(Some("application/json"), body.clone()))
            .await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(text, INVALID_INPUT, "{body}");
    }
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn field_validation_errors() {
    let h = Harness::new();
    let cases: Vec<(&str, String, &str)> = vec![
        ("content", String::new(), "Write something."),
        (
            "content",
            "abcd".to_owned(),
            "Your message has to be at least 5 characters long",
        ),
        (
            "content",
            "x".repeat(2001),
            "Your message can have at most 2000 characters.",
        ),
        (
            "name",
            "n".repeat(201),
            "Name can have at most 200 characters.",
        ),
        (
            "name",
            "Jan\nNovák".to_owned(),
            "Invalid form input data. Please try again.",
        ),
        (
            "email",
            "foo".to_owned(),
            "Please enter a valid e-mail address.",
        ),
        (
            "email",
            "a b@c.d".to_owned(),
            "Please enter a valid e-mail address.",
        ),
        (
            "captcha_answer",
            String::new(),
            "Please calculate definite integral",
        ),
        ("captcha_answer", "-1".to_owned(), "Really?"),
        ("captcha_answer", "1000000".to_owned(), "Really?"),
        ("captcha_answer", "12a".to_owned(), "Really?"),
        ("captcha_answer", "+5".to_owned(), "Really?"),
    ];
    for (field, value, message) in cases {
        let mut body = h.valid_body();
        body[field] = Value::String(value.clone());
        let (response, json) = h.post_json(&body).await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{field}={value:?}"
        );
        h.assert_form_error(&json, field_errors(&[(field, message)]), json!([]));
    }
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn empty_email_is_fine() {
    let h = Harness::new();
    let mut body = h.valid_body();
    body["email"] = json!("");
    body["name"] = json!("");
    let (response, _) = h.post_json(&body).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn missing_fields_are_empty() {
    let h = Harness::new();
    let (response, json) = h.post_json(&json!({})).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    h.assert_form_error(
        &json,
        field_errors(&[
            ("content", "Write something."),
            ("captcha_answer", "Please calculate definite integral"),
        ]),
        json!([]),
    );
}

#[tokio::test]
async fn all_field_errors_are_returned_together() {
    let h = Harness::new();
    let mut body = h.valid_body();
    body["name"] = json!("n".repeat(201));
    body["email"] = json!("foo");
    body["content"] = json!("abc");
    body["captcha_answer"] = json!("12a");
    let (response, json) = h.post_json(&body).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    h.assert_form_error(
        &json,
        field_errors(&[
            ("name", "Name can have at most 200 characters."),
            ("email", "Please enter a valid e-mail address."),
            (
                "content",
                "Your message has to be at least 5 characters long",
            ),
            ("captcha_answer", "Really?"),
        ]),
        json!([]),
    );
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn invalid_fields_do_not_consume_the_token() {
    let h = Harness::new();
    let mut body = h.valid_body();
    body["content"] = json!("");
    let (response, _) = h.post_json(&body).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    body["content"] = json!("Now with content");
    let (response, _) = h.post_json(&body).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn wrong_answer_then_replay() {
    let h = Harness::new();
    let mut body = h.valid_body();
    let right = body["captcha_answer"].clone();
    body["captcha_answer"] = json!("1");
    let (response, json) = h.post_json(&body).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    h.assert_form_error(&json, json!([]), json!([WRONG]));

    // Same token, right answer: single use.
    body["captcha_answer"] = right;
    let (response, json) = h.post_json(&body).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    h.assert_form_error(&json, json!([]), json!([EXPIRED]));
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn successful_token_cannot_be_reused() {
    let h = Harness::new();
    let body = h.valid_body();
    assert_eq!(h.post_json(&body).await.0.status(), StatusCode::OK);
    let (response, json) = h.post_json(&body).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    h.assert_form_error(&json, json!([]), json!([EXPIRED]));
    assert_eq!(h.notifier.messages().len(), 1);
}

#[tokio::test]
async fn tampered_and_garbage_tokens() {
    let h = Harness::new();
    let mut body = h.valid_body();
    let token = body["captcha_token"].as_str().unwrap().to_owned();
    // Flip one character of the MAC part (a fixed position, replaced with a different character).
    let mut chars: Vec<char> = token.chars().collect();
    let last = chars.len() - 1;
    chars[last] = if chars[last] == 'A' { 'B' } else { 'A' };
    let tampered: String = chars.into_iter().collect();
    for bad in [tampered.as_str(), "", "v1.abc.def", "garbage", "v2.x.y"] {
        body["captcha_token"] = json!(bad);
        let (response, json) = h.post_json(&body).await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{bad:?}"
        );
        h.assert_form_error(&json, json!([]), json!([HACK]));
    }
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn too_fresh_and_expired_tokens() {
    let h = Harness::new();
    let challenge = Challenge {
        d3: 2,
        d0: 2,
        lower: 2,
        upper: 4,
    };
    let body_for = |token: &str| {
        json!({
            "name": "", "email": "", "content": "Hello there",
            "captcha_answer": solve(&challenge).to_string(), "captcha_token": token, "website": ""
        })
    };

    let token = h.state.captcha.issue(&challenge);
    h.advance(1);
    let (response, json) = h.post_json(&body_for(&token)).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(json["form_errors"], json!([EXPIRED]));

    let token = h.state.captcha.issue(&challenge);
    h.advance(2 * 3600 + 1);
    let (response, json) = h.post_json(&body_for(&token)).await;
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    h.assert_form_error(&json, json!([]), json!([EXPIRED]));
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn honeypot_fakes_success_without_sending() {
    let h = Harness::new();
    let mut body = h.valid_body();
    body["website"] = json!("http://spam");
    let (response, text) = h
        .send_raw(post(Some("application/json"), body.to_string()))
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(text, SUCCESS);
    assert!(h.notifier.messages().is_empty());
}

#[tokio::test]
async fn notifier_failure_gets_502() {
    let h = Harness::new();
    h.notifier.set_failing(true);
    let body = h.valid_body();
    let (response, json) = h.post_json(&body).await;
    assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
    h.assert_form_error(&json, json!([]), json!([NOTIFY_FAILED]));
}

#[tokio::test]
async fn responses_carry_security_headers_and_no_store() {
    let h = Harness::new();
    let valid = h.valid_body();
    let mut invalid = h.valid_body();
    invalid["content"] = json!("");
    let requests = vec![
        post(Some("application/json"), valid.to_string()),
        post(Some("application/json"), invalid.to_string()),
        post(Some("text/plain"), "x"),
        post(Some("application/json"), "{"),
    ];
    for request in requests {
        let (response, _) = h.send_raw(request).await;
        let headers = response.headers();
        assert_eq!(
            headers[header::CACHE_CONTROL],
            "no-store",
            "{}",
            response.status()
        );
        assert_eq!(
            headers[header::CONTENT_SECURITY_POLICY],
            CSP_DIRECTIVES.join("; ").as_str()
        );
        for (name, value) in SECURITY_HEADERS {
            assert_eq!(headers[*name], *value, "{name}");
        }
        assert!(headers.get(header::SERVER).is_none());
    }
}

#[tokio::test]
async fn get_is_method_not_allowed() {
    let h = Harness::new();
    let (response, _) = h
        .send_raw(Request::get(URI).body(Body::empty()).unwrap())
        .await;
    assert_eq!(response.status(), StatusCode::METHOD_NOT_ALLOWED);
}
