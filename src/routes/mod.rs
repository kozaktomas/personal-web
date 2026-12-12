//! Router assembly: every route of the public listener is registered here.

pub mod assets;
pub mod health;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;

use crate::state::AppState;

/// Content type of plain-text responses.
pub(crate) const TEXT_PLAIN: &str = "text/plain; charset=utf-8";

/// Assembles all routes with the shared state.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(health::healthz))
        .route("/assets/{*path}", get(assets::asset))
        .route("/files/{name}", get(assets::file))
        .route("/favicon.ico", get(assets::favicon))
        .fallback(not_found)
        .with_state(state)
}

/// Fallback for unknown paths.
async fn not_found() -> Response {
    not_found_response()
}

/// The 404 response shared by the fallback and the asset handlers. Plain text for now; replaced by the HTML error
/// page (design §6.1) later.
pub(crate) fn not_found_response() -> Response {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, TEXT_PLAIN)],
        "Not found",
    )
        .into_response()
}
