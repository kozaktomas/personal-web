//! kozak.in: the personal website of Tomáš Kozák, served by a single axum application.
//!
//! The binding design contract is `docs/rewrite/design.md`.

#![forbid(unsafe_code)]

pub mod config;
pub mod routes;
pub mod state;
pub mod telemetry;

use axum::Router;

pub use crate::state::AppState;

/// Builds the complete HTTP application for the given state.
pub fn build_app(state: AppState) -> Router {
    routes::router(state)
}
