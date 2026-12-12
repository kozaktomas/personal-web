//! Development notifier used when `DISCORD_WEBHOOK_URL` is not set: logs that a message arrived, never what it says.

use super::{ContactMessage, Notifier, NotifyFuture};

/// Logs the lengths of each contact message and reports success.
#[derive(Debug, Clone, Copy, Default)]
pub struct LogNotifier;

impl Notifier for LogNotifier {
    fn name(&self) -> &'static str {
        "log"
    }

    fn notify<'a>(&'a self, message: &'a ContactMessage) -> NotifyFuture<'a> {
        Box::pin(async move {
            tracing::info!(
                name_len = message.name.chars().count(),
                email_len = message.email.chars().count(),
                content_len = message.content.chars().count(),
                "contact message received (log notifier, not delivered anywhere)"
            );
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[tokio::test]
    async fn always_succeeds() {
        let message = ContactMessage {
            name: "Jan".to_owned(),
            email: "jan@example.com".to_owned(),
            content: "Hello there".to_owned(),
        };
        assert_eq!(LogNotifier.notify(&message).await, Ok(()));
        assert_eq!(LogNotifier.name(), "log");
    }
}
