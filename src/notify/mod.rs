//! Delivery of contact-form messages to Tomáš (design §8.5).
//!
//! Handlers only see [`Notifier`] behind `Arc<dyn Notifier>` (in [`crate::AppState`]), so a channel can be swapped
//! or added without touching them:
//!
//! - [`DiscordNotifier`] — production: Discord webhook with safe payloads;
//! - [`LogNotifier`] — development without `DISCORD_WEBHOOK_URL`: logs lengths only;
//! - `CapturingNotifier` — tests (cfg `test` or cargo feature `test-util`): stores messages, can be told to fail.
//!
//! # Why a boxed future
//!
//! `async fn` in traits is not dyn-compatible, and the notifier must be usable as `Arc<dyn Notifier>`. The trait
//! therefore returns a [`NotifyFuture`] (a pinned, boxed, `Send` future) that implementations build with
//! `Box::pin(async move { … })`. One allocation per contact message is irrelevant here, and it avoids the
//! `async-trait` macro dependency.

pub mod discord;
pub mod log;

#[cfg(any(test, feature = "test-util"))]
pub mod capture;

use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crate::clock::Clock;
use crate::config::Config;

#[cfg(any(test, feature = "test-util"))]
pub use capture::CapturingNotifier;
pub use discord::DiscordNotifier;
pub use log::LogNotifier;

/// A validated contact-form message.
///
/// `Debug` prints lengths only, so an accidental `?message` in a log line never leaks what a visitor wrote.
#[derive(Clone, PartialEq, Eq)]
pub struct ContactMessage {
    /// Sender's name as entered.
    pub name: String,
    /// Sender's e-mail address as entered.
    pub email: String,
    /// Message body.
    pub content: String,
}

impl fmt::Debug for ContactMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContactMessage")
            .field("name_len", &self.name.chars().count())
            .field("email_len", &self.email.chars().count())
            .field("content_len", &self.content.chars().count())
            .finish()
    }
}

/// Why a message could not be delivered. No variant contains the webhook URL (it carries a token) or message
/// content.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NotifyError {
    /// The channel could not be set up (HTTP client or webhook URL invalid).
    #[error("notifier could not be set up: {0}")]
    Setup(String),
    /// The request did not complete: connect error, timeout, broken connection.
    #[error("notification request failed: {0}")]
    Transport(String),
    /// The channel answered with a non-2xx status (redirects are not followed and count as failures too).
    #[error("notification channel answered with HTTP {status}")]
    Status {
        /// HTTP status code.
        status: u16,
    },
    /// The channel is not available (setup failed at startup, or a test notifier was told to fail).
    #[error("notification channel unavailable: {0}")]
    Unavailable(&'static str),
}

/// Future returned by [`Notifier::notify`].
pub type NotifyFuture<'a> = Pin<Box<dyn Future<Output = Result<(), NotifyError>> + Send + 'a>>;

/// A channel that delivers contact messages. Dyn-compatible: use it as `Arc<dyn Notifier>`.
pub trait Notifier: Send + Sync {
    /// Short name of the channel for logs and `Debug` (`"discord"`, `"log"`, …).
    fn name(&self) -> &'static str;

    /// Delivers `message`. Resolves once the channel accepted it, or with the first error (no retries).
    fn notify<'a>(&'a self, message: &'a ContactMessage) -> NotifyFuture<'a>;
}

/// The notifier the configuration asks for: [`DiscordNotifier`] when `DISCORD_WEBHOOK_URL` is set, otherwise
/// [`LogNotifier`] (only possible in development; production config requires the webhook).
///
/// Infallible so [`crate::AppState::new`] stays infallible: if the Discord HTTP client cannot be built (practically
/// impossible — it only fails when the TLS backend cannot initialise), the error is logged and every message fails
/// with [`NotifyError::Unavailable`], so visitors get the "could not send" error instead of a silent drop.
#[must_use]
pub fn from_config(config: &Config, clock: Arc<dyn Clock>) -> Arc<dyn Notifier> {
    match &config.discord_webhook_url {
        Some(url) => match DiscordNotifier::new(url.expose(), clock) {
            Ok(notifier) => Arc::new(notifier),
            Err(err) => {
                tracing::error!(error = %err, "cannot set up the Discord notifier, contact messages will fail");
                Arc::new(UnavailableNotifier)
            }
        },
        None => Arc::new(LogNotifier),
    }
}

/// Fallback when the configured channel could not be set up: every message fails.
#[derive(Debug, Clone, Copy)]
struct UnavailableNotifier;

impl Notifier for UnavailableNotifier {
    fn name(&self) -> &'static str {
        "unavailable"
    }

    fn notify<'a>(&'a self, _message: &'a ContactMessage) -> NotifyFuture<'a> {
        Box::pin(async {
            Err(NotifyError::Unavailable(
                "the notifier could not be set up at startup",
            ))
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::collections::HashMap;

    use super::*;
    use crate::clock::SystemClock;

    fn config(vars: &[(&str, &str)]) -> Config {
        let vars: HashMap<String, String> = vars
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        Config::from_map(&vars).unwrap()
    }

    #[test]
    fn debug_prints_lengths_only() {
        let message = ContactMessage {
            name: "Jan".to_owned(),
            email: "jan@example.com".to_owned(),
            content: "secret plans".to_owned(),
        };
        let debug = format!("{message:?}");
        assert_eq!(
            debug,
            "ContactMessage { name_len: 3, email_len: 15, content_len: 12 }"
        );
    }

    #[test]
    fn config_with_webhook_selects_discord() {
        let config = config(&[
            ("CAPTCHA_SECRET", "test-secret-0123456789abcdefghijklmnop"),
            (
                "DISCORD_WEBHOOK_URL",
                "https://discord.invalid/api/webhooks/1/test-token",
            ),
        ]);
        assert_eq!(
            from_config(&config, Arc::new(SystemClock)).name(),
            "discord"
        );
    }

    #[test]
    fn development_without_webhook_selects_log() {
        let config = config(&[("APP_ENV", "development")]);
        assert_eq!(from_config(&config, Arc::new(SystemClock)).name(), "log");
    }

    #[tokio::test]
    async fn unavailable_notifier_always_fails() {
        let message = ContactMessage {
            name: String::new(),
            email: String::new(),
            content: String::new(),
        };
        let notifier: Arc<dyn Notifier> = Arc::new(UnavailableNotifier);
        assert!(matches!(
            notifier.notify(&message).await,
            Err(NotifyError::Unavailable(_))
        ));
    }
}
