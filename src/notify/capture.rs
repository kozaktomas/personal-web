//! Test notifier (cfg `test` or cargo feature `test-util`): records messages and can be switched to fail.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::{ContactMessage, Notifier, NotifyError, NotifyFuture};

/// Stores every delivered message; while failing, rejects messages with [`NotifyError::Unavailable`] and does not
/// store them.
#[derive(Debug, Default)]
pub struct CapturingNotifier {
    messages: Mutex<Vec<ContactMessage>>,
    failing: AtomicBool,
}

impl CapturingNotifier {
    /// An empty notifier that succeeds.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty notifier that fails every message.
    #[must_use]
    pub fn failing() -> Self {
        let notifier = Self::default();
        notifier.set_failing(true);
        notifier
    }

    /// Switches between failing and succeeding.
    pub fn set_failing(&self, failing: bool) {
        self.failing.store(failing, Ordering::SeqCst);
    }

    /// The messages delivered so far, oldest first.
    #[must_use]
    pub fn messages(&self) -> Vec<ContactMessage> {
        self.messages
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Notifier for CapturingNotifier {
    fn name(&self) -> &'static str {
        "capturing"
    }

    fn notify<'a>(&'a self, message: &'a ContactMessage) -> NotifyFuture<'a> {
        Box::pin(async move {
            if self.failing.load(Ordering::SeqCst) {
                return Err(NotifyError::Unavailable(
                    "capturing notifier is set to fail",
                ));
            }
            self.messages
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(message.clone());
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[tokio::test]
    async fn records_and_fails_on_demand() {
        let message = ContactMessage {
            name: "Jan".to_owned(),
            email: "jan@example.com".to_owned(),
            content: "Hello there".to_owned(),
        };
        let notifier = CapturingNotifier::new();
        notifier.notify(&message).await.unwrap();
        notifier.set_failing(true);
        assert!(notifier.notify(&message).await.is_err());
        notifier.set_failing(false);
        notifier.notify(&message).await.unwrap();
        assert_eq!(notifier.messages(), vec![message.clone(), message]);
        assert!(
            CapturingNotifier::failing()
                .notify(&ContactMessage {
                    name: String::new(),
                    email: String::new(),
                    content: String::new(),
                })
                .await
                .is_err()
        );
    }
}
