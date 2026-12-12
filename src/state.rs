//! Shared application state handed to every handler.

use std::sync::Arc;

use crate::config::Config;

/// State shared by all requests. Cheap to clone (everything is behind `Arc`).
#[derive(Debug, Clone)]
pub struct AppState {
    /// Validated runtime configuration.
    pub config: Arc<Config>,
}

impl AppState {
    /// Creates the state from a validated configuration.
    #[must_use]
    pub fn new(config: Config) -> Self {
        Self {
            config: Arc::new(config),
        }
    }
}
