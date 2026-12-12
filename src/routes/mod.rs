//! Router assembly: every route of the public listener is registered here.

pub mod health;

use axum::Router;
use axum::http::{StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;

use crate::state::AppState;

/// Content type of plain-text responses.
pub(crate) const TEXT_PLAIN: &str = "text/plain; charset=utf-8";

/// Assembles all routes with the shared state.
pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(health::healthz))
        .fallback(not_found)
        .with_state(state)
}

/// Fallback for unknown paths. Plain text for now; replaced by the HTML error page (design §6.1) later.
async fn not_found() -> impl IntoResponse {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, TEXT_PLAIN)],
        "Not found",
    )
}
