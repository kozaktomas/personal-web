//! HTML pages (design §6): About me (`/`), Resumé (`/resume`), My setup (`/my-setup`), Talks (`/talks`) and the
//! redirects `/speeches` → `/talks` and page path with a trailing slash → the path without it. The contact page
//! lives in [`crate::routes::contact`].

use askama::Template;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};

use crate::content::Content;
use crate::error::AppError;
use crate::state::AppState;
use crate::templates::{self, Layout, Page, filters};

/// Page paths that answer a trailing-slash variant (`/resume/`) with `301` to the path without it.
pub const TRAILING_SLASH_PATHS: [&str; 5] =
    ["/resume", "/contact", "/my-setup", "/talks", "/speeches"];

/// `templates/pages/home.html`.
#[derive(Debug, Template)]
#[template(path = "pages/home.html")]
struct HomePage {
    layout: Layout,
}

/// `templates/pages/resume.html` (+ `partials/skill_bar.html`), rendered from [`Content`].
#[derive(Debug, Template)]
#[template(path = "pages/resume.html")]
struct ResumePage<'a> {
    layout: Layout,
    content: &'a Content,
}

/// `templates/pages/my_setup.html`.
#[derive(Debug, Template)]
#[template(path = "pages/my_setup.html")]
struct MySetupPage {
    layout: Layout,
}

/// `templates/pages/talks.html`, rendered from [`Content`].
#[derive(Debug, Template)]
#[template(path = "pages/talks.html")]
struct TalksPage<'a> {
    layout: Layout,
    content: &'a Content,
}

/// `GET /`: About me.
///
/// # Errors
///
/// [`AppError::Internal`] when the template fails to render.
pub async fn home(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    templates::render(&HomePage {
        layout: Layout::new(Page::Home, state.clock.as_ref()),
    })
}

/// `GET /resume`: Resumé (jobs, schools, skills and projects from `content/*.toml`).
///
/// # Errors
///
/// [`AppError::Internal`] when the template fails to render.
pub async fn resume(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    templates::render(&ResumePage {
        layout: Layout::new(Page::Resume, state.clock.as_ref()),
        content: &state.content,
    })
}

/// `GET /my-setup`: My setup.
///
/// # Errors
///
/// [`AppError::Internal`] when the template fails to render.
pub async fn my_setup(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    templates::render(&MySetupPage {
        layout: Layout::new(Page::MySetup, state.clock.as_ref()),
    })
}

/// `GET /talks`: Talks (from `content/talks.toml`).
///
/// # Errors
///
/// [`AppError::Internal`] when the template fails to render.
pub async fn talks(State(state): State<AppState>) -> Result<Html<String>, AppError> {
    templates::render(&TalksPage {
        layout: Layout::new(Page::Talks, state.clock.as_ref()),
        content: &state.content,
    })
}

/// `GET /speeches`: `301` → `/talks` (the old URL of the talks page).
pub async fn speeches() -> Response {
    moved_permanently("/talks")
}

/// `301 Moved Permanently` with `Location: location` (axum's `Redirect::permanent` is a `308`).
#[must_use]
pub fn moved_permanently(location: &'static str) -> Response {
    (
        StatusCode::MOVED_PERMANENTLY,
        [(header::LOCATION, location)],
    )
        .into_response()
}
