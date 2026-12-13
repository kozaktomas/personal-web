# Codemap

Every file that matters, what it owns, and where new things go. Paths are relative to the repo root.

## Rust crate `kozak-in` (lib `kozak_in`, bin `kozak-in`)

| File | Responsibility |
|---|---|
| `src/main.rs` | CLI: `serve` (default) and `healthcheck`. Reads `Config`, loads `Content`, binds `LISTEN_ADDR` and `METRICS_ADDR`, metrics upkeep task (5 s), graceful shutdown on SIGTERM/SIGINT (10 s grace). Exit codes: 0 ok, 1 runtime/unhealthy, 2 config/content/usage. `healthcheck` hand-writes `GET /healthz` to 127.0.0.1 (distroless has no curl). |
| `src/server.rs` | `serve(listener, router, shutdown)`: the accept loop of both listeners (hyper HTTP/1.1 with `header_read_timeout` 10 s, `ConnectInfo<SocketAddr>`, graceful shutdown via hyper-util `GracefulShutdown`). Replaces `axum::serve`, which sets no hyper timer. |
| `src/lib.rs` | `build_app(state)` = `routes::router` + `apply_layers`; `build_metrics_app()`; `apply_layers` holds the global middleware order (see `doc/request-flow.md`); `BODY_LIMIT_BYTES` (16 KiB), `REQUEST_TIMEOUT` (10 s). |
| `src/config.rs` | `Config::from_env()` → `from_map(&HashMap)`; validation of every variable; `Secret<T>` (Debug = `[redacted]`); `ConfigError::variable()`. |
| `src/state.rs` | `AppState` (all `Arc`): config, content, clock, captcha signer, notifier, rate limits. `with_clock` rebuilds signer, limiters and notifier on the new clock; `with_notifier` swaps the notifier (call it after `with_clock`). |
| `src/clock.rs` | `Clock` trait, `SystemClock`, `FixedClock` (`set`, `advance`), `prague()` time zone (bundled tzdb). |
| `src/error.rs` | `AppError` (`NotFound`, `Internal`) → HTML error page; `error_page(status)`; `panic_response` for `CatchPanicLayer`; `api_not_found` JSON. Error messages of §6.1 as constants. |
| `src/telemetry.rs` | JSON tracing subscriber with top-level `log_app="kozak_in"`; Prometheus recorder (`metrics_handle()`, `OnceLock`); metric names; `record_contact_submission`. |
| `src/assets.rs` | rust-embed structs `Assets` (`assets/`) and `Frontend` (`frontend/dist/`, served under `js/`); `lookup`, `asset_url` (`?v=` 10 hex), `version_of`, `content_type`, `is_safe_path`. |
| `src/client_ip.rs` | `client_ip()` (trusted header first entry, else peer; v4-mapped → v4); `rate_limit_key()` (IPv6 → /64). |
| `src/ratelimit.rs` | `FixedWindowLimiter<K>` (check, refund, purge, key cap) and `RateLimits` (per-IP 5/15 min, global 60/h). |
| `src/content/mod.rs` | Typed content (`Job`, `School`, `Skill`, `Project`, `Talk`, `TalkLink`), `Content::load()` from embedded `content/*.toml`, `validate()`, `webalize()` (skill panel ids). |
| `src/domain/age.rs` | `BIRTH_DATE`, `age_on`, `age_now`, `experience_years` (age − 18). |
| `src/domain/captcha.rs` | `Challenge {d3,d0,lower,upper}`, the 99-entry table, `random_challenge`, exact integer `solve`. |
| `src/domain/token.rs` | `CaptchaSigner` (`issue`, `verify`), token format `v1.<payload>.<mac>`, `TokenError`, `ReplayCache`. |
| `src/domain/validation.rs` | `ContactInput::validate()` → `ValidContact` or `Vec<FieldError>`; field rules and exact messages. |
| `src/notify/mod.rs` | `Notifier` trait (boxed future, dyn-compatible), `ContactMessage` (Debug = lengths), `NotifyError`, `from_config()` (Discord / log / unavailable). |
| `src/notify/discord.rs` | `DiscordNotifier`: reqwest client, `format_message`, `clean_body`, `strip_all_control`, `split_message`. |
| `src/notify/log.rs` | `LogNotifier` (development without webhook): logs lengths only. |
| `src/notify/capture.rs` | `CapturingNotifier` for tests (cfg `test` or feature `test-util`). |
| `src/templates/mod.rs` | `Layout` (current page, age, experience, year, bundle URL), `Page` enum, `NAV` items, `render()`, `filters::asset`. |
| `src/templates/minify.rs` | 1:1 port of Latte's `WhitespaceMinifier`; `render()` applies it to `<body>`. |
| `src/routes/mod.rs` | `router(state)`: every public route, trailing-slash redirects, `mark_route` route layer, fallback (JSON 404 under `/api`, HTML 404 elsewhere). |
| `src/routes/pages.rs` | `/`, `/resume`, `/my-setup`, `/talks`, `/speeches` (301), `TRAILING_SLASH_PATHS`, `moved_permanently` (axum's `Redirect::permanent` is 308). |
| `src/routes/contact.rs` | `GET /contact` page (fresh challenge, `no-store`), `POST /contact` (303), `POST /api/v1/contact` (`api`), `payload_too_large_json` middleware, all API messages as constants. |
| `src/routes/seo.rs` | `/sitemap.xml` (`SITEMAP_PATHS`), `/robots.txt`. |
| `src/routes/assets.rs` | `/assets/{*path}`, `/files/{name}`, `/favicon.ico`: ETag/304, cache headers. |
| `src/routes/health.rs` | `/healthz` → `200 ok`. |
| `src/routes/metrics.rs` | Router of the metrics listener: `GET /metrics` only, plain 404 otherwise. |
| `src/middleware/security_headers.rs` | `CSP_DIRECTIVES`, `SECURITY_HEADERS`, default `Cache-Control`, strips `Server`/`X-Powered-By`. |
| `src/middleware/request_id.rs` | `X-Request-Id` accept/generate, `RequestId` extension. |
| `src/middleware/access_log.rs` | One INFO line per request; `request` span with the id. |
| `src/middleware/metrics.rs` | `track` (outer, records) + `mark_route` (route layer, writes `MatchedPath` into a slot). |
| `src/middleware/compression.rs` | gzip/br only for text-like types (`layer()`). |
| `build.rs` | `rerun-if-changed` on `assets` and `frontend/dist` (rust-embed misses added files otherwise). |
| `askama.toml` | template dir `templates/`, `whitespace = "preserve"`. |
| `Cargo.toml` | deps, lints (clippy `all`/`unwrap_used`/`expect_used`/`panic` = deny), feature `test-util`, self dev-dependency. |

## Templates, content, assets

- `templates/base.html` layout (head, nav, sidebar, footer, module script); `templates/pages/{home,resume,contact,my_setup,talks}.html`;
  `templates/partials/{nav,sidebar,footer,skill_bar,integral}.html`; `templates/error.html` (standalone, no bundle).
- `content/{experience,education,skills,projects,talks}.toml`: the resumé and talk data, comments at the top of each file.
- `assets/css/` (`main.css`, `style.css`, `responsive.css`, Bootstrap 3 in `assets/css/bootstrap/`, icon fonts, `error.css`,
  `raleway.css`, `rewrite.css` = rules added by the rewrite: honeypot, MathML integral box), `assets/fonts/` (incl.
  `assets/fonts/raleway/` variable woff2 + OFL), `assets/images/`, `assets/img/`, `assets/files/` (thesis PDFs), favicons at the root.

## Frontend (`frontend/`)

- `frontend/src/main.ts` entry: `nav.init`, `accordion.init`, contact `init` when `#contact_form_main` exists.
- `frontend/src/nav.ts` (menu toggle), `frontend/src/accordion.ts` (skill panels), `frontend/src/collapse.ts` (shared class toggling).
- `frontend/src/contact/validate.ts` (mirror of `validation.rs`), `frontend/src/contact/api.ts` (fetch + runtime shape checks),
  `frontend/src/contact/render.ts` (errors, success, MathML via `createElementNS`), `frontend/src/contact/index.ts` (wiring).
- `frontend/src/no-html-sinks.test.ts` forbids `innerHTML`-style sinks in all sources; `frontend/src/test-support/dom.ts` parses fixtures.
- `frontend/build.mjs` (esbuild → `frontend/dist/app.js`), `frontend/eslint.config.js`, `frontend/tsconfig.json`, `frontend/vitest.config.ts`.

## Tests, e2e, ops

- `tests/common/mod.rs` shared helpers; one `tests/<area>.rs` per area (see `doc/testing.md`).
- `e2e/`: `e2e/run.sh` (runs Playwright in the pinned image), `e2e/playwright.config.ts`, `e2e/tests/*.spec.ts`,
  `e2e/tests/fixtures.ts`, `e2e/mock-discord/` (records webhook posts), baselines in `e2e/tests/__screenshots__/`.
- `Dockerfile` (node → rust musl → distroless static), `docker-compose.yml` (dev), `docker-compose.e2e.yml` (e2e stack),
  `.dockerignore` (allowlist), `Makefile`, `deny.toml`, `rust-toolchain.toml`.
- `.github/workflows/ci.yml` (jobs prediction, rust, frontend, security, image, e2e, publish), `.github/dependabot.yml`.
- `docs/rewrite/` history: `design.md`, `deviations.md`, `facts.md`, `reference/*.html` (archived production HTML used by tests).

## Where to add …

- **A route**: handler in the matching `src/routes/*.rs` (new file + `pub mod` in `src/routes/mod.rs` for a new area),
  register it in `routes::router`. Add it to `ROUTES` in `tests/security_headers.rs` and test it in `tests/`. Steps for a
  page: `doc/recipes.md`.
- **A page**: template struct in `src/routes/pages.rs` with a `layout: Layout` field, template in `templates/pages/`, a `Page`
  variant + `NAV` entry in `src/templates/mod.rs` if it belongs in the menu, `SITEMAP_PATHS` and `TRAILING_SLASH_PATHS`.
- **A notifier**: new file in `src/notify/` implementing `Notifier` (`name`, `notify` returning `Box::pin(async move {…})`),
  select it in `notify::from_config`, add config in `src/config.rs`. Never put URLs/tokens/content in `NotifyError`.
- **A metric**: name constant in `src/telemetry.rs` next to the others, a `describe_*` call where the recorder is built, a
  small recording helper there; keep labels bounded (no raw paths, no user input). Test in `tests/metrics.rs` (assert the
  series exists, never exact counts: the recorder is process-wide).
- **Content**: `content/*.toml` (see `README.md` "Adding content" and `doc/recipes.md`).
