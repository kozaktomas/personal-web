//! Shared application state handed to every handler.

use std::fmt;
use std::sync::Arc;

use crate::clock::{Clock, SystemClock};
use crate::config::Config;
use crate::content::Content;

/// State shared by all requests. Cheap to clone (everything is behind `Arc`).
#[derive(Clone)]
pub struct AppState {
    /// Validated runtime configuration.
    pub config: Arc<Config>,
    /// Validated site content, loaded once at startup.
    pub content: Arc<Content>,
    /// Source of the current time (age, footer year; tests inject a fixed clock).
    pub clock: Arc<dyn Clock>,
}

impl AppState {
    /// Creates the state from a validated configuration and validated content, with the system clock.
    #[must_use]
    pub fn new(config: Config, content: Content) -> Self {
        Self {
            config: Arc::new(config),
            content: Arc::new(content),
            clock: Arc::new(SystemClock),
        }
    }

    /// Replaces the clock (tests use [`crate::clock::FixedClock`]).
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }
}

impl fmt::Debug for AppState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppState")
            .field("config", &self.config)
            .field("content", &self.content)
            .field("clock", &format_args!("{}", self.clock.now()))
            .finish()
    }
}
