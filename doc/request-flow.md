# Request flow

## Listeners

- Both listeners run on `server::serve` (`src/server.rs`), not `axum::serve`: HTTP/1.1 only, hyper with a timer and
  `header_read_timeout` = 10 s (a request head must be complete 10 s after the connection starts waiting for one,
  which also closes idle keep-alive connections), and the TCP peer inserted as `ConnectInfo<SocketAddr>` like
  `into_make_service_with_connect_info` (handlers and `client_ip` read it as before).
- Public listener `LISTEN_ADDR` (default `0.0.0.0:8080`): `build_app(state)` in `src/lib.rs`.
- Metrics listener `METRICS_ADDR` (default `0.0.0.0:9090`, empty = off): `build_metrics_app()` →
  `src/routes/metrics.rs`, only `GET /metrics`, plain 404 for anything else. Layers: security headers, panic → 500,
  body limit, timeout; no access log and no HTTP metrics (scrapes would drown them).
- Shutdown: one `watch` channel; SIGTERM/SIGINT flips it, both servers stop accepting and drain, a 10 s grace timer
  ends the process if requests hang (`src/main.rs`).

## Middleware order (`apply_layers`, `src/lib.rs`)

Outermost first. Every response, including those created by inner layers, passes all outer ones.

1. `middleware::security_headers` — CSP + 7 headers on every response, strips `Server`/`X-Powered-By`, default
   `Cache-Control` when the handler set none: `no-store` under `/api/`, `no-cache` for `text/html`, nothing else.
2. `middleware::request_id` — accepts a client `X-Request-Id` matching `^[A-Za-z0-9-]{8,64}$`, else generates 32
   lowercase hex chars; stores `RequestId` in extensions and echoes the header.
3. `middleware::access_log` — runs the rest inside a `request` span (`request_id`), then logs one INFO line.
4. `middleware::metrics::track` — records `http_requests_total{method,route,status}` and
   `http_request_duration_seconds{method,route}` after the response exists.
5. `middleware::compression::layer()` — gzip/br for `text/*`, JS, JSON, XML, manifests, SVG; never fonts, raster
   images or PDFs; bodies ≥ 32 bytes.
6. `CatchPanicLayer::custom(error::panic_response)` — panic → 500 error page, payload logged at ERROR.
   (`panic = "abort"` is deliberately absent from `[profile.release]`, or this layer would never run.)
7. `routes::contact::payload_too_large_json` — turns the plain 413 of the body limit into the API JSON under `/api/`.
8. `RequestBodyLimitLayer` 16 KiB → 413 (a large `Content-Length` is rejected before any handler runs).
9. `TimeoutLayer` 10 s → 408 (empty body).

Inside the router: `routes::router` adds `middleware::metrics::mark_route` as a `route_layer` (only matched routes
run it); it copies axum's `MatchedPath` into a `RouteSlot` that `track` put in the extensions. Unmatched requests
keep `route="unmatched"`, non-standard methods are `method="other"`. This is how 408/413/500 from outer layers still
get a route label.

## Routing and errors

- Routes: `src/routes/mod.rs`. Trailing-slash variants of `TRAILING_SLASH_PATHS` (`src/routes/pages.rs`) answer
  `301` to the path without slash. `/speeches` → `301 /talks`. `HEAD` is answered by axum from the `GET` handler.
- Fallback: `/api` and `/api/…` → JSON `{"status":"error","message":"Not found"}` (prefix matched per segment, so
  `/apiary` gets the HTML page); anything else → `error_page(404)`.
- Page handlers return `Result<_, AppError>`: `NotFound` → 404 page, `Internal(detail)` → detail logged at ERROR (inside
  the request span, so with the request id), 500 page shown. `error_page` renders `templates/error.html` (code in
  `<h1>`, message in `<h2>`) and falls back to plain `Internal Server Error` if even that fails.
- 405 (wrong method) is axum's empty response; it still gets the security headers. 408 has an empty body, a
  non-API 413 is tower-http's plain text.
- Never put error details, paths or stack traces into a response.

## Rendering

- `templates::render(&T)` (`src/templates/mod.rs`) renders Askama, then minifies the `<body>` with
  `src/templates/minify.rs` (port of Latte's `WhitespaceMinifier`) so whitespace matches production byte for byte; the
  `<head>` stays as written.
- Every page struct has `layout: Layout` (`Layout::new(Page::X, state.clock.as_ref())`): active nav item, age and
  experience (Europe/Prague date), footer year, bundle URL (`None` before the first frontend build → no `<script>`).

## Assets and caching

- `src/assets.rs` merges two rust-embed folders: `frontend/dist/` under `js/` (looked up first) and `assets/`.
  Debug builds read files from disk, release builds embed them (`build.rs` forces a rebuild when files are added).
- `/assets/{*path}`, `/files/{name}` (= `assets/files/<name>`, no `/` allowed after decoding), `/favicon.ico` →
  `routes::assets::serve`:
  - unsafe path (`is_safe_path`: empty, leading `/`, empty segment, `.`/`..`, backslash, NUL) or unknown → HTML 404;
    invalid percent-encoding → 404 (the `Path` rejection is caught, not axum's 400);
  - `ETag` = `"<16 hex of sha256>"` (from rust-embed metadata), `If-None-Match` (weak compare, `*`) → 304;
  - `Cache-Control: public, max-age=31536000, immutable` when `?v=` equals the current 10-hex hash, else
    `public, max-age=3600`;
  - `Content-Type` from `mime_guess`, `; charset=utf-8` on text types; PDFs get `Content-Disposition: inline`.
- Templates reference assets as `{{ "css/main.css"|asset }}` → `/assets/css/main.css?v=<hash>`; an unknown path logs a
  warning and yields an unversioned URL that 404s (a unit test checks every `|asset` literal in `templates/`).
- HTML pages: `no-cache` (from the security-headers middleware). `GET /contact`: `no-store` (single-use token).
  API: `no-store`.

## Logging

- JSON lines on stdout, filter `RUST_LOG` (default `info`), every line has top-level `"log_app":"kozak_in"`
  (injected by the formatter `telemetry::WithLogApp`, not by a span).
- Access log (`src/middleware/access_log.rs`), message `request`: `request_id`, `method`, `path` (no query string),
  `status`, `duration_ms`, `user_agent` (≤ 200 chars). No bodies, cookies or other headers.
- Lines emitted while handling a request carry the `request` span with `request_id`.
- Contact API, message `contact submission`: `result`, `client` (12 hex of SHA-256(ip + secret)), `status`
  (`doc/contact-flow.md`).
- Startup: `listening`, `metrics listening`, warnings for development fallbacks and `ALLOW_INSECURE_*`; config errors
  as `invalid configuration` with `variable`.

## Metrics (`src/telemetry.rs`)

`http_requests_total{method,route,status}`, `http_request_duration_seconds{method,route}` (buckets 1 ms … 10 s),
`contact_submissions_total{result}`, `build_info{version}` = 1. The version is `CARGO_PKG_VERSION` (`0.1.0` in
`Cargo.toml`), not the git tag.
