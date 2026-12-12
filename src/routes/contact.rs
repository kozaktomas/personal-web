//! The contact page and the contact API.
//!
//! - `GET /contact` (design §6) renders the form with a fresh signed captcha challenge, whose integral is
//!   server-side MathML (`templates/partials/integral.html`);
//! - `POST /contact` (a form post without JavaScript) redirects back, because the contact API is JSON only and the
//!   frontend intercepts submit;
//! - `POST /api/v1/contact` (design §7) is the contact API: [`api`].

use std::net::{IpAddr, SocketAddr};

use askama::Template;
use axum::Json;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{Extensions, HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::BODY_LIMIT_BYTES;
use crate::config::Config;
use crate::domain::captcha::{Challenge, random_challenge, solve};
use crate::domain::token::TokenError;
use crate::domain::validation::{ContactInput, FieldError, MSG_INVALID_INPUT};
use crate::error::AppError;
use crate::notify::ContactMessage;
use crate::state::AppState;
use crate::templates::{self, Layout, Page, filters};

/// `Cache-Control` of the contact page: it carries a single-use captcha token, so no cache may keep or reuse it.
pub const CACHE_CONTROL_CONTACT: &str = "no-store";

/// `templates/pages/contact.html` (+ `partials/integral.html`).
#[derive(Debug, Template)]
#[template(path = "pages/contact.html")]
struct ContactPage {
    layout: Layout,
    /// The challenge shown as the integral.
    challenge: Challenge,
    /// The signed token of `challenge` (hidden field `captcha_token`).
    captcha_token: String,
}

/// A random table challenge and its signed token, issued now.
///
/// Synchronous on purpose: the thread-local RNG is not `Send` and must not live across an `.await`.
#[must_use]
pub fn new_challenge(state: &AppState) -> (Challenge, String) {
    let challenge = random_challenge(&mut rand::rng());
    let token = state.captcha.issue(&challenge);
    (challenge, token)
}

/// `GET /contact`: Contact me, with a new challenge and token per request and `Cache-Control: no-store`.
///
/// # Errors
///
/// [`AppError::Internal`] when the template fails to render.
pub async fn page(State(state): State<AppState>) -> Result<Response, AppError> {
    let (challenge, captcha_token) = new_challenge(&state);
    let html = templates::render(&ContactPage {
        layout: Layout::new(Page::Contact, state.clock.as_ref()),
        challenge,
        captcha_token,
    })?;
    let mut response = html.into_response();
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(CACHE_CONTROL_CONTACT),
    );
    Ok(response)
}

/// `POST /contact`: `303 See Other` → `/contact`. The form only works through the JSON API; a plain form post
/// (JavaScript off) lands back on the page, where the `<noscript>` notice explains why.
pub async fn form_post() -> Response {
    (StatusCode::SEE_OTHER, [(header::LOCATION, "/contact")]).into_response()
}

// ---------------------------------------------------------------------------------------------------------------
// Contact API — POST /api/v1/contact (design §7)
// ---------------------------------------------------------------------------------------------------------------

/// `Cache-Control` of every contact API response.
pub const CACHE_CONTROL_API: &str = "no-store";

/// `429` message (design §7 step 1).
pub const MSG_TOO_MANY: &str = "Too many messages. Please try again later.";
/// `415` message (design §7 step 2).
pub const MSG_UNSUPPORTED: &str = "Unsupported content type.";
/// `403` message (design §7 step 3).
pub const MSG_FORBIDDEN: &str = "Forbidden.";
/// Form error for a token that is malformed or not signed by us (design §7 step 5).
pub const MSG_TOKEN_INVALID: &str =
    "It looks like you are trying hack my website. Please try something better!";
/// Form error for a token that is expired, too fresh or already used (design §7 step 6).
pub const MSG_TOKEN_EXPIRED: &str = "Your challenge has expired. Please solve the new one.";
/// Form error for a wrong captcha answer (design §7 step 7).
pub const MSG_WRONG_ANSWER: &str = "Your result is incorrect. Have you tried WolframAlpha?";
/// Form error when the notifier fails (design §7 step 9).
pub const MSG_NOTIFY_FAILED: &str =
    "Could not send message to Tomas. Please try to contact him via email.";
/// Success message (design §7 step 10).
pub const MSG_SUCCESS: &str =
    "Wonderful job! Thank You. Your Message has been submitted and I will respond ASAP!";

/// Number of hex characters of the client hash written to the log.
const CLIENT_HASH_HEX_LEN: usize = 12;

/// The request body (design §7). Every field is a string; unknown fields are rejected, missing ones are empty
/// (and then fail validation like an empty input would).
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct ContactRequest {
    name: String,
    email: String,
    content: String,
    captcha_answer: String,
    captcha_token: String,
    /// Honeypot: a hidden field that only bots fill in.
    website: String,
}

/// A fresh challenge in an error response: the client replaces its form's challenge with it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CaptchaJson {
    /// Signed token of the challenge (`captcha_token` of the next submission).
    pub token: String,
    /// Coefficient of x³.
    pub d3: u16,
    /// Constant term.
    pub d0: u16,
    /// Lower integration limit.
    pub lower: u16,
    /// Upper integration limit.
    pub upper: u16,
}

/// `{"status":"error","message":"…"}` (415, 403, 413, 400, 429).
#[derive(Debug, Serialize)]
struct MessageBody {
    status: &'static str,
    message: &'static str,
}

/// The 422/502 body: `errors` and `form_errors` are always present (possibly empty), `captcha` is always fresh.
#[derive(Debug, Serialize)]
struct FormErrorBody {
    status: &'static str,
    errors: Vec<FieldError>,
    form_errors: Vec<&'static str>,
    captcha: CaptchaJson,
}

/// Outcome of a submission, logged as `result` (one INFO line per submission).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    /// Delivered.
    Ok,
    /// Honeypot filled in: answered like success, nothing sent.
    Honeypot,
    /// Field validation failed (422).
    Invalid,
    /// Wrong captcha answer (422).
    CaptchaWrong,
    /// Token malformed or badly signed (422).
    CaptchaInvalid,
    /// Token expired, too fresh or already used (422).
    CaptchaExpired,
    /// The notifier failed (502).
    NotifyFailed,
    /// Origin / Sec-Fetch-Site check failed (403).
    Forbidden,
    /// Not `application/json` (415).
    Unsupported,
    /// Body too large or not the expected JSON (413 / 400). Not in the list of design §7 — those requests never
    /// reach validation, but they are submissions too and deserve a line.
    Malformed,
    /// The rate limit was hit (429).
    RateLimited,
}

impl Outcome {
    const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Honeypot => "honeypot",
            Self::Invalid => "invalid",
            Self::CaptchaWrong => "captcha_wrong",
            Self::CaptchaInvalid => "captcha_invalid",
            Self::CaptchaExpired => "captcha_expired",
            Self::NotifyFailed => "notify_failed",
            Self::Forbidden => "forbidden",
            Self::Unsupported => "unsupported",
            Self::Malformed => "malformed",
            Self::RateLimited => "rate_limited",
        }
    }
}

/// The request was rejected by the rate limiter (design §8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimited {
    /// Seconds until the client may try again (`Retry-After`).
    pub retry_after_secs: u64,
}

/// Rate-limit hook, step 1 of design §7.
///
/// **Always allows for now** — the fixed-window limiter of design §8.3 is a separate task, which only has to
/// implement this function (the handler already turns an `Err` into the `429` response with `Retry-After`).
///
/// # Errors
/// [`RateLimited`] when the client (or everybody, for the global limit) sent too many messages.
pub fn check_rate_limit(_state: &AppState, _client_ip: Option<IpAddr>) -> Result<(), RateLimited> {
    Ok(())
}

/// `POST /api/v1/contact` (design §7).
///
/// Checks in this order, the first failure wins: rate limit (429) → `Content-Type` (415) → `Origin` /
/// `Sec-Fetch-Site` (403) → body size (413) and JSON shape (400) → field validation (422) → captcha token (422) →
/// answer (422) → honeypot (fake 200) → notifier (502) → 200. The body is parsed here, not with axum's `Json`
/// extractor, so axum's rejection texts never reach the client.
///
/// Logs one INFO line per submission with `result` and `client` (a salted hash of the IP); never the name, the
/// e-mail address or the message.
pub async fn api(State(state): State<AppState>, request: Request) -> Response {
    let (parts, body) = request.into_parts();
    let ip = client_ip(&parts.headers, &parts.extensions, &state.config);
    let client = client_hash(ip, state.config.captcha_secret.expose());
    let log = |outcome: Outcome, status: StatusCode| {
        tracing::info!(
            result = outcome.as_str(),
            client = %client,
            status = status.as_u16(),
            "contact submission"
        );
    };

    if let Err(limited) = check_rate_limit(&state, ip) {
        log(Outcome::RateLimited, StatusCode::TOO_MANY_REQUESTS);
        let mut response = message_response(StatusCode::TOO_MANY_REQUESTS, MSG_TOO_MANY);
        response.headers_mut().insert(
            header::RETRY_AFTER,
            HeaderValue::from(limited.retry_after_secs),
        );
        return response;
    }
    if !is_json(&parts.headers) {
        log(Outcome::Unsupported, StatusCode::UNSUPPORTED_MEDIA_TYPE);
        return message_response(StatusCode::UNSUPPORTED_MEDIA_TYPE, MSG_UNSUPPORTED);
    }
    if !origin_allowed(&parts.headers, &state.config) {
        log(Outcome::Forbidden, StatusCode::FORBIDDEN);
        return message_response(StatusCode::FORBIDDEN, MSG_FORBIDDEN);
    }
    // Any read error counts as "too large": the global body limit surfaces as a body error here (requests with a
    // too large `Content-Length` are already stopped by `RequestBodyLimitLayer`, see `payload_too_large_json`),
    // and a broken connection has nobody left to read the answer.
    let Ok(bytes) = axum::body::to_bytes(body, BODY_LIMIT_BYTES).await else {
        log(Outcome::Malformed, StatusCode::PAYLOAD_TOO_LARGE);
        return payload_too_large();
    };
    // serde's derived struct visitor also accepts a JSON array (fields by position); only an object is valid.
    let is_object = bytes.trim_ascii_start().first() == Some(&b'{');
    let Some(request) = is_object
        .then(|| serde_json::from_slice::<ContactRequest>(&bytes).ok())
        .flatten()
    else {
        log(Outcome::Malformed, StatusCode::BAD_REQUEST);
        return message_response(StatusCode::BAD_REQUEST, MSG_INVALID_INPUT);
    };

    let input = ContactInput {
        name: request.name,
        email: request.email,
        content: request.content,
        captcha_answer: request.captcha_answer,
    };
    let valid = match input.validate() {
        Ok(valid) => valid,
        Err(errors) => {
            log(Outcome::Invalid, StatusCode::UNPROCESSABLE_ENTITY);
            return form_error_response(&state, StatusCode::UNPROCESSABLE_ENTITY, errors, vec![]);
        }
    };

    let rejection = match state.captcha.verify(request.captcha_token.trim()) {
        Ok(challenge) if solve(&challenge) == i64::from(valid.captcha_answer) => None,
        Ok(_) => Some((Outcome::CaptchaWrong, MSG_WRONG_ANSWER)),
        Err(TokenError::Malformed | TokenError::BadSignature) => {
            Some((Outcome::CaptchaInvalid, MSG_TOKEN_INVALID))
        }
        Err(TokenError::Expired | TokenError::TooFresh | TokenError::Replayed) => {
            Some((Outcome::CaptchaExpired, MSG_TOKEN_EXPIRED))
        }
    };
    if let Some((outcome, message)) = rejection {
        log(outcome, StatusCode::UNPROCESSABLE_ENTITY);
        return form_error_response(
            &state,
            StatusCode::UNPROCESSABLE_ENTITY,
            vec![],
            vec![message],
        );
    }

    if !request.website.trim().is_empty() {
        log(Outcome::Honeypot, StatusCode::OK);
        return success_response();
    }

    let message = ContactMessage {
        name: valid.name,
        email: valid.email,
        content: valid.content,
    };
    if let Err(err) = state.notifier.notify(&message).await {
        // NotifyError never contains the webhook URL or the message.
        tracing::warn!(error = %err, notifier = state.notifier.name(), "contact message not delivered");
        log(Outcome::NotifyFailed, StatusCode::BAD_GATEWAY);
        return form_error_response(
            &state,
            StatusCode::BAD_GATEWAY,
            vec![],
            vec![MSG_NOTIFY_FAILED],
        );
    }
    log(Outcome::Ok, StatusCode::OK);
    success_response()
}

/// `200` `{"status":"ok","message":"Wonderful job! …"}`.
fn success_response() -> Response {
    #[derive(Serialize)]
    struct SuccessBody {
        status: &'static str,
        message: &'static str,
    }
    no_store(
        (
            StatusCode::OK,
            Json(SuccessBody {
                status: "ok",
                message: MSG_SUCCESS,
            }),
        )
            .into_response(),
    )
}

/// `{"status":"error","message":…}` with `status`.
fn message_response(status: StatusCode, message: &'static str) -> Response {
    no_store(
        (
            status,
            Json(MessageBody {
                status: "error",
                message,
            }),
        )
            .into_response(),
    )
}

/// `413` with the generic invalid-input message (design §7 names no text for 413).
#[must_use]
pub fn payload_too_large() -> Response {
    message_response(StatusCode::PAYLOAD_TOO_LARGE, MSG_INVALID_INPUT)
}

/// A 422/502 response with a freshly issued challenge.
fn form_error_response(
    state: &AppState,
    status: StatusCode,
    errors: Vec<FieldError>,
    form_errors: Vec<&'static str>,
) -> Response {
    let (challenge, token) = new_challenge(state);
    let body = FormErrorBody {
        status: "error",
        errors,
        form_errors,
        captcha: CaptchaJson {
            token,
            d3: challenge.d3,
            d0: challenge.d0,
            lower: challenge.lower,
            upper: challenge.upper,
        },
    };
    no_store((status, Json(body)).into_response())
}

fn no_store(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(CACHE_CONTROL_API),
    );
    response
}

/// Middleware (`axum::middleware::from_fn`) that turns the plain-text `413` of `RequestBodyLimitLayer` (sent for
/// a `Content-Length` above the limit, before any handler runs) into the JSON [`payload_too_large`] response for
/// paths under `/api/`. Must wrap the body-limit layer.
pub async fn payload_too_large_json(request: Request, next: axum::middleware::Next) -> Response {
    let is_api = request.uri().path().starts_with("/api/");
    let response = next.run(request).await;
    if is_api && response.status() == StatusCode::PAYLOAD_TOO_LARGE && !is_json(response.headers())
    {
        return payload_too_large();
    }
    response
}

/// `true` when the `Content-Type` media type is `application/json` (parameters such as `charset` allowed).
fn is_json(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|media| media.trim().eq_ignore_ascii_case("application/json"))
}

/// CSRF check of design §7 step 3: a present `Origin` must be `PUBLIC_BASE_URL` (in development also
/// `http://localhost[:port]` or `http://127.0.0.1[:port]`); without `Origin`, `Sec-Fetch-Site: cross-site` is
/// rejected and anything else (old browsers, curl) is allowed.
fn origin_allowed(headers: &HeaderMap, config: &Config) -> bool {
    match headers.get(header::ORIGIN) {
        Some(origin) => origin.to_str().is_ok_and(|origin| {
            origin.eq_ignore_ascii_case(&config.public_base_url)
                || (config.app_env.is_development() && is_local_dev_origin(origin))
        }),
        None => headers
            .get("sec-fetch-site")
            .is_none_or(|site| !site.as_bytes().eq_ignore_ascii_case(b"cross-site")),
    }
}

/// `http://localhost` or `http://127.0.0.1`, optionally with a numeric port.
fn is_local_dev_origin(origin: &str) -> bool {
    let Some(rest) = origin.strip_prefix("http://") else {
        return false;
    };
    let (host, port) = match rest.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (rest, None),
    };
    let port_ok = port.is_none_or(|port| {
        !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok()
    });
    (host == "localhost" || host == "127.0.0.1") && port_ok
}

/// The client IP (design §8.3): the `TRUSTED_CLIENT_IP_HEADER` value when configured and parseable as an IP,
/// else the TCP peer address (`None` when the server was not started with connect info, e.g. in tests).
#[must_use]
pub fn client_ip(headers: &HeaderMap, extensions: &Extensions, config: &Config) -> Option<IpAddr> {
    config
        .trusted_client_ip_header
        .as_deref()
        .and_then(|name| headers.get(name))
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<IpAddr>().ok())
        .or_else(|| {
            extensions
                .get::<ConnectInfo<SocketAddr>>()
                .map(|ConnectInfo(addr)| addr.ip())
        })
}

/// The `client` log field: the first 12 hex characters of SHA-256(ip ‖ secret), or `unknown` without an IP.
/// Salted with the captcha secret so the log does not reveal the IP, yet lines of one client can be correlated.
#[must_use]
pub fn client_hash(ip: Option<IpAddr>, secret: &[u8]) -> String {
    let Some(ip) = ip else {
        return "unknown".to_owned();
    };
    let digest = Sha256::new()
        .chain_update(ip.to_string().as_bytes())
        .chain_update(secret)
        .finalize();
    let mut hex: String = digest.iter().map(|b| format!("{b:02x}")).collect();
    hex.truncate(CLIENT_HASH_HEX_LEN);
    hex
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::HashMap;

    use super::*;

    fn config(vars: &[(&str, &str)]) -> Config {
        let mut map: HashMap<String, String> = HashMap::from([
            (
                "CAPTCHA_SECRET".to_owned(),
                "test-secret-0123456789abcdefghijklmnop".to_owned(),
            ),
            (
                "DISCORD_WEBHOOK_URL".to_owned(),
                "https://discord.invalid/api/webhooks/1/test-token".to_owned(),
            ),
        ]);
        for (k, v) in vars {
            map.insert((*k).to_owned(), (*v).to_owned());
        }
        Config::from_map(&map).unwrap()
    }

    fn headers(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, HeaderValue::from_str(value).unwrap());
        }
        map
    }

    #[test]
    fn json_content_types() {
        for ok in [
            "application/json",
            "application/json; charset=utf-8",
            "Application/JSON ;charset=UTF-8",
        ] {
            assert!(is_json(&headers(&[("content-type", ok)])), "{ok}");
        }
        for bad in [
            "text/plain",
            "application/x-www-form-urlencoded",
            "multipart/form-data; boundary=x",
            "application/jsonx",
            "application/json-patch+json",
        ] {
            assert!(!is_json(&headers(&[("content-type", bad)])), "{bad}");
        }
        assert!(!is_json(&HeaderMap::new()));
    }

    #[test]
    fn production_origins() {
        let config = config(&[]);
        let allowed = |pairs: &[(&'static str, &str)]| origin_allowed(&headers(pairs), &config);
        assert!(allowed(&[("origin", "https://kozak.in")]));
        assert!(allowed(&[]));
        assert!(allowed(&[("sec-fetch-site", "same-origin")]));
        assert!(allowed(&[("sec-fetch-site", "none")]));
        assert!(!allowed(&[("sec-fetch-site", "cross-site")]));
        for bad in [
            "https://evil.example",
            "http://kozak.in",
            "https://kozak.in.evil.example",
            "https://kozak.in:443",
            "null",
            "http://localhost:8080",
        ] {
            assert!(!allowed(&[("origin", bad)]), "{bad}");
        }
        // A matching Origin wins over Sec-Fetch-Site.
        assert!(allowed(&[
            ("origin", "https://kozak.in"),
            ("sec-fetch-site", "same-origin")
        ]));
    }

    #[test]
    fn development_origins() {
        let config = config(&[("APP_ENV", "development")]);
        let allowed = |origin: &str| origin_allowed(&headers(&[("origin", origin)]), &config);
        for ok in [
            "https://kozak.in",
            "http://localhost:8080",
            "http://127.0.0.1:8080",
            "http://localhost:5173",
            "http://localhost",
        ] {
            assert!(allowed(ok), "{ok}");
        }
        for bad in [
            "https://evil.example",
            "http://localhost:",
            "http://localhost:+80",
            "http://localhost:99999",
            "http://localhost.evil.example",
            "http://127.0.0.1.evil.example:80",
            "https://localhost:8080",
            "http://0.0.0.0:8080",
        ] {
            assert!(!allowed(bad), "{bad}");
        }
    }

    #[test]
    fn client_ip_prefers_the_trusted_header() {
        let peer: SocketAddr = "192.0.2.1:5555".parse().unwrap();
        let mut extensions = Extensions::new();
        extensions.insert(ConnectInfo(peer));

        let plain = config(&[]);
        let hdrs = headers(&[("cf-connecting-ip", "198.51.100.7")]);
        assert_eq!(
            client_ip(&hdrs, &extensions, &plain),
            Some(peer.ip()),
            "header ignored when not configured"
        );

        let trusted = config(&[("TRUSTED_CLIENT_IP_HEADER", "CF-Connecting-IP")]);
        assert_eq!(
            client_ip(&hdrs, &extensions, &trusted),
            Some("198.51.100.7".parse().unwrap())
        );
        let garbage = headers(&[("cf-connecting-ip", "not-an-ip")]);
        assert_eq!(client_ip(&garbage, &extensions, &trusted), Some(peer.ip()));
        assert_eq!(
            client_ip(&HeaderMap::new(), &Extensions::new(), &trusted),
            None
        );
    }

    #[test]
    fn client_hash_is_salted_and_short() {
        let ip: IpAddr = "192.0.2.1".parse().unwrap();
        let a = client_hash(Some(ip), b"secret-a");
        assert_eq!(a.len(), 12);
        assert!(a.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(a, client_hash(Some(ip), b"secret-a"));
        assert_ne!(a, client_hash(Some(ip), b"secret-b"));
        assert_ne!(
            a,
            client_hash(Some("192.0.2.2".parse().unwrap()), b"secret-a")
        );
        // SHA-256("192.0.2.1" ‖ "secret-a"), computed independently.
        let expected: String = Sha256::digest(b"192.0.2.1secret-a")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(a, expected[..12]);
        assert_eq!(client_hash(None, b"secret-a"), "unknown");
    }

    #[test]
    fn outcomes_have_the_documented_names() {
        let names: Vec<&str> = [
            Outcome::Ok,
            Outcome::Honeypot,
            Outcome::Invalid,
            Outcome::CaptchaWrong,
            Outcome::CaptchaInvalid,
            Outcome::CaptchaExpired,
            Outcome::NotifyFailed,
            Outcome::Forbidden,
            Outcome::Unsupported,
        ]
        .into_iter()
        .map(Outcome::as_str)
        .collect();
        assert_eq!(
            names,
            [
                "ok",
                "honeypot",
                "invalid",
                "captcha_wrong",
                "captcha_invalid",
                "captcha_expired",
                "notify_failed",
                "forbidden",
                "unsupported"
            ]
        );
    }
}
