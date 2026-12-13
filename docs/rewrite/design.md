# kozak.in rewrite — binding design contract

> **Historical contract of the rewrite; current truth is the code + `doc/`.** This file records what the PHP → Rust
> rewrite (December 2026) set out to build. Later changes update the code and `doc/`, not this file; differences
> decided during the rewrite are in `docs/rewrite/deviations.md`.

Status: binding for every task of the PHP → Rust rewrite (branch `rust-rewrite`, 2026-12-10). When a task spec and
this file disagree, this file wins unless the spec says it deliberately overrides a section. If you must deviate
(a crate API changed, a version does not exist), do the closest equivalent, write the deviation into
`docs/rewrite/deviations.md` (create it if missing: date, section, what, why) and continue.

Facts about the current PHP implementation (messages, formats, where things live): `docs/rewrite/facts.md`.

## 1. Goal and non-goals

- Same look as today's https://kozak.in, pixel-close (enforced by a visual regression suite against screenshots of
  the PHP production site, §11.4). Same URLs. Same texts.
- No PHP. Backend: Rust. Frontend: server-rendered HTML + existing CSS + TypeScript for the few interactive bits.
- One Docker image; the Rust binary serves HTML, assets, frontend bundle and the API.
- Security first; easy to extend (content in data files, clear module boundaries, a router that is easy to add to).
- Dropped on purpose: the Twitch "live" banner and `POST /api/live` (+ `LIVE_TOKEN`), MathJax, jQuery and all vendor
  JS, the `X-App-Route` header, Nette sessions/flash messages, `static.kozak.in` as the asset host.

## 2. Repository layout (target end state)

```
Cargo.toml  Cargo.lock  rust-toolchain.toml  deny.toml  .rustfmt.toml (optional)
src/
  main.rs            # CLI: `serve` (default) and `healthcheck`; reads Config, starts servers, graceful shutdown
  lib.rs             # pub fn build_app(state: AppState) -> axum::Router; pub mod ...
  config.rs          # Config::from_env() / from_map() for tests
  state.rs           # AppState (Arc'ed): config, content, captcha, notifier, rate limiters, clock
  telemetry.rs       # tracing JSON subscriber, metrics recorder
  error.rs           # AppError -> response (HTML 404/500 page or JSON for /api)
  middleware/        # security_headers.rs, request_id.rs, access_log.rs
  routes/            # mod.rs (router assembly), pages.rs, seo.rs (sitemap/robots), assets.rs, contact.rs, health.rs
  domain/            # age.rs, captcha.rs (challenge table + solver), token.rs (HMAC token), validation.rs
  content/           # mod.rs: typed content structs, load + validate from embedded TOML
  notify/            # mod.rs (Notifier trait), discord.rs, log.rs
  ratelimit.rs       # keyed fixed-window limiter with injectable clock
  assets.rs          # rust-embed structs, asset() URL helper, content types
templates/           # Askama: base.html, partials/*.html, pages/*.html, error.html
content/             # experience.toml projects.toml skills.toml talks.toml
assets/              # css/ fonts/ images/ img/ files/ favicons (moved from public/, vendor JS removed)
frontend/            # package.json tsconfig.json eslint.config.js build.mjs src/*.ts src/*.test.ts → dist/app.js
tests/               # Rust integration tests (tests/*.rs, tests/common/mod.rs)
e2e/                 # Playwright: package.json playwright.config.ts tests/*.spec.ts baseline snapshots, mock-discord/
docs/rewrite/        # this contract, facts, reference HTML, deviations
doc/                 # agent knowledge base (written near the end)
Dockerfile  docker-compose.yml  docker-compose.e2e.yml  Makefile  .github/
```

PHP files (`app/`, `composer.*`, `phpstan.neon`, `docker/`, `tests/unit`, `tests/e2e` Cypress, `dev.env`) stay
untouched until the dedicated "Remove PHP" task — earlier tasks read the Latte templates as the source of truth.

## 3. Toolchain

- Rust stable via rustup installed for the `botka` user (`~/.cargo/bin`). `rust-toolchain.toml`: `channel = "1.92"`
  (or the newest stable available on the day if 1.92 is gone — record it), components `rustfmt`, `clippy`, target
  `x86_64-unknown-linux-musl`. The Makefile must work when `~/.cargo/bin` is NOT on PATH (Botka verification runs
  from a service environment): `CARGO ?= $(shell command -v cargo 2>/dev/null || echo $(HOME)/.cargo/bin/cargo)`.
- Node: the host's `node`/`npm` (`/usr/local/bin`). Frontend deps pinned with exact versions in `package-lock.json`.
- Docker: rootless docker on the host (`docker`, `docker compose`).
- Edition 2024. Crate name `kozak-in`, binary `kozak-in`, lib `kozak_in`.
- Crate-level: `#![forbid(unsafe_code)]`. Lints in `Cargo.toml` `[lints]`: `rust.unsafe_code = "forbid"`,
  `clippy.all = "deny"` (warn level → denied in CI via `-D warnings`), `clippy.unwrap_used = "deny"`,
  `clippy.expect_used = "deny"`, `clippy.panic = "deny"` — tests may `#[allow]` these locally (`#[cfg(test)]` modules
  and `tests/` use `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`).

## 4. Crates (use the latest compatible release of each major; record exact versions in Cargo.lock)

| Purpose | Crate |
|---|---|
| HTTP server | `axum` 0.8, `tokio` (rt-multi-thread, macros, signal, net, time), `tower` 0.5, `tower-http` 0.6 (trace, timeout, limit, request-id, compression-gzip, compression-br, catch-panic, set-header) |
| Templates | `askama` (latest, 0.14+) — render to `String`, wrap in `axum::response::Html` (no web-framework integration crate needed) |
| Embedded files | `rust-embed` 8 (feature `include-exclude`), `mime_guess`, `sha2` for ETags/hashes |
| Config/serde | `serde` (derive), `serde_json`, `toml` |
| Time | `jiff` (feature `tzdb-bundle-always` so the image needs no tzdata) |
| Crypto | `hmac`, `sha2`, `subtle` (constant-time compare), `base64` (URL_SAFE_NO_PAD), `rand` (OsRng / `rand::rng()`) |
| HTTP client | `reqwest` (`default-features = false`, features `rustls-tls`, `json`) |
| Logging | `tracing`, `tracing-subscriber` (env-filter, json) |
| Metrics | `metrics`, `metrics-exporter-prometheus` (no built-in HTTP listener: render on our own `/metrics` route) |
| Errors | `thiserror` |
| Dev | `wiremock`, `tower` (util → `ServiceExt::oneshot`), `http-body-util`, `scraper` (HTML assertions), `tokio` test |

Do not add other runtime dependencies without writing the reason into `docs/rewrite/deviations.md`.

## 5. Configuration (environment variables, `src/config.rs`)

| Var | Default | Meaning |
|---|---|---|
| `APP_ENV` | `production` | `production` or `development`. Development relaxes: missing `CAPTCHA_SECRET` → random per-process secret (warn), missing webhook → log notifier, `http://localhost:*` origins allowed. |
| `LISTEN_ADDR` | `0.0.0.0:8080` | public HTTP (pages, assets, API, `/healthz`) |
| `METRICS_ADDR` | `0.0.0.0:9090` | Prometheus `/metrics` only; empty string disables the metrics listener |
| `PUBLIC_BASE_URL` | `https://kozak.in` | absolute URLs in sitemap; the allowed `Origin` for the contact API |
| `CAPTCHA_SECRET` | — (required in production) | HMAC key, ≥ 32 bytes (raw string; startup fails if shorter) |
| `DISCORD_WEBHOOK_URL` | — (required in production) | must be `https://` (production) |
| `TRUSTED_CLIENT_IP_HEADER` | empty | e.g. `CF-Connecting-IP`; when empty the TCP peer address is the client IP. Never trust `X-Forwarded-For` implicitly. |
| `RUST_LOG` | `info` | tracing filter |

`Config::from_env()` delegates to `Config::from_map(&HashMap<String,String>)` so tests never touch process env.
Invalid config → the process exits with code 2 and one clear log line naming the variable (never print secret values).
`Debug` for `Config` redacts secrets.

## 6. HTTP surface

| Method + path | Response |
|---|---|
| `GET /` | About me page (title "About me") |
| `GET /resume` | Resumé page (title "Resumé") |
| `GET /contact` | Contact page (title "Contact me") with a fresh captcha challenge |
| `GET /my-setup` | My setup page (title "My setup") |
| `GET /talks` | Talks page (title "Talks") |
| `GET /speeches` | `301` → `/talks` |
| `GET /sitemap.xml` | `application/xml`, urlset with `PUBLIC_BASE_URL` + `""`, `/resume`, `/contact`, `/my-setup`, `/talks` (namespace `http://www.sitemaps.org/schemas/sitemap/0.9`) |
| `GET /robots.txt` | `text/plain; charset=utf-8`, body `User-agent: *\nAllow: /\nSitemap: <PUBLIC_BASE_URL>/sitemap.xml\n` |
| `GET /assets/{*path}` | embedded asset (§9) |
| `GET /favicon.ico` | embedded `assets/favicon.ico` |
| `GET /files/{name}` | embedded `assets/files/<name>` (the thesis PDFs `bp.pdf`, `dp.pdf` linked from the resumé; today these links are broken — 404 — this fixes them) |
| `GET /healthz` | `200 text/plain "ok"` (no DB; process up) |
| `POST /api/v1/contact` | contact API (§7) |
| anything else | `404` HTML error page (§6.1); `/api/*` unknown → JSON `{"status":"error","message":"Not found"}` |
| wrong method on a page | `405` (axum default is fine, but must carry security headers) |

`HEAD` works wherever `GET` does. A trailing slash on a page path (`/resume/`) → `301` to the path without it
(same as today); `/` itself is the homepage.

### 6.1 Error pages
Port `app/templates/Error/error.latte` + `public/css/error.css` 1:1. Messages: 404 → "This page has been stolen!",
500 → "On no! My code is not working properly. It's disaster. But it's open source and you can fix it!", any other →
"Server error with no cool message". The page shows the code in `<h1>` and the message in `<h2>`, link
"Go To Homepage" → `/`. Never put error details, paths or stack traces in a response.

## 7. Contact API — `POST /api/v1/contact`

Request checks, in this order (first failure wins):
1. Rate limit (§8.3) exceeded → `429`, JSON `{"status":"error","message":"Too many messages. Please try again later."}`, header `Retry-After` (seconds).
2. `Content-Type` is not `application/json` (parameters like `; charset=utf-8` allowed) → `415` `{"status":"error","message":"Unsupported content type."}`.
3. `Origin` header present and not equal to `PUBLIC_BASE_URL` (or, in development, not `http://localhost:<port>`/`http://127.0.0.1:<port>`) → `403` `{"status":"error","message":"Forbidden."}`. Missing `Origin` + `Sec-Fetch-Site: cross-site` → `403` too.
4. Body > 16 KiB → `413`; invalid JSON / wrong types → `400` `{"status":"error","message":"Invalid form input data. Please try again."}`.

Body (all strings; unknown fields rejected):
```json
{"name":"", "email":"", "content":"", "captcha_answer":"", "captcha_token":"", "website":""}
```
`website` is the honeypot (hidden field). Values are trimmed before validation.

Field validation (collect **all** field errors, then respond `422`):
| Field | Rule | Message (exact) |
|---|---|---|
| name | optional, ≤ 200 chars | "Name can have at most 200 characters." |
| email | optional, ≤ 200 chars | "E-mail can have at most 200 characters." |
| email | if non-empty: exactly one `@`, non-empty local and domain part, no whitespace | "Please enter a valid e-mail address." |
| content | required | "Write something." |
| content | ≥ 5 chars | "Your message has to be at least 5 characters long" |
| content | ≤ 2000 chars | "Your message can have at most 2000 characters." |
| captcha_answer | required | "Please calculate definite integral" |
| captcha_answer | integer 0..=999999 | "Really?" |

Lengths are counted in Unicode scalar values (`chars().count()`). Name and email: control characters (incl. newlines)
are rejected with "Invalid form input data. Please try again." (field error on that field).

Only when all fields are valid:
5. Token invalid (bad format, bad MAC, wrong version) → 422, form error "It looks like you are trying hack my website. Please try something better!"
6. Token expired (> 2 h) or too fresh (< 3 s) or already used → 422, form error "Your challenge has expired. Please solve the new one." 
7. Wrong answer → 422, form error "Your result is incorrect. Have you tried WolframAlpha?" (the token is consumed — single use — whether the answer was right or wrong).
8. Honeypot non-empty → respond exactly like success (200) but send nothing; count it in metrics.
9. Notifier fails → `502`, form error "Could not send message to Tomas. Please try to contact him via email."
10. Success → `200` `{"status":"ok","message":"Wonderful job! Thank You. Your Message has been submitted and I will respond ASAP!"}`.

Error response shape (422/502):
```json
{"status":"error",
 "errors":[{"field":"content","message":"Write something."}],
 "form_errors":["Your result is incorrect. Have you tried WolframAlpha?"],
 "captcha":{"token":"…","d3":31,"d0":3,"lower":2,"upper":4}}
```
`captcha` is always a **fresh** challenge on 422/502 (the client must replace the old one). `errors` / `form_errors`
may be empty arrays, never missing.

The handler never logs message content, name or e-mail. It logs result + client IP hash (first 12 hex of
SHA-256(ip + CAPTCHA_SECRET)) only.

## 8. Security

### 8.1 Headers (middleware on every response, incl. 404/405/500, assets and API)
```
Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' https://imageshack.com https://imagizer.imageshack.com https://64.media.tumblr.com https://66.media.tumblr.com; font-src 'self'; connect-src 'self'; frame-src https://www.youtube-nocookie.com; form-action 'self'; base-uri 'none'; frame-ancestors 'none'; manifest-src 'self'
Strict-Transport-Security: max-age=31536000; includeSubDomains
X-Content-Type-Options: nosniff
X-Frame-Options: DENY
Referrer-Policy: strict-origin-when-cross-origin
Permissions-Policy: camera=(), microphone=(), geolocation=(), payment=(), usb=(), interest-cohort=()
Cross-Origin-Opener-Policy: same-origin
Cross-Origin-Resource-Policy: same-origin
```
No `Server`/`X-Powered-By` header. HTML responses: `Cache-Control: no-cache`. API responses: `Cache-Control: no-store`.
If a hotlinked GIF host turns out to be dead (check with curl when touching the resume), keep the URL anyway (the
look today is the same broken/working state) — do not widen the CSP for anything else.

Templates contain **no inline `<script>` blocks, no `on*=` attributes and no `style=` attributes** — an integration
test renders every page and fails on any of them.

### 8.2 Request hardening
Request timeout 10 s (`408` on timeout), body limit 16 KiB globally, header/URI limits from hyper defaults, panics
caught → 500 error page, request id (`X-Request-Id`: accept a client value only if it matches `^[A-Za-z0-9-]{8,64}$`,
else generate a UUIDv4-like random id) echoed in the response and in every log line. Graceful shutdown on SIGTERM
and SIGINT: stop accepting, finish in-flight requests, exit within 10 s.

### 8.3 Rate limiting (contact API only)
Fixed-window counters with an injectable clock: per client IP **5 requests / 15 min**, global **60 requests / hour**.
Client IP = `TRUSTED_CLIENT_IP_HEADER` value (if configured and parseable as an IP) else the TCP peer address.
Memory bounded: the per-IP map evicts expired windows at most once per minute and caps at 10 000 keys (beyond the cap
→ treat as limited). Both limits return 429 (§7).

### 8.4 Captcha token (`src/domain/token.rs`)
- Challenge `{d3, d0, lower, upper}` (see facts.md §Captcha; answer = `d3*(upper⁴-lower⁴)/4 + d0*(upper-lower)`,
  always an integer for the table entries).
- Token string: `v1.<payload_b64url>.<mac_b64url>`; payload = 8-byte big-endian fields packed as
  `d3:u16 | d0:u16 | lower:u16 | upper:u16 | issued_at_unix:u64 | nonce:[u8;16]` (32 bytes); MAC = HMAC-SHA256(secret,
  `"kozak-in-captcha-v1" || payload`), compared in constant time.
- Verify returns `Ok(Challenge)` or one of `Malformed | BadSignature | Expired | TooFresh | Replayed`.
- Replay cache: in-memory set of nonces with their expiry; an entry is inserted on the first verification attempt
  (right or wrong answer); entries older than the TTL are dropped; cap 50 000 entries (beyond → reject as Replayed).
  Single replica is assumed (documented in doc/).

### 8.5 Outbound (Discord)
`reqwest` client: rustls, timeout 5 s, connect timeout 3 s, no redirects, `User-Agent: kozak-in/<version>`.
Payload: `{"username":"kozak.in BOT","content":"…","allowed_mentions":{"parse":[]}}`. Content format as today
(facts.md §Discord), timestamp in Europe/Prague `YYYY-MM-DD HH:MM`. Strip ASCII control chars except `\n` from the
message body, strip all control chars from name/email. If the formatted text exceeds 2000 chars, split on char
boundaries into consecutive messages of ≤ 2000 chars (first carries the header) and send them in order; any non-2xx
→ error (no retry).

## 9. Assets
- `assets/` embedded with rust-embed. Served at `/assets/<path>`; unknown → 404 page; paths with `..`, backslashes,
  NUL or a leading `/` → 404; no directory listing.
- `Content-Type` from `mime_guess` (`text/css; charset=utf-8`, `application/javascript; charset=utf-8`, fonts
  `font/woff2` etc.), `ETag` = `"<first 16 hex of sha256>"`, `If-None-Match` → 304.
- `asset("css/main.css")` (Askama-callable helper/filter) → `/assets/css/main.css?v=<first 10 hex of sha256>`.
  Request with a `v` equal to the current hash → `Cache-Control: public, max-age=31536000, immutable`; otherwise
  `public, max-age=3600`. Unknown asset passed to `asset()` is a test failure (helper returns a path that 404s and a
  unit test walks every template reference).
- The frontend bundle `frontend/dist/app.js` (+ `.map` only in development) is embedded too and served as
  `/assets/js/app.js` (second rust-embed folder or a merge in `assets.rs`). Build order: frontend before cargo
  (`make check` / Dockerfile handle it); a placeholder `frontend/dist/.gitkeep` keeps `cargo build` working before
  the first frontend build, and `frontend/dist/*` other than `.gitkeep` is git-ignored.
- Response compression (gzip/br) for text types via tower-http.
- Raleway (weights 100–900, latin + latin-ext) self-hosted as woff2 under `assets/fonts/raleway/` with an
  `assets/css/raleway.css` `@font-face` file; SIL OFL licence text next to it.

## 10. Frontend (TypeScript)
- `frontend/src/main.ts` entry: on `DOMContentLoaded` init `nav.ts` (menu toggle: button `.navbar-toggle`
  toggles class `in` on `#nav-tabis` and `collapsed` on the button, updates `aria-expanded`), `accordion.ts` (skill
  panels: click on `a[data-toggle="collapse"][href="#id"]` toggles `in` on `#id` and `collapsed` on the link,
  `aria-expanded`; Bootstrap 3 CSS classes `collapse`/`in` stay as they are), `contact.ts` (only if
  `#contact_form_main` exists).
- No frameworks, no runtime dependencies. Dev deps only: `typescript`, `esbuild`, `vitest`, `happy-dom`, `eslint`,
  `typescript-eslint`, `@eslint/js`. Exact versions, `npm ci`.
- `tsconfig`: `strict`, `noUncheckedIndexedAccess`, `exactOptionalPropertyTypes`, target ES2022, `lib` DOM.
- Output: one ES module bundle `frontend/dist/app.js`, minified, loaded with
  `<script type="module" src="{{ asset("js/app.js") }}">` at the end of `<body>`.
- Contact form never uses `innerHTML`; MathML is built with `document.createElementNS("http://www.w3.org/1998/Math/MathML", …)`.

## 11. Testing strategy (all run in CI)
1. **Rust unit tests** next to the code (`#[cfg(test)]`): domain, token, validation, config, content, ratelimit,
   asset helper, discord payload/splitting, header values.
2. **Rust integration tests** in `tests/`: build the router with a test `AppState` (fixed clock, fixed secret,
   capturing notifier or wiremock Discord) and call it with `tower::ServiceExt::oneshot`. Every route, status code,
   header set and contact-API branch of §7 has a test. HTML assertions with `scraper`.
3. **Frontend unit tests**: vitest + happy-dom (`frontend/src/*.test.ts`).
4. **E2E functional**: Playwright (TypeScript) in `e2e/` against the Docker image started by
   `docker-compose.e2e.yml` (app + `mock-discord` that records webhook POSTs and exposes them at
   `GET /messages`, `DELETE /messages`). Playwright always runs inside the pinned image
   `mcr.microsoft.com/playwright:v<version>-noble` (same version as the `@playwright/test` npm package) so fonts and
   rendering are identical locally and in CI.
5. **Visual regression**: `e2e/tests/visual.spec.ts` with `toHaveScreenshot` against baselines captured from the PHP
   production site (desktop 1280×800 and mobile 390×844, full page), masks for dynamic regions (age, experience,
   footer year, captcha formula, YouTube iframes, hotlinked GIFs). Threshold `maxDiffPixelRatio: 0.01` per page.

`make check` = `cargo fmt --check` + `cargo clippy --all-targets -- -D warnings` + `cargo test` + frontend
(`npm ci` if needed, `typecheck`, `lint`, `test`, `build`). Docker/e2e are separate targets (`make image`, `make e2e`,
`make visual`) because they are slow; CI runs all of them.

## 12. Docker image
Multi-stage: `node:24-bookworm-slim` (frontend build, `npm ci`) → `rust:<toolchain>-bookworm` with musl target
(`cargo build --release --locked --target x86_64-unknown-linux-musl`, dependency layer cached) →
`gcr.io/distroless/static-debian12:nonroot`. Final image: only the binary at `/kozak-in`, `USER 65532:65532`,
`EXPOSE 8080 9090`, `ENTRYPOINT ["/kozak-in"]`, `HEALTHCHECK CMD ["/kozak-in","healthcheck"]` (GETs
`http://127.0.0.1:8080/healthz`, exit 0/1, uses `LISTEN_ADDR` port). OCI labels (source, revision via build arg,
version). Works with a read-only root filesystem (writes nothing). Target size < 40 MB.

## 13. CI (GitHub Actions, GitHub-hosted runners — the repo is public; images go to ghcr.io as today)
Triggers: `pull_request`, `push` to `master`, tags `v*`. Workflow-level `permissions: contents: read`;
`concurrency` per ref with cancel-in-progress for PRs. All third-party actions pinned to a full commit SHA with the
version in a comment. Jobs:
- `prediction` — unchanged joke job (horoskopycli) from today's workflow.
- `rust` — fmt, clippy `-D warnings`, `cargo test --locked` (Swatinem/rust-cache).
- `frontend` — `npm ci`, typecheck, lint, vitest, build (setup-node cache).
- `security` — `cargo deny check` (advisories, bans, licenses, sources; `deny.toml`), `npm audit --audit-level=high`
  for `frontend/` and `e2e/`, hadolint on `Dockerfile`, actionlint on workflows.
- `image` — buildx build (no push), export as artifact, Trivy scan (fail on HIGH/CRITICAL with a fix available).
- `e2e` — needs `image`; load the artifact, `docker compose -f docker-compose.e2e.yml up -d --wait`, run Playwright
  (functional + visual) in the pinned Playwright container, upload the HTML report + diffs on failure.
- `publish` — needs all; only on push to `master` (tag `:master`) and `v*` tags (`:vX.Y.Z`), `packages: write` on this
  job only; same metadata rules as today.
Plus `.github/dependabot.yml` (cargo, npm in `frontend/` and `e2e/`, github-actions, docker; weekly).

## 14. Conventions for every task
- Work on branch `rust-rewrite`. At the start: `git checkout rust-rewrite` if not already there; `git pull --ff-only`
  if the remote branch exists. At the end: commit, then `git push -u origin rust-rewrite`. Never push to `master`,
  never force-push, never open the PR unless the task says so.
- Code comments and docs in English. UI texts exactly as today (English).
- Every new module: doc comment on public items, unit tests. Every bug found: a regression test.
- Run `make check` before committing (Botka tasks: through the Botka verification tool as described in the
  user-level CLAUDE.md). Commit only a green tree.
- Never commit secrets; tests use obvious fake values (`test-secret-…`, `https://discord.invalid/…`).
