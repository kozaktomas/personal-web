//! Structured logging: one JSON object per line on stdout, filtered by `RUST_LOG` (default `info`).
//!
//! Every event carries the top-level field `"log_app":"kozak_in"`. It is a **custom field injected by the
//! formatter** ([`WithLogApp`]), not a root span: a root span would only cover code running inside it (not
//! spawned tasks or library threads) and tracing-subscriber nests span fields under `"span"`, while log
//! shipping expects `log_app` at the top level of every line.

use std::fmt;

use tracing::{Event, Subscriber};
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::format::{Format, Json, JsonFields, Writer};
use tracing_subscriber::fmt::{FmtContext, FormatEvent, FormatFields, MakeWriter};
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::util::SubscriberInitExt;

/// Value of the `log_app` field on every log line.
pub const LOG_APP: &str = "kozak_in";

/// Default filter when `RUST_LOG` is unset or invalid.
const DEFAULT_FILTER: &str = "info";

/// Installs the global JSON subscriber writing to stdout. Safe to call more than once (later calls are no-ops).
pub fn init() {
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(DEFAULT_FILTER));
    // An error here only means a subscriber is already installed (e.g. in tests), which is fine.
    let _ = subscriber(filter, std::io::stdout).try_init();
}

/// Builds the JSON subscriber for the given filter and writer (exposed separately for tests).
pub fn subscriber<W>(
    filter: EnvFilter,
    writer: W,
) -> tracing_subscriber::FmtSubscriber<JsonFields, WithLogApp<Format<Json>>, EnvFilter, W>
where
    W: for<'a> MakeWriter<'a> + Send + Sync + 'static,
{
    let format = tracing_subscriber::fmt::format()
        .json()
        .flatten_event(true)
        .with_current_span(true)
        .with_span_list(false)
        .with_target(true);
    tracing_subscriber::fmt()
        .fmt_fields(JsonFields::new())
        .event_format(WithLogApp(format))
        .with_env_filter(filter)
        .with_writer(writer)
        .finish()
}

/// Event formatter that prepends `"log_app":"kozak_in"` to the JSON object produced by the inner formatter.
#[derive(Debug, Clone)]
pub struct WithLogApp<F>(F);

impl<S, N, F> FormatEvent<S, N> for WithLogApp<F>
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    N: for<'a> FormatFields<'a> + 'static,
    F: FormatEvent<S, N>,
{
    fn format_event(
        &self,
        ctx: &FmtContext<'_, S, N>,
        mut writer: Writer<'_>,
        event: &Event<'_>,
    ) -> fmt::Result {
        let mut line = String::new();
        self.0.format_event(ctx, Writer::new(&mut line), event)?;
        match line.strip_prefix('{') {
            Some(rest) if rest.starts_with('}') => {
                write!(writer, "{{\"log_app\":\"{LOG_APP}\"{rest}")
            }
            Some(rest) => write!(writer, "{{\"log_app\":\"{LOG_APP}\",{rest}"),
            // Not a JSON object: pass through unchanged rather than emit broken JSON.
            None => writer.write_str(&line),
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use std::io;
    use std::sync::{Arc, Mutex};

    use super::*;

    #[derive(Clone, Default)]
    struct Buffer(Arc<Mutex<Vec<u8>>>);

    impl io::Write for Buffer {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    impl<'a> MakeWriter<'a> for Buffer {
        type Writer = Buffer;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    fn capture(filter: &str, emit: impl FnOnce()) -> String {
        let buffer = Buffer::default();
        let subscriber = subscriber(EnvFilter::new(filter), buffer.clone());
        tracing::subscriber::with_default(subscriber, emit);
        String::from_utf8(buffer.0.lock().unwrap().clone()).unwrap()
    }

    #[test]
    fn every_line_is_json_with_log_app_first() {
        let out = capture("info", || {
            tracing::info!(addr = "127.0.0.1:8080", "listening");
            let span = tracing::info_span!("request", request_id = "abc-123");
            let _guard = span.enter();
            tracing::warn!("inside span");
        });
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2, "{out}");
        for line in &lines {
            assert!(
                line.starts_with("{\"log_app\":\"kozak_in\",\"timestamp\":"),
                "{line}"
            );
            assert!(line.ends_with('}'), "{line}");
        }
        assert!(
            lines[0].contains("\"message\":\"listening\""),
            "{}",
            lines[0]
        );
        assert!(
            lines[0].contains("\"addr\":\"127.0.0.1:8080\""),
            "{}",
            lines[0]
        );
        assert!(
            lines[1].contains("\"request_id\":\"abc-123\""),
            "{}",
            lines[1]
        );
    }

    #[test]
    fn filter_drops_lower_levels() {
        let out = capture("warn", || {
            tracing::info!("hidden");
            tracing::error!("shown");
        });
        assert!(!out.contains("hidden"), "{out}");
        assert!(out.contains("shown"), "{out}");
    }
}
