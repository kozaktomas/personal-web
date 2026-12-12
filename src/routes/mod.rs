//! Router assembly: every route of the public listener is registered here.

pub mod assets;
pub mod contact;
pub mod health;
pub mod pages;
pub mod seo;

use axum::Router;
use axum::http::{StatusCode, Uri};
use axum::response::Response;
use axum::routing::{get, post};

use crate::error::{api_not_found, error_page};
use crate::state::AppState;

/// Content type of plain-text responses.
pub(crate) const TEXT_PLAIN: &str = "text/plain; charset=utf-8";

/// Assembles all routes with the shared state.
pub fn router(state: AppState) -> Router {
    let mut router = Router::new()
        .route("/", get(pages::home))
        .route("/resume", get(pages::resume))
        .route("/contact", get(contact::page).post(contact::form_post))
        .route("/api/v1/contact", post(contact::api))
        .route("/my-setup", get(pages::my_setup))
        .route("/talks", get(pages::talks))
        .route("/speeches", get(pages::speeches))
        .route("/sitemap.xml", get(seo::sitemap))
        .route("/robots.txt", get(seo::robots))
        .route("/healthz", get(health::healthz))
        .route("/assets/{*path}", get(assets::asset))
        .route("/files/{name}", get(assets::file))
        .route("/favicon.ico", get(assets::favicon));
    for path in pages::TRAILING_SLASH_PATHS {
        router = router.route(
            &format!("{path}/"),
            get(move || async move { pages::moved_permanently(path) }),
        );
    }
    router.fallback(fallback).with_state(state)
}

/// Fallback for unknown paths: JSON 404 under `/api`, the HTML 404 page elsewhere.
async fn fallback(uri: Uri) -> Response {
    let path = uri.path();
    if path == "/api" || path.starts_with("/api/") {
        api_not_found()
    } else {
        not_found_response()
    }
}

/// The HTML 404 page, shared by the fallback and the asset handlers.
pub(crate) fn not_found_response() -> Response {
    error_page(StatusCode::NOT_FOUND)
}
