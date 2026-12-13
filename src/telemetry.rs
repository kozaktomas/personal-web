//! Structured logging and Prometheus metrics.
//!
//! **Logging**: one JSON object per line on stdout, filtered by `RUST_LOG` (default `info`).
//!
//! Every event carries the top-level field `"log_app":"kozak_in"`. It is a **custom field injected by the
//! formatter** ([`WithLogApp`]), not a root span: a root span would only cover code running inside it (not
//! spawned tasks or library threads) and tracing-subscriber nests span fields under `"span"`, while log
//! shipping expects `log_app` at the top level of every line.

use std::fmt;
use std::sync::OnceLock;

use metrics_exporter_prometheus::{Matcher, PrometheusBuilder, PrometheusHandle};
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

/// Counter `http_requests_total{method,route,status}`.
pub const HTTP_REQUESTS_TOTAL: &str = "http_requests_total";
/// Histogram `http_request_duration_seconds{method,route}`.
pub const HTTP_REQUEST_DURATION_SECONDS: &str = "http_request_duration_seconds";
/// Counter `contact_submissions_total{result}` (results as in the contact log line, incl. `rate_limited`).
pub const CONTACT_SUBMISSIONS_TOTAL: &str = "contact_submissions_total";
/// Gauge `build_info{version}`, always 1.
pub const BUILD_INFO: &str = "build_info";
/// Version reported by `build_info`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Bucket upper bounds of `http_request_duration_seconds` (the request timeout is 10 s).
pub const DURATION_BUCKETS: [f64; 12] = [
    0.001, 0.0025, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 10.0,
];

/// The process-wide Prometheus handle; the recorder is installed on first use.
static METRICS: OnceLock<PrometheusHandle> = OnceLock::new();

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

/// The Prometheus handle that renders the metrics. The first call installs the global `metrics` recorder (once per
/// process, so building many apps in tests is fine) and sets `build_info`.
pub fn metrics_handle() -> PrometheusHandle {
    METRICS.get_or_init(install_metrics).clone()
}

/// Builds the recorder, installs it globally and returns its handle.
fn install_metrics() -> PrometheusHandle {
    let builder = PrometheusBuilder::new()
        .set_buckets_for_metric(
            Matcher::Full(HTTP_REQUEST_DURATION_SECONDS.to_owned()),
            &DURATION_BUCKETS,
        )
        .unwrap_or_else(|err| {
            // Only fails for empty buckets; the constant is not empty. Without buckets it renders as a summary.
            tracing::error!(error = %err, "invalid histogram buckets");
            PrometheusBuilder::new()
        });
    let recorder = builder.build_recorder();
    let handle = recorder.handle();
    if let Err(err) = metrics::set_global_recorder(recorder) {
        // Another recorder was installed first (not done anywhere in this crate); `/metrics` then stays empty.
        tracing::error!(error = %err, "cannot install the metrics recorder");
    }
    metrics::describe_counter!(
        HTTP_REQUESTS_TOTAL,
        "HTTP requests by method, route and status."
    );
    metrics::describe_histogram!(
        HTTP_REQUEST_DURATION_SECONDS,
        metrics::Unit::Seconds,
        "Time to produce the HTTP response."
    );
    metrics::describe_counter!(
        CONTACT_SUBMISSIONS_TOTAL,
        "Contact API submissions by result."
    );
    metrics::describe_gauge!(BUILD_INFO, "Build information, always 1.");
    metrics::gauge!(BUILD_INFO, "version" => VERSION).set(1.0);
    handle
}

/// Counts one contact API submission with its `result` (the `result` field of the contact log line).
pub fn record_contact_submission(result: &'static str) {
    metrics::counter!(CONTACT_SUBMISSIONS_TOTAL, "result" => result).increment(1);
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
    fn metrics_handle_renders_build_info_and_contact_submissions() {
        let handle = metrics_handle();
        // A second call returns a handle of the same recorder (no double install).
        let again = metrics_handle();
        record_contact_submission("ok");
        let text = again.render();
        assert!(
            text.contains(&format!("build_info{{version=\"{VERSION}\"}} 1")),
            "{text}"
        );
        assert!(
            text.contains("contact_submissions_total{result=\"ok\"}"),
            "{text}"
        );
        assert!(handle.render().contains("build_info"));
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
