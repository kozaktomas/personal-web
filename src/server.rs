//! The HTTP/1.1 accept loop of both listeners (public and metrics).
//!
//! `axum::serve` builds its hyper connections without a timer, so hyper's `header_read_timeout` never fires: a
//! client could open connections and trickle header bytes (or send nothing at all) forever, and the request
//! timeout (`TimeoutLayer`, design §8.2) only starts once a complete request head has arrived. This loop is the
//! same thing with a [`TokioTimer`] and an explicit [`HEADER_READ_TIMEOUT`], which also closes idle keep-alive
//! connections (hyper starts the timer whenever it waits for a request head). See `docs/security-review.md`.
//!
//! Only HTTP/1.1 is served (axum's `http2` feature was never enabled, so this matches the previous behaviour).
//! The peer address is put into the request extensions as [`ConnectInfo<SocketAddr>`], exactly like
//! `into_make_service_with_connect_info`, so `client_ip` keeps working.

use std::future::Future;
use std::io;
use std::time::Duration;

use axum::Router;
use axum::extract::ConnectInfo;
use axum::http::Request;
use hyper::body::Incoming;
use hyper::server::conn::http1;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tokio::net::TcpListener;
use tower::ServiceExt as _;

/// Time a client gets to send a complete request head, counted from the moment the connection waits for one
/// (a new connection, or an idle keep-alive connection after a response). Equal to the request timeout.
pub const HEADER_READ_TIMEOUT: Duration = crate::REQUEST_TIMEOUT;

/// Pause after an `accept` error that is not about a single connection (e.g. `EMFILE`), so the loop does not spin.
const ACCEPT_ERROR_BACKOFF: Duration = Duration::from_millis(100);

/// Serves `app` on `listener` until `shutdown` resolves, then stops accepting and waits for the open connections
/// to finish their in-flight requests (idle connections are closed right away). The caller bounds that wait
/// (`main` gives it 10 s, design §8.2).
///
/// # Errors
/// None at the moment; `accept` errors are logged and retried. The `Result` keeps the signature of
/// `axum::serve(..).await`.
pub async fn serve<F>(listener: TcpListener, app: Router, shutdown: F) -> io::Result<()>
where
    F: Future<Output = ()> + Send,
{
    serve_with_header_timeout(listener, app, shutdown, HEADER_READ_TIMEOUT).await
}

/// [`serve`] with a custom header read timeout (tests use a short one).
///
/// # Errors
/// See [`serve`].
pub async fn serve_with_header_timeout<F>(
    listener: TcpListener,
    app: Router,
    shutdown: F,
    header_read_timeout: Duration,
) -> io::Result<()>
where
    F: Future<Output = ()> + Send,
{
    let graceful = GracefulShutdown::new();
    let mut shutdown = std::pin::pin!(shutdown);
    loop {
        let (stream, peer) = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok(accepted) => accepted,
                Err(err) => {
                    if !is_connection_error(&err) {
                        tracing::warn!(error = %err, "accept failed");
                        tokio::time::sleep(ACCEPT_ERROR_BACKOFF).await;
                    }
                    continue;
                }
            },
            () = &mut shutdown => break,
        };
        let _ = stream.set_nodelay(true);

        let service = app
            .clone()
            .map_request(move |mut request: Request<Incoming>| {
                request.extensions_mut().insert(ConnectInfo(peer));
                request
            });
        let connection = http1::Builder::new()
            .timer(TokioTimer::new())
            .header_read_timeout(header_read_timeout)
            .serve_connection(TokioIo::new(stream), TowerToHyperService::new(service));
        let connection = graceful.watch(connection);
        tokio::spawn(async move {
            if let Err(err) = connection.await {
                // Header timeouts, resets and parse errors of single clients: not worth more than DEBUG.
                tracing::debug!(error = %err, "connection closed with an error");
            }
        });
    }
    drop(listener);
    graceful.shutdown().await;
    Ok(())
}

/// Errors that concern one connection only (the peer went away before `accept` returned); the loop just moves on.
fn is_connection_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}
