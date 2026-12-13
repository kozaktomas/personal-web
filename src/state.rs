//! Shared application state handed to every handler.

use std::fmt;
use std::sync::Arc;

use crate::clock::{Clock, SystemClock};
use crate::config::Config;
use crate::content::Content;
use crate::domain::token::CaptchaSigner;
use crate::notify::{self, Notifier};
use crate::ratelimit::RateLimits;

/// State shared by all requests. Cheap to clone (everything is behind `Arc`).
#[derive(Clone)]
pub struct AppState {
    /// Validated runtime configuration.
    pub config: Arc<Config>,
    /// Validated site content, loaded once at startup.
    pub content: Arc<Content>,
    /// Source of the current time (age, footer year; tests inject a fixed clock).
    pub clock: Arc<dyn Clock>,
    /// Issues and verifies captcha tokens (keyed with `CAPTCHA_SECRET`, with its replay cache, on `clock`).
    pub captcha: Arc<CaptchaSigner>,
    /// Delivers contact messages: Discord when `DISCORD_WEBHOOK_URL` is set, else the log notifier
    /// ([`notify::from_config`]); tests inject `CapturingNotifier` with [`AppState::with_notifier`].
    pub notifier: Arc<dyn Notifier>,
    /// Contact API rate limits (per client IP and global, design §8.3), on `clock`.
    pub rate_limits: Arc<RateLimits>,
}

impl AppState {
    /// Creates the state from a validated configuration and validated content, with the system clock.
    #[must_use]
    pub fn new(config: Config, content: Content) -> Self {
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let captcha = Arc::new(CaptchaSigner::new(
            config.captcha_secret.expose(),
            Arc::clone(&clock),
        ));
        let notifier = notify::from_config(&config, Arc::clone(&clock));
        let rate_limits = Arc::new(RateLimits::new(&clock));
        Self {
            config: Arc::new(config),
            content: Arc::new(content),
            clock,
            captcha,
            notifier,
            rate_limits,
        }
    }

    /// Replaces the clock (tests use [`crate::clock::FixedClock`]). The captcha signer is rebuilt on the new clock
    /// (with an empty replay cache), and so are the rate limiters (empty), so token expiry and rate-limit windows
    /// follow the same time as everything else. The notifier is
    /// rebuilt from the configuration on the new clock too (Discord timestamps), which replaces one set with
    /// [`AppState::with_notifier`] — call `with_notifier` after `with_clock`.
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.captcha = Arc::new(CaptchaSigner::new(
            self.config.captcha_secret.expose(),
            Arc::clone(&clock),
        ));
        self.notifier = notify::from_config(&self.config, Arc::clone(&clock));
        self.rate_limits = Arc::new(RateLimits::new(&clock));
        self.clock = clock;
        self
    }

    /// Replaces the notifier (tests use `CapturingNotifier`, feature `test-util`).
    #[must_use]
    pub fn with_notifier(mut self, notifier: Arc<dyn Notifier>) -> Self {
        self.notifier = notifier;
        self
    }
}

impl fmt::Debug for AppState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AppState")
            .field("config", &self.config)
            .field("content", &self.content)
            .field("clock", &format_args!("{}", self.clock.now()))
            .field("captcha", &self.captcha)
            .field("notifier", &self.notifier.name())
            .field("rate_limits", &self.rate_limits)
            .finish()
    }
}
