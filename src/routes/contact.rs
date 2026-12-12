//! The contact page (design §6): `GET /contact` renders the form with a fresh signed captcha challenge, whose
//! integral is server-side MathML (`templates/partials/integral.html`); `POST /contact` (a form post without
//! JavaScript) redirects back, because the contact API is JSON only (design §7) and the frontend intercepts submit.

use askama::Template;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use crate::domain::captcha::{Challenge, random_challenge};
use crate::error::AppError;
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
