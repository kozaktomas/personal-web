# CLAUDE.md — personal-web (kozak.in)

Tomáš's personal website https://kozak.in: one Rust binary (axum + Askama) serving server-rendered pages, embedded
assets, a tiny TypeScript bundle and a JSON contact API (signed integral captcha → Discord). No DB, no cookies.
Human docs: `README.md`. Agent knowledge base: `doc/` (start there, not with the big source files).

## Golden rules

1. **The look must not change.** The visual suite (`make visual`, baselines in `e2e/tests/__screenshots__/`,
   captured from the PHP production site) is the judge. Same URLs, same texts.
2. **Never update visual baselines to make a test pass.** Re-capture only for a requested visible change (new
   content, asked-for redesign), only the affected pages, and say why in the commit (`README.md` "Visual baselines").
3. **No inline script or style**: no `<script>` without `src`, no `style=`, no `on*=` in templates or `_html`
   content. The CSP (`src/middleware/security_headers.rs`) has no `unsafe-inline`; tests enforce it.
4. **Content lives in TOML** (`content/*.toml`), not in templates. Texts of the original site are kept verbatim.
5. **Every route needs integration tests and a security-header test**: add it to `ROUTES` in
   `tests/security_headers.rs` and give it its own `tests/<area>.rs` coverage.
6. Rust lints deny `unwrap`/`expect`/`panic` outside tests; no `unsafe`. New runtime crates need a reason in
   `docs/rewrite/deviations.md` (the historical log of choices; keep appending there or in `doc/gotchas.md`).
7. Never log contact message content, name or e-mail; never put secrets in git (tests use `test-secret-…`,
   `https://discord.invalid/…`).
8. When a change makes a `doc/` page wrong, fix the page in the same commit.

## Commands

- `make check` — the gate (frontend build + typecheck + lint + vitest, fmt, clippy `-D warnings`, cargo test).
  As a Botka task run it through `start_verification`, not directly.
- `make run` — dev server on :8080 (`APP_ENV=development`, random captcha secret, messages only logged).
- `make e2e` / `make visual` — Playwright functional / visual suites against the Docker image (slow, need Docker).
- `make security` — cargo-deny, npm audit, hadolint, actionlint.
- Cargo may not be on PATH: the Makefile falls back to `~/.cargo/bin/cargo`; call it as `$HOME/.cargo/bin/cargo`.
- `make` alone prints all targets.

## Knowledge base (`doc/`)

| File | Read when |
|---|---|
| `doc/codemap.md` | you need to find where something lives or where to add a route, page, notifier, metric |
| `doc/request-flow.md` | touching middleware, errors, caching, assets, request ids or logging |
| `doc/contact-flow.md` | touching the contact form, captcha, rate limits or Discord |
| `doc/security-model.md` | anything security-relevant: CSP, CSRF, captcha, limits, secrets, supply chain |
| `doc/testing.md` | writing or debugging tests (Rust helpers, vitest, Playwright, visual diffs) |
| `doc/recipes.md` | step lists: add a page/talk/form field/CSP source, bump Rust/Node/Playwright |
| `doc/gotchas.md` | before debugging anything odd; surprises found during the rewrite |

History: `docs/rewrite/design.md` (original contract, now historical), `docs/rewrite/deviations.md`,
`docs/rewrite/facts.md` (the PHP site; its code is in git at `29c0a25`).

## Release

Tag `vX.Y.Z` (annotated) → CI publishes `ghcr.io/kozaktomas/personal-web:vX.Y.Z` → bump the tag in
`panbotka/botel` (`k8s/manifests/kozak-in/`). Never push to `master` directly from a task branch without being asked.
