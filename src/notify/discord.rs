//! Discord webhook notifier (design §8.5).
//!
//! Same message as the original site's mailer (facts.md §Discord), made safe:
//! - `allowed_mentions: {"parse": []}` so `@everyone`, `@here`, user and role mentions stay plain text;
//! - control characters stripped (all of them from name/email, ASCII ones except `\n` from the body, `\r\n` → `\n`),
//!   so a name cannot add lines to the header;
//! - texts over Discord's 2000-character limit are split into several consecutive messages;
//! - strict timeouts, no redirects, no retries.
//!
//! Content is never logged; only status codes and chunk counts are.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use reqwest::{Client, Url, redirect};
use serde::Serialize;

use super::{ContactMessage, Notifier, NotifyError, NotifyFuture};
use crate::clock::{self, Clock};

/// `User-Agent` of outbound requests.
pub const USER_AGENT: &str = concat!("kozak-in/", env!("CARGO_PKG_VERSION"));
/// `username` the webhook posts as.
pub const BOT_USERNAME: &str = "kozak.in BOT";
/// Discord's limit on the `content` of one message, in characters.
pub const MAX_MESSAGE_CHARS: usize = 2000;
/// When splitting, a chunk ends after the last `\n` among its final this-many characters, if there is one.
pub const SPLIT_LOOKBACK_CHARS: usize = 200;
/// Overall timeout of one webhook request.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(5);
/// Timeout for establishing the connection.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// Posts contact messages to a Discord webhook.
pub struct DiscordNotifier {
    client: Client,
    /// Contains the webhook token: never logged (`Debug` redacts it, errors are stripped of URLs).
    webhook_url: Url,
    clock: Arc<dyn Clock>,
}

impl DiscordNotifier {
    /// Creates a notifier for `webhook_url`; message timestamps come from `clock`.
    ///
    /// # Errors
    /// [`NotifyError::Setup`] when the URL does not parse or the HTTP client cannot be built.
    pub fn new(webhook_url: &str, clock: Arc<dyn Clock>) -> Result<Self, NotifyError> {
        // The parse error does not echo the URL, so the token cannot end up in the message.
        let webhook_url = Url::parse(webhook_url)
            .map_err(|err| NotifyError::Setup(format!("invalid webhook URL: {err}")))?;
        let client = Client::builder()
            .user_agent(USER_AGENT)
            .timeout(REQUEST_TIMEOUT)
            .connect_timeout(CONNECT_TIMEOUT)
            .redirect(redirect::Policy::none())
            .build()
            .map_err(|err| NotifyError::Setup(describe(&err.without_url())))?;
        Ok(Self {
            client,
            webhook_url,
            clock,
        })
    }

    /// Posts the chunks in order; stops at the first failure.
    async fn send(&self, message: &ContactMessage) -> Result<(), NotifyError> {
        let chunks = split_message(&format_message(message, self.clock.as_ref()));
        let total = chunks.len();
        for (index, chunk) in chunks.iter().enumerate() {
            let payload = Payload {
                username: BOT_USERNAME,
                content: chunk,
                allowed_mentions: AllowedMentions { parse: [] },
            };
            let response = self
                .client
                .post(self.webhook_url.clone())
                .json(&payload)
                .send()
                .await
                .map_err(|err| {
                    let err = NotifyError::Transport(describe(&err.without_url()));
                    tracing::warn!(chunk = index + 1, chunks = total, error = %err, "Discord webhook request failed");
                    err
                })?;
            let status = response.status();
            if !status.is_success() {
                tracing::warn!(
                    chunk = index + 1,
                    chunks = total,
                    status = status.as_u16(),
                    "Discord webhook rejected the message"
                );
                return Err(NotifyError::Status {
                    status: status.as_u16(),
                });
            }
            tracing::debug!(
                chunk = index + 1,
                chunks = total,
                status = status.as_u16(),
                "Discord webhook accepted a chunk"
            );
        }
        tracing::info!(chunks = total, "contact message delivered to Discord");
        Ok(())
    }
}

impl Notifier for DiscordNotifier {
    fn name(&self) -> &'static str {
        "discord"
    }

    fn notify<'a>(&'a self, message: &'a ContactMessage) -> NotifyFuture<'a> {
        Box::pin(self.send(message))
    }
}

impl fmt::Debug for DiscordNotifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiscordNotifier")
            .field("webhook_url", &"[redacted]")
            .finish_non_exhaustive()
    }
}

/// JSON body of one webhook call.
#[derive(Debug, Serialize)]
struct Payload<'a> {
    username: &'static str,
    content: &'a str,
    allowed_mentions: AllowedMentions,
}

/// `{"parse": []}`: Discord resolves no mentions at all.
#[derive(Debug, Serialize)]
struct AllowedMentions {
    parse: [&'static str; 0],
}

/// The full Discord text: header with the Prague time, name, e-mail, then the body (all sanitised).
///
/// Trailing whitespace is trimmed, because Discord rejects a message that is blank once trimmed and a trailing
/// chunk could otherwise consist of newlines only.
#[must_use]
pub fn format_message(message: &ContactMessage, clock: &dyn Clock) -> String {
    let time = clock::prague()
        .to_datetime(clock.now())
        .strftime("%Y-%m-%d %H:%M");
    let text = format!(
        "__**NEW MESSAGE - {time}**__\n**Name:** {}\n**Email:** {}\n\n{}",
        strip_all_control(&message.name),
        strip_all_control(&message.email),
        clean_body(&message.content),
    );
    text.trim_end().to_owned()
}

/// Removes every control character (Unicode category Cc: C0, DEL, C1), including `\n` and `\t`.
#[must_use]
pub fn strip_all_control(value: &str) -> String {
    value.chars().filter(|c| !c.is_control()).collect()
}

/// Normalises `\r\n` to `\n`, then removes ASCII control characters except `\n` (lone `\r`, `\t`, NUL, DEL, …).
#[must_use]
pub fn clean_body(value: &str) -> String {
    value
        .replace("\r\n", "\n")
        .chars()
        .filter(|&c| c == '\n' || !c.is_ascii_control())
        .collect()
}

/// Splits `text` into consecutive chunks of at most [`MAX_MESSAGE_CHARS`] characters, on char boundaries.
///
/// A chunk ends right after the last `\n` within its final [`SPLIT_LOOKBACK_CHARS`] characters when there is one
/// (the `\n` stays at the end of that chunk), otherwise exactly at the limit. Concatenating the chunks gives `text`
/// back, except that chunks consisting of whitespace only are dropped (Discord rejects blank messages).
#[must_use]
pub fn split_message(text: &str) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut rest = text;
    // `nth(MAX)` exists exactly when `rest` is longer than MAX characters; it is the byte index where the
    // (MAX+1)-th character starts, i.e. the end of the longest allowed chunk.
    while let Some((limit, _)) = rest.char_indices().nth(MAX_MESSAGE_CHARS) {
        let window_start = rest
            .char_indices()
            .nth(MAX_MESSAGE_CHARS - SPLIT_LOOKBACK_CHARS)
            .map_or(0, |(i, _)| i);
        let cut = rest
            .get(window_start..limit)
            .and_then(|window| window.rfind('\n'))
            .map_or(limit, |i| window_start + i + 1);
        let (chunk, tail) = rest.split_at(cut);
        push_non_blank(&mut chunks, chunk);
        rest = tail;
    }
    push_non_blank(&mut chunks, rest);
    chunks
}

fn push_non_blank(chunks: &mut Vec<String>, chunk: &str) {
    if !chunk.trim().is_empty() {
        chunks.push(chunk.to_owned());
    }
}

/// One-line description of a reqwest error (already stripped of its URL) with its source chain.
fn describe(err: &reqwest::Error) -> String {
    let kind = if err.is_timeout() {
        "timeout"
    } else if err.is_connect() {
        "connect"
    } else {
        "request"
    };
    let mut out = format!("{kind}: {err}");
    let mut source = std::error::Error::source(err);
    while let Some(cause) = source {
        out.push_str(": ");
        out.push_str(&cause.to_string());
        source = cause.source();
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;
    use crate::clock::FixedClock;

    fn message(name: &str, email: &str, content: &str) -> ContactMessage {
        ContactMessage {
            name: name.to_owned(),
            email: email.to_owned(),
            content: content.to_owned(),
        }
    }

    fn clock(now: &str) -> FixedClock {
        FixedClock::new(now.parse().unwrap())
    }

    #[test]
    fn formats_like_the_original_mailer_in_prague_time() {
        let text = format_message(
            &message("Jan", "jan@example.com", "Hello there"),
            &clock("2026-12-10T14:05:00Z"),
        );
        assert_eq!(
            text,
            "__**NEW MESSAGE - 2026-12-10 15:05**__\n**Name:** Jan\n**Email:** jan@example.com\n\nHello there"
        );
        // Summer time: UTC+2.
        let text = format_message(&message("a", "b", "c"), &clock("2026-07-01T21:59:59Z"));
        assert!(text.starts_with("__**NEW MESSAGE - 2026-07-01 23:59**__\n"));
    }

    #[test]
    fn strips_control_characters() {
        assert_eq!(strip_all_control("a\nb\u{0007}c"), "abc");
        assert_eq!(strip_all_control("x\r\ty\u{007f}\u{0085}z"), "xyz");
        assert_eq!(strip_all_control("Žluťoučký kůň"), "Žluťoučký kůň");
        assert_eq!(clean_body("a\r\nb\u{0000}c\rd\te\u{007f}f\n"), "a\nbcdef\n");
        // Non-ASCII control characters are left in the body (design: ASCII only).
        assert_eq!(clean_body("a\u{0085}b"), "a\u{0085}b");
    }

    #[test]
    fn name_cannot_inject_header_lines() {
        let text = format_message(
            &message("Eve\n**Email:** fake", "e@x.cz", "hi"),
            &clock("2026-12-10T14:05:00Z"),
        );
        assert_eq!(
            text.lines().filter(|l| l.starts_with("**Email:**")).count(),
            1
        );
    }

    #[test]
    fn trailing_whitespace_is_trimmed() {
        let text = format_message(
            &message("a", "b", "hi\n\n  \n"),
            &clock("2026-12-10T14:05:00Z"),
        );
        assert!(text.ends_with("\n\nhi"));
    }

    #[test]
    fn short_text_is_one_chunk() {
        assert_eq!(split_message("hello"), vec!["hello".to_owned()]);
        let exact = "x".repeat(MAX_MESSAGE_CHARS);
        assert_eq!(split_message(&exact), vec![exact.clone()]);
    }

    #[test]
    fn long_text_without_newlines_is_cut_at_the_limit() {
        let text = "x".repeat(MAX_MESSAGE_CHARS * 2 + 1);
        let chunks = split_message(&text);
        let lens: Vec<usize> = chunks.iter().map(|c| c.chars().count()).collect();
        assert_eq!(lens, vec![2000, 2000, 1]);
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn prefers_a_newline_in_the_last_200_chars() {
        // Newline at char index 1899 (inside the window [1800, 2000)): the first chunk ends right after it.
        let text = format!("{}\n{}", "a".repeat(1899), "b".repeat(500));
        let chunks = split_message(&text);
        assert_eq!(chunks.len(), 2);
        assert_eq!(chunks[0], format!("{}\n", "a".repeat(1899)));
        assert_eq!(chunks.concat(), text);

        // Newline at index 1700 (before the window): ignored, hard cut at 2000.
        let text = format!("{}\n{}", "a".repeat(1700), "b".repeat(500));
        let chunks = split_message(&text);
        assert_eq!(chunks[0].chars().count(), 2000);
        assert_eq!(chunks.concat(), text);

        // The last newline in the window wins.
        let text = format!(
            "{}\n{}\n{}",
            "a".repeat(1850),
            "b".repeat(100),
            "c".repeat(300)
        );
        let chunks = split_message(&text);
        assert_eq!(chunks[0].chars().count(), 1952);
        assert!(chunks[0].ends_with("b\n"));
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn splits_on_char_boundaries_with_multibyte_text() {
        let text = "ž🦀".repeat(1500); // 3000 chars, 2 and 4 bytes each
        let chunks = split_message(&text);
        assert!(
            chunks
                .iter()
                .all(|c| c.chars().count() <= MAX_MESSAGE_CHARS)
        );
        assert_eq!(chunks[0].chars().count(), 2000);
        assert_eq!(chunks.concat(), text);
    }

    #[test]
    fn blank_chunks_are_dropped() {
        let text = format!("{}{}", "a".repeat(2000), " ".repeat(10));
        assert_eq!(split_message(&text), vec!["a".repeat(2000)]);
    }

    #[test]
    fn payload_disables_all_mentions() {
        let payload = Payload {
            username: BOT_USERNAME,
            content: "@everyone",
            allowed_mentions: AllowedMentions { parse: [] },
        };
        let json = serde_json::to_string(&payload).unwrap();
        assert_eq!(
            json,
            r#"{"username":"kozak.in BOT","content":"@everyone","allowed_mentions":{"parse":[]}}"#
        );
    }

    #[test]
    fn debug_redacts_the_webhook_url() {
        let notifier = DiscordNotifier::new(
            "https://discord.invalid/api/webhooks/1/test-token",
            Arc::new(clock("2026-12-10T14:05:00Z")),
        )
        .unwrap();
        let debug = format!("{notifier:?}");
        assert!(!debug.contains("test-token"), "{debug}");
    }

    #[test]
    fn invalid_url_error_does_not_echo_the_url() {
        let err = DiscordNotifier::new(
            "not a url test-token",
            Arc::new(clock("2026-12-10T14:05:00Z")),
        )
        .unwrap_err();
        assert!(matches!(err, NotifyError::Setup(_)));
        assert!(!err.to_string().contains("test-token"));
    }

    #[test]
    fn user_agent_carries_the_crate_version() {
        assert_eq!(
            USER_AGENT,
            format!("kozak-in/{}", env!("CARGO_PKG_VERSION"))
        );
    }
}
