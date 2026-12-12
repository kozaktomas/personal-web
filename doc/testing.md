# Testing

## Layers

| Layer | Files | Command | In `make check` | In CI |
|---|---|---|---|---|
| Rust unit | `#[cfg(test)] mod tests` in `src/**` | `make test` | yes | job `rust` |
| Rust integration | `tests/*.rs` + `tests/common/mod.rs` | `make test` (one file: `cargo test --test contact_api`) | yes | job `rust` |
| Frontend unit | `frontend/src/**/*.test.ts` (vitest + happy-dom) | `make frontend-check` | yes | job `frontend` |
| E2E functional | `e2e/tests/{navigation,contact,http}.spec.ts` | `make e2e` | no | job `e2e` |
| Visual regression | `e2e/tests/visual.spec.ts` (`@visual`) | `make visual` | no | job `e2e` |

`make check` builds the frontend first, so the bundle is embedded in the binary under test (`tests/frontend.rs`
skips with a message when `frontend/dist/app.js` is missing, so a bare `cargo test` on a fresh checkout passes).

Test modules and `tests/` start with `#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]`.
Fake values only: `test-secret-…`, `https://discord.invalid/…`.

## Rust integration tests

The router is called in-process with `tower::ServiceExt::oneshot`; no sockets, no network.

| Test file | Covers |
|---|---|
| `tests/pages.rs` | home, my-setup, 404/500 pages, redirects, sitemap, robots, asset links resolve, no inline code, byte-for-byte body vs `docs/rewrite/reference/` |
| `tests/resume.rs`, `tests/talks.rs` | the content pages: entries, order, counts, outline and column vs reference HTML |
| `tests/content.rs` | every TOML entry renders to markup found verbatim in the reference HTML; one phrase per entry |
| `tests/contact_page.rs` | form markup, MathML integral, signed token, honeypot, `no-store`, `POST /contact` 303 |
| `tests/contact_api.rs` | every branch of the API check order, error contract, honeypot, notifier, headers |
| `tests/rate_limit.rs` | 5/15 min per IP, 60/h global, `Retry-After`, client IP from connect info / trusted header |
| `tests/discord.rs` | `DiscordNotifier` against a wiremock server; notifier wiring in `AppState` |
| `tests/security_headers.rs` | headers on every route (`ROUTES`), 404/405/408/413/500 and the metrics listener, no `Set-Cookie`, request id, cache defaults |
| `tests/assets.rs` | bodies, content types, ETag/304, cache headers, path safety, compression |
| `tests/frontend.rs` | `/assets/js/app.js` served, module script tag in the layout |
| `tests/metrics.rs` | metrics router renders series; public router has no `/metrics` |
| `tests/health.rs` | `/healthz`, fallback |
| `tests/server.rs` | the accept loop over real TCP: header read timeout (slowloris, idle, keep-alive), `ConnectInfo` and the per-IP limit, graceful shutdown completes a slow request |
| `tests/fuzz.rs` | 10 000 random byte bodies and 10 000 random JSON values against the contact API (only 4xx + JSON, nothing delivered), random and mutated tokens against the verifier; seeded `StdRng`, ~15 s in debug |

### Helpers (`tests/common/mod.rs`, `mod common;` in a test crate)

- `config_with(&[(k, v)])` — production config with fake secret + webhook, plus overrides.
- `test_state()` (system clock), `state_at("2026-12-10T12:00:00Z")` (frozen `FixedClock`).
- `send(app, request)`, `get(app, uri)`, `get_text(app, uri)` → `(Response, body)`.
- `selector(css)`, `texts(&html, css)` (trimmed, whitespace-collapsed) — `scraper` helpers.
- `assert_no_inline_code(html)` — fails on `<script>` without `src`, `style=`, `on*=`, `javascript:`.
- `element_outline` / `assert_same_outline(rendered, "resume.html", root, skip)` — compares the tag/class tree with
  the reference HTML, ignoring texts and whitespace.
- `asset_links(html)`, `reference_html(name)`, `REFERENCE_ASSET_BASE` (the old static host, normalised away).

### Fixtures and fakes

- **`FixedClock`** (`src/clock.rs`): `FixedClock::new(ts)`, `.set(ts)`, `.advance(SignedDuration)`. Put it in the state
  with `state.with_clock(Arc::new(clock))` (keep an `Arc` clone to move time). It drives age/year, token age and
  rate-limit windows. Tokens need ≥ 3 s age: issue, then `advance(10)` before submitting (see the `Harness` in
  `tests/contact_api.rs`).
- **`CapturingNotifier`** (`src/notify/capture.rs`, feature `test-util`, enabled for `tests/` by the crate's
  dev-dependency on itself): `new()`, `failing()`, `set_failing(bool)`, `messages()`. Install with
  `.with_notifier(Arc::new(n))` **after** `.with_clock(...)` (which rebuilds the notifier from config).
- **wiremock** (`tests/discord.rs`): a `MockServer` as the webhook; config must allow its `http://` URL
  (`APP_ENV=development` or `ALLOW_INSECURE_WEBHOOK=true`).
- **Client IP**: insert `ConnectInfo(SocketAddr)` into the request extensions or wrap the app with
  `MockConnectInfo` (`tests/rate_limit.rs`). Without either only the global limit applies and the log says
  `client=unknown`.
- Test-only routes: `routes::router(state).route(...)` then `apply_layers(...)` (see `test_app` in
  `tests/security_headers.rs`: `/panic`, `/slow`, `/echo`).
- The metrics recorder is process-wide: assert that a series exists, never exact counts.

## Frontend tests (`frontend/`)

- vitest + happy-dom (`frontend/vitest.config.ts`, `restoreMocks: true`), files next to the code.
- Build fixtures with `setBody(html)` / `clearBody()` from `frontend/src/test-support/dom.ts` (DOMParser, so no
  `innerHTML` even in tests). `frontend/src/no-html-sinks.test.ts` scans all sources for HTML sinks.
- `frontend/src/contact/index.test.ts` mocks `fetch`; the MathML test compares the client-built integral with
  `templates/partials/integral.html`.

## Playwright (`e2e/`)

- Always through `e2e/run.sh`: it runs `npx playwright test` in `mcr.microsoft.com/playwright:v<version>-noble`, the
  version read from `@playwright/test` in `e2e/package.json`, with host networking. It reinstalls `node_modules`
  inside the container when the marker does not match. Extra args pass through
  (`./e2e/run.sh tests/contact.spec.ts --grep honeypot`).
- Stack: `make e2e-up` = `docker-compose.e2e.yml`: the production image (`APP_ENV=production`, fake secret,
  `ALLOW_INSECURE_*`, `TRUSTED_CLIENT_IP_HEADER=X-E2E-Client-IP`) on 127.0.0.1:8080 and the mock Discord on :3000
  (`POST /webhook` records, `GET /messages` lists, `DELETE /messages` clears, `GET /healthz`).
- Projects `desktop` (1280×800) and `mobile` (390×844); `http.spec.ts` runs on desktop only; workers 1, no retries.
- Shared fixture `e2e/tests/fixtures.ts` (import `test`, `expect` from `./fixtures.js`):
  - fails the test on console errors, page errors, failed requests, app responses ≥ 400 (outside the API), CSP
    violations and requests to unknown hosts; YouTube and the GIF hosts are answered locally (1×1 GIF / 204);
  - options `expectedConsoleErrors: RegExp[]` and `expectedErrorPaths: string[]` (`test.use({...})`);
  - `clientIp`: a unique IP per test, sent as `X-E2E-Client-IP` by `page` and `request`, so the per-IP limit never
    carries over; tests of the limit itself send a fixed IP;
  - helpers `openNavIfCollapsed(page)`, `navLink(page, label)`, `clickNav(page, label)` (links are located by text,
    not accessible name: the icon-font glyph is part of the name).

## Debugging a visual diff

1. Run `make visual` (or the single page: `make e2e-up`, then
   `BASE_URL=http://localhost:8080 ./e2e/run.sh tests/visual.spec.ts --grep resume`, then `make e2e-down`).
2. Look at `e2e/test-results/<test>/`: `*-actual.png`, `*-expected.png`, `*-diff.png` (red = different pixels), and the
   HTML report `e2e/playwright-report/index.html` (open the file in a browser). In CI the job `e2e` uploads both as
   the artifact `playwright-report` on failure.
3. Masked regions (age, experience, footer year, captcha paragraph, iframes, `img.skill-gif`) are painted over; a
   diff there means the mask moved, i.e. the layout above it changed height.
4. Typical causes: whitespace between inline elements (check the minifier and template indentation inside inline
   runs), a missing/renamed CSS class (compare with `docs/rewrite/reference/*.html`), font loading (the spec waits for
   `document.fonts.ready`), box height of the MathML integral (`p.integral` in `assets/css/rewrite.css`).
5. Fix the code, not the baseline. Threshold is `maxDiffPixelRatio: 0.01` per page; today all 12 screenshots match
   pixel for pixel, so even a small diff is a real change.
6. Baselines are re-captured only for a requested visible change (`README.md` "Visual baselines"). Note that
   `--update-snapshots` without a value only rewrites PNGs that differ beyond the threshold; use `=all` to force.
