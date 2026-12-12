//! Shared application state handed to every handler.

use std::sync::Arc;

use crate::config::Config;
use crate::content::Content;

/// State shared by all requests. Cheap to clone (everything is behind `Arc`).
#[derive(Debug, Clone)]
pub struct AppState {
    /// Validated runtime configuration.
    pub config: Arc<Config>,
    /// Validated site content, loaded once at startup.
    pub content: Arc<Content>,
}

impl AppState {
    /// Creates the state from a validated configuration and validated content.
    #[must_use]
    pub fn new(config: Config, content: Content) -> Self {
        Self {
            config: Arc::new(config),
            content: Arc::new(content),
        }
    }
}
