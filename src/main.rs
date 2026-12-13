//! `kozak-in` binary.
//!
//! Subcommands (first argument):
//! - none or `serve`: run the web server (`LISTEN_ADDR`) and the metrics listener (`METRICS_ADDR`, `GET /metrics`
//!   only; skipped when empty) until SIGTERM/SIGINT, then shut both down gracefully;
//! - `healthcheck`: GET `/healthz` on the local listener, exit 0 on `200`, else 1 (used by the Docker
//!   `HEALTHCHECK`, which has no curl in a distroless image).
//!
//! Exit codes: 0 success, 1 runtime failure / unhealthy, 2 invalid configuration, invalid content or usage.

#![forbid(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::time::Duration;

use kozak_in::config::Config;
use kozak_in::content::Content;
use kozak_in::{AppState, build_app, build_metrics_app, server, telemetry};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

/// How long in-flight requests may run after a shutdown signal.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(10);
/// How often histogram samples are folded into their buckets (metrics upkeep).
const METRICS_UPKEEP_INTERVAL: Duration = Duration::from_secs(5);
/// Overall timeout of the `healthcheck` subcommand.
const HEALTHCHECK_TIMEOUT: Duration = Duration::from_secs(2);

#[tokio::main]
async fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let command = args.next();
    if args.next().is_some() {
        return usage();
    }
    match command.as_deref() {
        None | Some("serve") => serve().await,
        Some("healthcheck") => healthcheck().await,
        Some(_) => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: kozak-in [serve|healthcheck]");
    ExitCode::from(2)
}

/// Runs the HTTP server until a shutdown signal arrives.
async fn serve() -> ExitCode {
    telemetry::init();

    let config = match Config::from_env() {
        Ok(config) => config,
        Err(err) => {
            // ConfigError never contains secret values.
            tracing::error!(variable = err.variable(), error = %err, "invalid configuration");
            return ExitCode::from(2);
        }
    };
    if config.app_env.is_development() {
        if std::env::var_os("CAPTCHA_SECRET").is_none_or(|v| v.is_empty()) {
            tracing::warn!(
                "CAPTCHA_SECRET not set, using a random per-process secret (development)"
            );
        }
        if config.discord_webhook_url.is_none() {
            tracing::warn!(
                "DISCORD_WEBHOOK_URL not set, contact messages will only be logged (development)"
            );
        }
    }

    if config.allow_insecure_base_url {
        tracing::warn!("ALLOW_INSECURE_BASE_URL=true: PUBLIC_BASE_URL may use http:// (e2e only)");
    }
    if config.allow_insecure_webhook {
        tracing::warn!(
            "ALLOW_INSECURE_WEBHOOK=true: DISCORD_WEBHOOK_URL may use http:// (e2e only)"
        );
    }

    let content = match Content::load() {
        Ok(content) => content,
        Err(err) => {
            tracing::error!(error = %err, "invalid content");
            return ExitCode::from(2);
        }
    };
    tracing::debug!(
        jobs = content.jobs.len(),
        skills = content.skills.len(),
        talks = content.talks.len(),
        "content loaded"
    );

    let addr = config.listen_addr;
    let listener = match TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            tracing::error!(%addr, error = %err, "cannot bind listener");
            return ExitCode::FAILURE;
        }
    };
    let local_addr = listener.local_addr().unwrap_or(addr);
    let metrics_listener = match config.metrics_addr {
        Some(addr) => match TcpListener::bind(addr).await {
            Ok(listener) => Some(listener),
            Err(err) => {
                tracing::error!(%addr, error = %err, "cannot bind metrics listener");
                return ExitCode::FAILURE;
            }
        },
        None => None,
    };
    tracing::info!(addr = %local_addr, app_env = ?config.app_env, "listening");

    let app = build_app(AppState::new(config, content));

    // Shutdown fan-out: the signal task flips the flag, both servers and the grace timer wait for it.
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    tokio::spawn(async move {
        shutdown_signal().await;
        let _ = shutdown_tx.send(true);
    });

    let metrics_server = match metrics_listener {
        Some(listener) => {
            if let Ok(addr) = listener.local_addr() {
                tracing::info!(addr = %addr, "metrics listening");
            }
            let server = server::serve(
                listener,
                build_metrics_app(),
                shutdown_requested(shutdown_rx.clone()),
            );
            Some(tokio::spawn(server))
        }
        None => {
            tracing::info!("METRICS_ADDR is empty, metrics listener disabled");
            None
        }
    };
    // Histogram samples are drained into buckets on upkeep; keep memory bounded even if nobody scrapes.
    let upkeep = tokio::spawn(async {
        let handle = telemetry::metrics_handle();
        let mut interval = tokio::time::interval(METRICS_UPKEEP_INTERVAL);
        loop {
            interval.tick().await;
            handle.run_upkeep();
        }
    });

    // Own accept loop instead of `axum::serve`: it adds a header read timeout (src/server.rs) and inserts
    // `ConnectInfo<SocketAddr>` like `into_make_service_with_connect_info`.
    let server = server::serve(listener, app, shutdown_requested(shutdown_rx.clone()));
    let servers = async {
        let result = server.await;
        if let Some(metrics_server) = metrics_server {
            match metrics_server.await {
                Ok(Ok(())) => {}
                Ok(Err(err)) => tracing::error!(error = %err, "metrics server error"),
                Err(err) => tracing::error!(error = %err, "metrics server task failed"),
            }
        }
        result
    };

    let result = tokio::select! {
        result = servers => result,
        () = async {
            shutdown_requested(shutdown_rx).await;
            tokio::time::sleep(SHUTDOWN_GRACE).await;
        } => {
            tracing::warn!(grace_secs = SHUTDOWN_GRACE.as_secs(), "in-flight requests did not finish in time, exiting");
            Ok(())
        }
    };
    upkeep.abort();

    match result {
        Ok(()) => {
            tracing::info!("shutdown complete");
            ExitCode::SUCCESS
        }
        Err(err) => {
            tracing::error!(error = %err, "server error");
            ExitCode::FAILURE
        }
    }
}

/// Resolves once a shutdown was requested (or the signal task is gone, which only happens after it sent).
async fn shutdown_requested(mut rx: watch::Receiver<bool>) {
    let _ = rx.wait_for(|requested| *requested).await;
}

/// Resolves on SIGTERM or SIGINT (Ctrl+C).
async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(err) = tokio::signal::ctrl_c().await {
            tracing::error!(error = %err, "cannot listen for SIGINT");
            std::future::pending::<()>().await;
        }
    };
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(err) => {
                tracing::error!(error = %err, "cannot listen for SIGTERM");
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        () = ctrl_c => tracing::info!(signal = "SIGINT", "shutdown signal received"),
        () = terminate => tracing::info!(signal = "SIGTERM", "shutdown signal received"),
    }
}

/// `healthcheck` subcommand: exit 0 when `GET /healthz` on the local listener returns 200, else 1.
///
/// Only `LISTEN_ADDR` is read (no full config validation), so a probe never fails because of an unrelated
/// variable. Prints nothing on success, one line on stderr on failure.
async fn healthcheck() -> ExitCode {
    let target = match healthcheck_target(std::env::var("LISTEN_ADDR").ok().as_deref()) {
        Ok(target) => target,
        Err(msg) => {
            eprintln!("healthcheck: {msg}");
            return ExitCode::FAILURE;
        }
    };
    match tokio::time::timeout(HEALTHCHECK_TIMEOUT, probe(target)).await {
        Ok(Ok(200)) => ExitCode::SUCCESS,
        Ok(Ok(status)) => {
            eprintln!("healthcheck: http://{target}/healthz returned {status}");
            ExitCode::FAILURE
        }
        Ok(Err(err)) => {
            eprintln!("healthcheck: http://{target}/healthz: {err}");
            ExitCode::FAILURE
        }
        Err(_) => {
            eprintln!("healthcheck: http://{target}/healthz timed out");
            ExitCode::FAILURE
        }
    }
}

/// Address to probe: the port of `LISTEN_ADDR` (default 8080) on 127.0.0.1, or on the configured IP when the
/// server listens on one specific address.
fn healthcheck_target(listen_addr: Option<&str>) -> Result<SocketAddr, String> {
    let raw = listen_addr.unwrap_or("0.0.0.0:8080");
    let addr: SocketAddr = raw
        .parse()
        .map_err(|_| format!("LISTEN_ADDR is not a valid socket address: {raw:?}"))?;
    let ip = if addr.ip().is_unspecified() {
        IpAddr::V4(Ipv4Addr::LOCALHOST)
    } else {
        addr.ip()
    };
    Ok(SocketAddr::new(ip, addr.port()))
}

/// Sends a hand-written HTTP/1.1 request and returns the response status code.
async fn probe(target: SocketAddr) -> std::io::Result<u16> {
    let mut stream = TcpStream::connect(target).await?;
    let request = format!(
        "GET /healthz HTTP/1.1\r\nHost: {target}\r\nUser-Agent: kozak-in-healthcheck\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await?;

    // The status line fits in the first few bytes; read until the first CRLF (bounded).
    let mut buf = Vec::with_capacity(64);
    let mut chunk = [0_u8; 64];
    while !buf.windows(2).any(|w| w == b"\r\n") && buf.len() < 1024 {
        let n = stream.read(&mut chunk).await?;
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    parse_status(&buf).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "malformed HTTP response")
    })
}

/// Parses the status code from `HTTP/1.x NNN ...`.
fn parse_status(response: &[u8]) -> Option<u16> {
    let line = response.split(|&b| b == b'\r').next()?;
    let line = std::str::from_utf8(line).ok()?;
    let mut parts = line.split(' ');
    let version = parts.next()?;
    if !version.starts_with("HTTP/1.") {
        return None;
    }
    let code = parts.next()?;
    if code.len() != 3 {
        return None;
    }
    code.parse().ok()
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

    use super::*;

    #[test]
    fn parses_status_line() {
        assert_eq!(
            parse_status(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok"),
            Some(200)
        );
        assert_eq!(
            parse_status(b"HTTP/1.0 503 Service Unavailable\r\n"),
            Some(503)
        );
        assert_eq!(parse_status(b"HTTP/1.1 404 \r\n"), Some(404));
        assert_eq!(parse_status(b""), None);
        assert_eq!(parse_status(b"SSH-2.0-OpenSSH\r\n"), None);
        assert_eq!(parse_status(b"HTTP/1.1 20 OK\r\n"), None);
    }

    #[test]
    fn healthcheck_target_uses_loopback_for_unspecified() {
        assert_eq!(
            healthcheck_target(None).unwrap(),
            "127.0.0.1:8080".parse().unwrap()
        );
        assert_eq!(
            healthcheck_target(Some("0.0.0.0:3000")).unwrap(),
            "127.0.0.1:3000".parse().unwrap()
        );
        assert_eq!(
            healthcheck_target(Some("[::]:3000")).unwrap(),
            "127.0.0.1:3000".parse().unwrap()
        );
        assert_eq!(
            healthcheck_target(Some("127.0.0.2:81")).unwrap(),
            "127.0.0.2:81".parse().unwrap()
        );
        assert!(healthcheck_target(Some("nope")).is_err());
    }

    #[tokio::test]
    async fn probe_reads_status_from_a_real_server() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let config = Config::from_map(&std::collections::HashMap::from([(
            "APP_ENV".to_owned(),
            "development".to_owned(),
        )]))
        .unwrap();
        let app = build_app(AppState::new(config, Content::load().unwrap()));
        let server = tokio::spawn(async move { axum::serve(listener, app).await });
        assert_eq!(probe(addr).await.unwrap(), 200);
        server.abort();
    }

    #[tokio::test]
    async fn probe_fails_when_nothing_listens() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        drop(listener);
        assert!(probe(addr).await.is_err());
    }
}
