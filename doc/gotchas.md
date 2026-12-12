# Gotchas

Surprises found during the rewrite (December 2026). Full reasoning for many of them: `docs/rewrite/deviations.md`.
Add new ones here when you hit them.

## Build and toolchain

- **rust-embed misses files added after the last compile** in release builds (debug reads from disk, so tests do not
  notice). `build.rs` has `rerun-if-changed` for `assets` and `frontend/dist`; keep it when adding embedded folders.
- **cargo may not be on PATH** (Botka verification runs from a service environment). The Makefile falls back to
  `~/.cargo/bin/cargo`; in shell commands use `$HOME/.cargo/bin/cargo`.
- **Bare `make` prints help**, it does not run `check`.
- **`tests/frontend.rs` passes silently without a bundle** (prints why). Run `make check` (builds the frontend first),
  not only `cargo test`, before claiming the frontend is covered.
- **TypeScript is pinned to 6.0.3 in `frontend/`** because typescript-eslint 8.75 supports `<6.1.0`. `e2e/` uses
  TypeScript 7 (no eslint there). Do not "fix" the mismatch without checking typescript-eslint.
- **`.dockerignore` is an allowlist.** A new top-level file the build needs (like `build.rs` was) must be re-included
  there, or the image build fails while `cargo build` works locally.
- **Dockerfile `ENV RUSTUP_TOOLCHAIN`** must equal the toolchain inside the `rust:` image; otherwise the copied
  `rust-toolchain.toml` makes rustup download a second toolchain during the build.
- hadolint: `USER` must be numeric (DL3066) and unpinned apt packages need `# hadolint ignore=DL3008`.
- reqwest 0.13 renamed its TLS features: `rustls` (aws-lc-rs, needs a C compiler: `musl-tools` in the Dockerfile),
  not `rustls-tls`.
- `build_info{version}` reports `CARGO_PKG_VERSION` (`0.1.0`), not the git tag; `Cargo.toml` is not bumped on release.

## axum / tower / crates

- **`panic = "abort"` must stay out of `[profile.release]`**: with abort a handler panic kills the process instead of
  reaching `CatchPanicLayer` (works in debug, breaks in production).
- **`axum::serve` has no header read timeout** (axum 0.8): it builds hyper connections without a timer, so hyper's
  default 30 s `header_read_timeout` is silently off and a client can hold a connection open forever by sending a
  partial request head (or nothing). `TimeoutLayer` only starts after the head arrived. `src/server.rs` is the
  replacement; keep using it for every listener (`tests/server.rs` fails without the timer).
- **axum's `Redirect::permanent` is 308.** The site needs 301 → `pages::moved_permanently`.
- **axum's `Path` extractor answers 400 on bad percent-encoding**; asset handlers take `Result<Path<_>, PathRejection>`
  and return 404. `Path` is percent-decoded, so `%2e%2e` arrives as `..` (caught by `is_safe_path`).
- **`MatchedPath` only exists after routing**, but the metrics layer sits outside the router: `mark_route` (route layer)
  writes the template into a slot `track` created. Do not move metrics into the router or 408/413/500 lose their label.
- **The body limit answers before the handler** for a large `Content-Length`: such a request gets 413 even with a wrong
  content type or origin (API steps 1–3 skipped) and is not counted in `contact_submissions_total`.
- **tower-http's default compression predicate compresses woff2 and PDFs**; `src/middleware/compression.rs` has its own
  text-only predicate.
- **mime_guess returns `text/javascript` for `.js`** (RFC 9239), so JS counts as `text/*` for charset and compression.
- **serde's derived struct visitor accepts a JSON array** (fields by position). The contact API requires the body to
  start with `{`.
- **`Hmac::new_from_slice` returns `Result`** although any key length works; with `expect_used` denied, `token.rs`
  derives the 64-byte key block itself and uses the infallible `KeyInit::new` (tested against `new_from_slice`).
- **`AppState::with_clock` rebuilds the notifier** from config (Discord timestamps follow the clock). Call
  `with_notifier` after it, or the capturing notifier is silently replaced.
- **The Prometheus recorder is process-wide** (`OnceLock`): tests in one binary share counters; assert existence only.
- **Discord rejects a message that is blank after trimming** (HTTP 400): the text is `trim_end`ed and whitespace-only
  chunks are dropped.

## Markup and look

- **Whitespace is part of the look.** Production's Latte `{block|strip}` collapsed whitespace; `render()` runs the
  ported minifier on `<body>`. Indentation inside inline runs (e.g. between `<a>` and `<span>`) still matters, and after
  a block tag + comment the next whitespace stays suppressed (`<div> <!-- c --> x` → `<div><!-- c -->x`).
- **Askama filters need `use crate::templates::filters;`** in every module that declares a template struct; the error
  message does not say that.
- **MathML integral size**: Chrome on Linux maps the `math` generic font to FreeSerif (no MATH table), so the ∫ stayed
  small. `assets/css/rewrite.css` names real math fonts and gives `p.integral` MathJax's box height (37.59px with 1em
  margins); without that, everything below the formula moved up 16px in the visual suite.
- **Hotlinked skill GIFs** (imageshack, tumblr) may be dead; keep the URLs as they are, the look was the same on the
  PHP site. Do not widen the CSP for other hosts.
- The error page (`templates/error.html`) does not load the bundle; it has no widgets.
- The visual spec still asserts that no `#live` banner exists: a baseline taken during a Twitch stream (old PHP site)
  would have been wrong. Harmless now.

## Contact form

- **The HTML input is `name="captcha"`, the JSON field is `captcha_answer`.** The client maps it in `payloadOf()`.
- **`Origin` must equal `PUBLIC_BASE_URL` exactly.** `make run` keeps the default `https://kozak.in` but development
  also allows `http://localhost[:port]`/`http://127.0.0.1[:port]`. Opening the dev server under another host name
  (e.g. `http://botel:8080` over the tailnet) gives 403 on submit; set `PUBLIC_BASE_URL` to that origin.
- **JavaScript `trim()`/`\s` differ from Rust's `char::is_whitespace`** (U+FEFF, U+0085). `validate.ts` spells out
  Rust's set so client and server agree.
- A too-fresh token (< 3 s) is not consumed, so a fast retry with the same token works; a wrong answer consumes it.
- After a success the page keeps the spent integral; a second message in the same page view gets "Your challenge has
  expired…" plus a fresh challenge (accepted trade-off).
- Restarting the process empties the replay cache and the rate limiters (single replica assumed, `doc/contact-flow.md`).

## Tests

- **The content tests pin the archived PHP HTML** (`docs/rewrite/reference/`, read-only): counts, order and exact markup
  of every job, skill and talk. Any content change breaks some of them by design; `doc/recipes.md` lists which and how
  to adjust them.
- **Playwright `--update-snapshots` without a value means "changed"**: it rewrites a PNG only when it differs beyond the
  threshold. Two runs with a clean `git status` do not prove determinism; use `--update-snapshots=all` and `diff -r`.
- **`getByRole('link', {name})` fails on the nav links**: the icon font's CSS glyph becomes part of the accessible name,
  and `getByRole` skips links hidden in the closed mobile menu. Use `navLink()` from `e2e/tests/fixtures.ts`.
- **Chromium logs every 4xx fetch as a console error** ("Failed to load resource … 422"); tests that expect an API error
  pass `expectedConsoleErrors`.
- **One e2e run makes ~18 contact API calls from one host**, far over 5 per 15 min: the e2e stack trusts
  `X-E2E-Client-IP` and the fixture sends a unique IP per test. Never set that header name in production.
- The Playwright image's Node major (26 for v1.66) is what runs the tests; keep `@types/node` in `e2e/package.json`
  in line with it.

## CI and release

- `publish` pushes the tarball built and tested in `image`/`e2e`, so the published images carry no buildx provenance
  or SBOM attestations (the docker exporter cannot hold them).
- OCI labels come from the Dockerfile build args (`VERSION`, `REVISION`), not from docker/metadata-action.
- Only `vX.Y.Z` tags are deployed by botel; `:master` is published but not used.
