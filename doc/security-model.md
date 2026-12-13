# Security model

The site is public, stateless and has one write path (the contact API). Assets worth protecting: Tomáš's Discord
channel (spam, abuse), the webhook URL (contains a token), the captcha secret, the availability of the site, and
visitors (no XSS, no tracking cookies).

| Threat | Defence | Where | Tests |
|---|---|---|---|
| **CSRF** on the contact API | JSON-only (`415` otherwise, so a plain HTML form cannot post it), `Origin` must equal `PUBLIC_BASE_URL` (dev: localhost), missing `Origin` + `Sec-Fetch-Site: cross-site` → 403. No cookies or sessions exist, so there is nothing to ride on anyway. | `routes::contact::{is_json, origin_allowed}` | `tests/contact_api.rs`, `e2e/tests/http.spec.ts` |
| **XSS** | Askama escapes by default; only `_html` content fields are inserted raw (`|safe`) and they are owner-written and validated (no `<script`, `style=`, `on*=` after any separator, no `javascript:`/`vbscript:`, URL attributes double-quoted and `https://` or local). CSP `default-src 'none'; script-src 'self'; style-src 'self'` without `unsafe-inline`. No inline script/style/handlers in templates. Frontend never uses HTML string sinks. | `src/middleware/security_headers.rs`, `Content::validate`, `frontend/eslint.config.js` | `assert_no_inline_code` in `tests/pages.rs` and per-page tests, `frontend/src/no-html-sinks.test.ts`, e2e fixture fails on CSP violations |
| **Clickjacking** | `frame-ancestors 'none'`, `X-Frame-Options: DENY` | security headers | `tests/security_headers.rs` |
| **Captcha bypass** (client picks an easy challenge, like the PHP site allowed) | Challenge travels inside an HMAC-SHA256 token keyed with `CAPTCHA_SECRET`; only table entries are signed and accepted; MAC compared in constant time. | `src/domain/token.rs` | unit tests in `token.rs`, `tests/contact_api.rs` |
| **Captcha replay / farming** | Token single use (replay cache, consumed on right *and* wrong answers), valid 3 s – 2 h (bots that post instantly fail), cache capped at 50 000 → fail closed. | `ReplayCache` | `token.rs` tests, `tests/contact_api.rs` |
| **Spam** | captcha + honeypot `website` (fake 200, nothing sent, counted as `honeypot`) + rate limits (5/15 min per IP, 60/h global, per-IP denials refunded to global, IPv6 by /64). | `src/ratelimit.rs`, `src/client_ip.rs` | `tests/rate_limit.rs`, `ratelimit.rs` unit tests |
| **IP spoofing to dodge limits** | Only the configured `TRUSTED_CLIENT_IP_HEADER` is read (production: `CF-Connecting-IP`, set by the Cloudflare tunnel); `X-Forwarded-For` is never trusted; first entry only. | `client_ip::client_ip` | `client_ip.rs` unit tests, `tests/rate_limit.rs` |
| **Webhook injection** (mentions, fake header lines, oversize) | `allowed_mentions: {"parse": []}`; control chars stripped (all in name/email, so no extra lines; ASCII except `\n` in body); split ≤ 2000 chars; no redirects. | `src/notify/discord.rs` | `discord.rs` unit tests, `tests/discord.rs` (wiremock) |
| **Path traversal** in assets | Files are embedded (no filesystem access in release); `is_safe_path` rejects `..`, `.`, empty segments, leading `/`, backslash, NUL; `/files/{name}` rejects a decoded `/`; bad percent-encoding → 404. | `src/assets.rs`, `src/routes/assets.rs` | `tests/assets.rs` |
| **DoS** | body limit 16 KiB, timeout 10 s (408), header read timeout 10 s incl. idle keep-alive (slowloris; `src/server.rs`), hyper header/URI limits, bounded maps (10 000 rate-limit keys, 50 000 nonces, purges), metrics labels bounded (route template, `other` method), panics caught → 500 (release keeps unwinding). | `src/lib.rs`, `src/server.rs`, `src/middleware/metrics.rs` | `tests/security_headers.rs`, `tests/server.rs`, `tests/metrics.rs`, `tests/fuzz.rs` |
| **Information leaks** | No `Server`/`X-Powered-By`; error pages never show details; `Config` and `CaptchaSigner` Debug redact secrets; `NotifyError` and reqwest errors stripped of URLs; message content never logged; access log drops the query string. | `src/config.rs`, `src/error.rs`, `src/notify/` | unit tests in each module, `access_log.rs` test |
| **Metrics exposure** | `/metrics` only on `METRICS_ADDR` (9090), a separate listener; the public router has no `/metrics`. Keep 9090 cluster-internal. Its responses carry the security headers too. | `src/routes/metrics.rs` | `tests/metrics.rs`, `e2e/tests/http.spec.ts` |
| **Transport / browser hardening** | HSTS 1 year + subdomains, `nosniff`, `Referrer-Policy: strict-origin-when-cross-origin`, `Permissions-Policy` denies camera/mic/geo/payment/usb/FLoC, COOP/CORP `same-origin`. YouTube embeds use `youtube-nocookie.com`. | security headers | `tests/security_headers.rs` |

## Secrets handling

- `CAPTCHA_SECRET` (≥ 32 bytes, required in production) and `DISCORD_WEBHOOK_URL` (required, `https://` in production)
  come from 1Password vault Botel via ExternalSecret in the botel cluster. Never in git, compose files only hold fake
  e2e values (`docker-compose.e2e.yml`).
- Both are wrapped in `config::Secret` (Debug prints `[redacted]`); config errors name the variable, never the value.
- `CaptchaSigner` stores the keyed HMAC state, not the raw secret. The client hash in logs is salted with the secret,
  so log readers cannot map hashes back to IPs by brute force over the IPv4 space.
- Rotating `CAPTCHA_SECRET` invalidates every open contact page (visitors get the "hack" error once, then a fresh
  challenge in the 422 response).
- Development: a missing secret becomes a random per-process key (warning logged); `ALLOW_INSECURE_BASE_URL` and
  `ALLOW_INSECURE_WEBHOOK` exist only for the e2e stack and log a warning when set.

## Runtime and supply chain

- Image: `gcr.io/distroless/static-debian12:nonroot`, static musl binary only, uid 65532, works read-only; compose
  files add `read_only`, `cap_drop: [ALL]`, `no-new-privileges`. Base images pinned by digest.
- Rust: `#![forbid(unsafe_code)]`, clippy denies `unwrap`/`expect`/`panic`; `cargo deny check` (`deny.toml`:
  RustSec advisories fail, yanked denied, license allowlist, crates.io only, no git sources).
- npm: exact versions with lock files, `npm audit --audit-level=high` for `frontend/` and `e2e/`; the frontend has no
  runtime dependencies at all.
- CI: Trivy scans the built image (HIGH/CRITICAL with a fix → fail); `publish` pushes exactly the scanned and
  e2e-tested tarball; actions pinned to commit SHAs; `permissions: contents: read`, `packages: write` only in
  `publish`; checkout without persisted credentials; hadolint + actionlint.
- Dependabot (`.github/dependabot.yml`): weekly cargo, npm (`frontend/`, `e2e/`), github-actions, docker; minor+patch
  grouped.
- New runtime crates need a written reason (`docs/rewrite/deviations.md` or `doc/gotchas.md`).

The last full review against this model is `docs/security-review.md` (2026-12-12, Rewrite 22).
