# Security review of the Rust rewrite

- **Date:** 2026-12-12 (task Rewrite 22)
- **Reviewed tree:** branch `rust-rewrite` at `92876ac`, plus the fixes listed below (same commit as this file)
- **Scope:** the 15-point checklist of the task spec, checked against the code and, where possible, with live
  requests against the production image (`make e2e-up`: `APP_ENV=production`, read-only root, `cap_drop: ALL`,
  mock Discord). Threat model and defences: `doc/security-model.md`.
- **Result:** 2 real findings fixed (missing header read timeout, metrics listener without security headers), one
  hardening of the content validator, 12 items pass as built. Accepted residual risks are listed at the end.

Verdicts: **PASS** (holds as built, evidence given), **FIXED** (failed, fixed here with a regression test),
**ACCEPTED** (a deviation or limit we keep on purpose, with the reason).

## Findings fixed in this review

| # | Finding | Severity | Fix | Regression test |
|---|---|---|---|---|
| F1 | **No header read timeout.** `axum::serve` (axum 0.8.9) builds hyper connections without a timer, so hyper's default 30 s `header_read_timeout` is off (silently: hyper's "no timer set" warning needs its unstable `tracing` feature). `TimeoutLayer` starts after a full request head, so a client could hold any number of connections open forever with a partial head (slowloris) or by sending nothing, and idle keep-alive connections never closed. Behind the Cloudflare tunnel only `cloudflared` reaches the pod, which lowers the exposure in production, but the listener itself had no bound. | medium | `src/server.rs`: own accept loop on hyper `http1::Builder` + `TokioTimer`, `header_read_timeout` = 10 s (same as the request timeout), `ConnectInfo<SocketAddr>` inserted per connection, hyper-util `GracefulShutdown`. Used by both listeners in `src/main.rs`. | `tests/server.rs` (`slowloris_…`, `idle_connection_…`, `idle_keep_alive_connection_…`): with the timer lines removed all three fail, with the fix they pass. Live: partial head and idle connection closed after **10.0 s**. |
| F2 | **Metrics listener without §8.1 headers.** `build_metrics_app()` had no middleware, so `/metrics` and its 404/405 lacked CSP, HSTS, nosniff, … (the checklist requires them on every response, the metrics listener included). Low impact (cluster-internal port, text/plain), but a contract break. | low | `build_metrics_app()` now layers security headers, panic → 500, body limit and timeout (no access log / HTTP metrics: scrapes would drown them). | `tests/security_headers.rs::metrics_listener_has_security_headers` (200, 404, 405). Live: `curl` inside the pod network shows the CSP/HSTS/XFO headers on `:9090/metrics`. |
| F3 | **`_html` validator could be dodged by quoting.** `Content::validate` checked only `href="…"`/`src="…"`; `href='javascript:…'`, unquoted `href=//evil`, `formaction=`, and handlers after `/` or a quote (`<a/onclick=…>`, `<a href="x"onclick=…>`) passed. Content is owner-written and the CSP blocks inline script anyway, so this is defence in depth, not an exploitable path. | hardening | URL attributes (`href`, `src`, `srcset`, `action`, `formaction`, `poster`) must be double-quoted and `https://`/local; `javascript:`/`vbscript:` rejected anywhere; event handlers recognised after whitespace, `/` or a quote. | `content::tests::rejects_unsafe_html` (8 new cases). |

New tests that are not tied to one finding: `tests/fuzz.rs` (item 7), extra traversal variants in
`tests/assets.rs` (item 8), `Set-Cookie` assertion in every header check of `tests/security_headers.rs` (item 1),
`graceful_shutdown_completes_a_slow_request` and `per_ip_rate_limit_applies_over_tcp` in `tests/server.rs`
(items 15 and 6, now over real TCP because the accept loop changed).

## Checklist

### 1. §8.1 headers on every response, no `Server`, no cookies — FIXED (F2)

- Middleware `security_headers` is the outermost layer of `apply_layers` (`src/lib.rs`), so it also wraps the 408
  (timeout), 413 (body limit), 500 (panic) and 429/403/415 responses produced further in. It overwrites handler
  values and removes `Server`/`X-Powered-By`.
- Tests: `tests/security_headers.rs` checks all eight headers and the absence of `Server`, `X-Powered-By` and
  (new) `Set-Cookie` on every route in `ROUTES`, 404, 405, 408, 413 (with and without `Content-Length`), 500 and
  the metrics listener; `tests/contact_api.rs::responses_carry_security_headers_and_no_store` for 4xx/5xx of the API;
  `tests/assets.rs::security_headers_on_asset_responses`.
- Live (production image, raw HTTP): all eight present, no `Server`, no `Set-Cookie` on `GET /`, `/contact`,
  `/assets/css/main.css`, `/files/bp.pdf`, 404 page, 404 JSON under `/api`, 405 `DELETE /`, 301 `/speeches`,
  413 (17 KB JSON), 429 (sixth POST from one IP, `Retry-After: 900`), 408 (head sent, body never; answered after
  10.0 s). `:9090/metrics` after F2.
- Cookies: `grep -ri cookie src/` finds only an access-log test proving a `Cookie` header is not logged. Nothing
  sets one.
- Not covered by the middleware, ACCEPTED: responses hyper writes itself before routing (400 for an unparsable
  request line, 431 for oversized headers). They have no body, so there is nothing to frame, sniff or script.

### 2. CSP — PASS

- `CSP_DIRECTIVES` (`src/middleware/security_headers.rs`): `script-src 'self'`, `style-src 'self'`, no `unsafe-*`
  anywhere, `frame-src https://www.youtube-nocookie.com` only, `frame-ancestors 'none'`, `base-uri 'none'`,
  `form-action 'self'`. Unit test `csp_equals_design` pins it to design §8.1 byte for byte.
- No inline code: `tests/pages.rs::pages_contain_no_inline_code` renders every page through
  `assert_no_inline_code` (no `<script>` without `src`, no `style=`, no `on*=`, no `javascript:` values); the e2e
  fixture fails a test on any CSP violation report in the browser console (`make e2e`: 48 passed).
- The only iframe is `templates/pages/talks.html` → `https://www.youtube-nocookie.com/embed/{{ id }}`, the id
  validated as `^[A-Za-z0-9_-]{11}$`.

### 3. XSS — PASS (F3 hardening)

- Askama escapes every expression by default (all templates are `.html`). Raw output (`|safe`) exists only for
  repository content, all named `description_html`:
  - `Job.description_html` — `content/experience.toml` (`templates/pages/resume.html`)
  - `Project.description_html` — `content/projects.toml` (`templates/pages/resume.html`)
  - `Skill.description_html` — `content/skills.toml` (`templates/partials/skill_bar.html`)
  - `Talk.description_html` — `content/talks.toml` (`templates/pages/talks.html`)
  
  They are written by the owner, compiled into the binary and validated at startup (`Content::validate`, F3).
  No request data is ever rendered into a page: the only dynamic values are the captcha challenge and token
  (generated server-side) and the status code on error pages.
- Frontend: no HTML string sinks. ESLint `no-restricted-properties` bans `innerHTML`/`outerHTML`/
  `insertAdjacentHTML`, `frontend/src/no-html-sinks.test.ts` greps every source file; `grep -rn
  'innerHTML\|outerHTML\|insertAdjacentHTML\|document.write\|eval(\|new Function' frontend/src` finds nothing outside
  that test. Server data (`captcha` of a 422) is written with `createElementNS` + `textContent` and numeric
  `data-*` attributes (`frontend/src/contact/render.ts`).
- API messages are `&'static str` constants (`MSG_*` in `src/routes/contact.rs`, `FieldError.message:
  &'static str` in `src/domain/validation.rs`); the body is parsed by hand, so axum's rejection texts (which
  quote input) never reach the client. Nothing from the request is echoed.

### 4. CSRF — PASS

- `routes::contact::api`: `Content-Type` must be `application/json` (415 otherwise), then `origin_allowed`: a present
  `Origin` must equal `PUBLIC_BASE_URL` exactly (case-insensitive; dev also `http://localhost[:port]`,
  `http://127.0.0.1[:port]`), a missing `Origin` with `Sec-Fetch-Site: cross-site` is 403. A cross-site JSON POST
  needs a CORS preflight, which the server never grants (no CORS headers at all). There are no cookies or sessions to
  ride on.
- Tests: `contact::tests::{json_content_types, production_origins, development_origins}`,
  `tests/contact_api.rs::{non_json_content_types_get_415, origin_checks, content_type_is_checked_before_origin}`.
- Live with curl against the production image:
  - `curl --data-urlencode 'content=hello world' …/api/v1/contact` → **415**
  - `curl -H 'Content-Type: application/json' -H 'Origin: https://evil.example' -d '{}' …` → **403**
  - multipart and `text/plain` (the other CORS-simple types) → 415; `Origin: null` → 403; no `Origin` +
    `Sec-Fetch-Site: cross-site` → 403; same origin → 422 (passes to validation).
- `POST /contact` (plain form post without JS) only answers `303 → /contact`; it never reaches the notifier.

### 5. Captcha — PASS

- `src/domain/token.rs`: MAC = HMAC-SHA256 over `"kozak-in-captcha-v1" || payload` (domain separated), compared with
  `Mac::verify_slice` (constant time). Order: format → MAC → challenge in table → age → replay cache, so only
  correctly signed, in-window tokens consume a nonce.
- TTL 2 h and minimum age 3 s enforced (`TokenError::Expired`/`TooFresh`, future `issued_at` counts as too fresh).
- Single use: nonce inserted on the first verification, right or wrong answer (`wrong_answer_then_replay`,
  `successful_token_cannot_be_reused`). Replay cache capped at 50 000 entries, purged of expired entries at most once
  a minute, fails closed when full; it can only grow through requests that passed the rate limit (≤ 60/h).
- The client cannot choose the challenge: it travels inside the signed payload, and even a correctly signed
  non-table challenge is rejected (`captcha::is_known`).
- Secret: ≥ 32 bytes enforced in production and development (`short_captcha_secret_is_an_error*`); held as keyed HMAC
  state, not raw (`CaptchaSigner`), `Debug` prints `[redacted]`; the config is never rendered. Live: the e2e secret
  string does not occur in the container log (see item 10).
- `tests/fuzz.rs`: 10 000 random strings (raw, token-shaped, `v1.`-prefixed) and 10 000 mutations of a genuine token
  are all rejected; the genuine token still verifies afterwards (garbage did not touch the replay cache) and only
  once.

### 6. Rate limiting — PASS

- `src/ratelimit.rs`: per client IP 5 / 15 min (IPv6 keyed by /64), global 60 / h, global checked first and refunded
  when the per-IP limit denies. Fixed windows on an injectable clock.
- Client IP (`src/client_ip.rs`): only the configured `TRUSTED_CLIENT_IP_HEADER` is read; unset → TCP peer from
  `ConnectInfo`. `X-Forwarded-For` and every other header are ignored (`client_ip.rs` unit tests,
  `tests/rate_limit.rs`). The peer address now comes from `src/server.rs`; `tests/server.rs::per_ip_rate_limit_applies_over_tcp`
  proves the sixth request over real TCP gets 429.
- Memory: each limiter tracks ≤ 10 000 keys (new keys denied beyond that), expired windows purged at most once a
  minute; the global limiter has one key.

### 7. Input limits — PASS

- Body 16 KiB globally (`RequestBodyLimitLayer`; `to_bytes(body, BODY_LIMIT_BYTES)` in the handler), 413 with and
  without `Content-Length` (tests in `security_headers.rs`, `contact_api.rs::oversized_body_gets_413`; live 413).
- Field lengths: name/email ≤ 200, content 5–2000 chars, answer `0..=999999` (`src/domain/validation.rs` tests).
- Request timeout 10 s → 408 (`slow_handler_returns_408_with_security_headers`; live: body never sent → 408 after
  10.0 s). Header read timeout 10 s (F1).
- JSON depth: serde_json's default recursion limit (128); only an object is accepted, unknown fields rejected.
- Weird input: `tests/fuzz.rs` sends 10 000 random byte strings (0–400 bytes, every 100th up to 20 000, every 4th
  starting with `{`, four content types) and 10 000 random JSON values (objects mostly keyed with the real field
  names, random types, strings up to 2 500 chars with control and non-ASCII characters) to `POST /api/v1/contact`.
  All answers are 4xx with a JSON body, nothing is delivered, nothing panics. Seeded RNG, reproducible.
- Rust lints deny `unwrap`/`expect`/`panic` outside tests; `unsafe` is forbidden.

### 8. Path traversal on `/assets` and `/files` — PASS

- Release builds embed the files (rust-embed), so there is no filesystem path at all; debug builds read from disk,
  which is what the tests exercise. `assets::is_safe_path` rejects empty, `.`, `..` and empty segments, a leading
  `/`, backslash and NUL; `/files/{name}` rejects a decoded `/`; invalid percent-encoding → 404.
- `tests/assets.rs::unsafe_and_unknown_paths_are_404` covers `..`, `%2e%2e`, `%2E%2E`, `..%2f`, `./`, `//`, `%5c`,
  `%00`, invalid UTF-8, and (new) double encoding (`%252e%252e`, `%252f`), Unicode look-alike dots (U+2024,
  U+FF0E, U+3002), the overlong `%c0%ae`, `..%5c` variants and encoded absolute paths. All 404 with the HTML error
  page.

### 9. Outbound (Discord) — PASS

- `src/notify/discord.rs`: reqwest with rustls, timeout 5 s, connect timeout 3 s, `redirect::Policy::none()`,
  `User-Agent: kozak-in/<version>`, no retries.
- `allowed_mentions: {"parse": []}`; control characters stripped (all from name/email, ASCII except `\n` from the
  body); text split into ≤ 2000-char messages (unit tests and `tests/discord.rs` with wiremock). Live: the mock
  received `{"username":"kozak.in BOT", …, "allowed_mentions":{"parse":[]}}`.
- No SSRF: the only outbound URL is `DISCORD_WEBHOOK_URL` from the environment; nothing from the request influences
  the target. Production refuses a non-`https://` webhook unless `ALLOW_INSECURE_WEBHOOK=true`
  (`http_webhook_in_production_is_an_error`, `insecure_base_url_flag_does_not_allow_http_webhook`).
- Errors are stripped of the URL (`reqwest::Error::without_url`), the `Debug` of the notifier redacts it
  (`debug_redacts_the_webhook_url`), Discord's response body is never read into logs.

### 10. Logging — PASS

- Log macros near contact data: `grep -rn 'tracing::' src | grep -i 'name\|email\|content\|message'` only finds
  messages about delivery (`chunks`, `error`, `notifier` name). The handler logs `result`, `client` (12 hex of
  SHA-256(ip ‖ secret)) and `status`; `LogNotifier` logs lengths only; `ContactMessage`'s `Debug` prints lengths.
  The access log drops the query string and logs only method, path, status, duration and a truncated UA.
- Live happy path on the production image: a message with name `Zxq Canary`, e-mail `canary-mail@example.org` and
  body `canary secret message body 4711` was delivered (200, mock received it). `docker logs` (73 lines):
  0 matches for the name, e-mail, body marker, the captcha secret, the webhook URL and the client IPs used.
  The submission line reads `{"message":"contact submission","result":"ok","client":"56fbbaf1cf4f","status":200,…}`.

### 11. Errors — PASS

- Error pages show only the code and a fixed message (§6.1). `AppError::Internal` logs its detail and renders the
  generic 500 (`internal_error_hides_the_detail`); `CatchPanicLayer::custom(panic_response)` returns the 500 page,
  never the payload (`panic_returns_500_with_security_headers`, release keeps `panic = "unwind"`).
- Axum rejections are not exposed: the contact API parses its body itself, asset handlers map `PathRejection` to
  404, `ConnectInfo` is optional. 405 has an empty body.

### 12. Container — PASS (one ACCEPTED item)

- `gcr.io/distroless/static-debian12:nonroot` pinned by digest, static musl binary only, `USER 65532:65532`, 15 MB.
  All three base images (`node`, `rust`, distroless) are pinned by digest in the `Dockerfile`.
- No shell: `docker run --entrypoint /bin/sh kozak-in:dev` and `/busybox/sh` both fail (no such file).
- Read-only root works: the e2e stack runs the image with `read_only: true`, `cap_drop: [ALL]`,
  `no-new-privileges` (`docker inspect`: `readonly=true capdrop=[ALL] user=65532:65532`), and `make e2e` /
  `make visual` pass against it.
- Trivy 0.69.3 (`image --input`, vuln + secret scanners) on `kozak-in:dev`: **0 HIGH/CRITICAL**, no secrets.
  ACCEPTED: three `UNKNOWN`-severity Debian advisories in the distroless base (`ca-certificates` DLA-4845-1,
  `tzdata` DLA-4792-1/4854-1/4867-1). The pinned digest is the current upstream `nonroot` tag (checked with
  `docker buildx imagetools inspect`), so there is nothing newer to pin; dependabot's docker update picks up the
  rebuild. `tzdata` is unused (jiff bundles its own tzdb); `ca-certificates` is the trust store rustls uses for the
  Discord call, an outdated bundle can only fail closed. Trivy cannot see the Rust crates in the stripped binary
  (no `cargo auditable` data); `cargo deny check` covers them (item 13).

### 13. Supply chain — PASS

- `make deny` (`cargo deny check`): `advisories ok, bans ok, licenses ok, sources ok` (one duplicate-version
  warning, `syn` 1/2, allowed by `deny.toml`).
- `make audit`: `npm audit --audit-level=high` in `frontend/` and `e2e/`: **found 0 vulnerabilities** in both (also at
  the default level).
- Trivy on the image: see item 12; CI runs Trivy on every built image (HIGH/CRITICAL with a fix fails).
- All 19 `uses:` in `.github/workflows/ci.yml` are pinned to commit SHAs with the tag in a comment; workflow
  `permissions: contents: read`, `packages: write` only in `publish`; checkout with `persist-credentials: false`.
- `.github/dependabot.yml`: cargo, npm (`/frontend`, `/e2e`), github-actions, docker (`/`, `/e2e/mock-discord`),
  weekly.
- `Cargo.lock`, `frontend/package-lock.json`, `e2e/package-lock.json` are committed; builds use `--locked` / `npm ci`.

### 14. Config — PASS

- Production refuses: `http://` `PUBLIC_BASE_URL` without `ALLOW_INSECURE_BASE_URL=true`, `http://` webhook without
  `ALLOW_INSECURE_WEBHOOK=true` (the flags are independent), missing/empty/short `CAPTCHA_SECRET`, missing webhook,
  invalid booleans (a typo fails instead of silently defaulting). Tests in `src/config.rs`
  (`http_webhook_in_production_is_an_error`, `public_base_url_scheme_rules`, `short_captcha_secret_is_an_error`,
  `allow_insecure_base_url_does_not_relax_other_rules`, `insecure_base_url_flag_does_not_allow_http_webhook`, …).
  Both flags log a warning at startup when set.
- `Debug` redaction: `config::tests::debug_output_redacts_secrets`; config errors name the variable, never the value.

### 15. Graceful shutdown — PASS

- `src/main.rs`: SIGTERM/SIGINT flip a watch channel; `server::serve` stops accepting, closes idle connections and
  waits for in-flight requests (hyper-util `GracefulShutdown`); a 10 s grace timer bounds the wait.
- Test: `tests/server.rs::graceful_shutdown_completes_a_slow_request` (a 700 ms handler finishes with 200 after the
  shutdown was triggered mid-request; new connections are refused afterwards).
- Live on the production image: a request with its head sent and half its body withheld; `docker kill -s TERM`;
  4 s later the rest of the body was sent. The request completed with its normal answer (422, the test body was too
  short on purpose; `duration_ms: 3999` in the access log), then `shutdown complete`, exit code 0, 3.6 s after the
  signal.

## Accepted residual risks

- **Contact form availability under abuse.** The global limit (60/h) means three IPs at full per-IP speed can keep
  the form at 429 for everyone. That is the intended trade-off: Discord spam is worse than a temporarily closed form,
  and visitors still have the e-mail address on the page.
- **The captcha is a speed bump, not a bot wall.** The challenge table is public and the answer is a formula, so a
  targeted bot can solve it. Signing, single use, min age and the rate limits bound what such a bot can send.
- **Single replica.** The replay cache and rate limiters live in the process (design §8.4). Two replicas would double
  the limits and let a token be used once per replica. The deployment runs one.
- **`TRUSTED_CLIENT_IP_HEADER` trusts the proxy.** With `CF-Connecting-IP` configured, anybody who can reach the pod
  directly (not through the tunnel) can choose their rate-limit key. The pod port must stay cluster-internal.
- **hyper's own 400/431 responses** carry no security headers (item 1); they have no body.
- **Base image advisories** of `UNKNOWN` severity until distroless republishes (item 12).
