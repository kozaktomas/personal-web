# Rate limiting and Prometheus metrics

Protect the contact API (and the Discord webhook behind it) with per-IP and global rate limits (design §8.3), and
expose Prometheus metrics on a separate listener (design §5 METRICS_ADDR) so they are not reachable through the
public tunnel.

## Context (read first)

Part of the kozak.in rewrite from PHP (Nette) to Rust + TypeScript in repo `personal-web`. The binding contract is
`docs/rewrite/design.md` (section numbers below refer to it); facts about the PHP implementation are in
`docs/rewrite/facts.md`. Read both before you start. The PHP code (`app/`, `public/`) is the source of truth for
markup and texts until it is removed; after removal use `git show 29c0a25:<path>`.

## Ground rules

- Branch: work on `rust-rewrite`. Start: `git checkout rust-rewrite` (if not on it) and `git pull --ff-only`.
  End: commit, then `git push -u origin rust-rewrite`. Never push to `master`, never force-push, never open a PR
  unless this spec says so.
- Guard: if a prerequisite named under "Requires" is missing from the tree, do not build it yourself as a side quest
  beyond what this spec asks — stop, write what is missing into the task summary and fail the task.
- Rust is installed for the user in `~/.cargo/bin` (it may not be on PATH: use `$HOME/.cargo/bin/cargo` or
  `source "$HOME/.cargo/env"`). Run `make check` before committing (as a Botka task: through the Botka verification
  tool `start_verification`, see the user-level CLAUDE.md). Commit only a green tree.
- Deviations from design.md go into `docs/rewrite/deviations.md` (date, section, what, why).
- No secrets in git; tests use fake values.

## Requires
Contact API with the rate-limit hook point, `Clock`, `Config` with `TRUSTED_CLIENT_IP_HEADER` and `METRICS_ADDR`.

## Steps
1. `src/ratelimit.rs`: `FixedWindowLimiter { limit, window, clock }` with `check(key) -> Decision { allowed, retry_after_secs }`,
   per-key map with eviction per §8.3 (purge at most once per minute, cap 10 000 keys → deny new keys), and a
   single-key global limiter. Two instances in `AppState`: per-IP 5 / 15 min, global 60 / 1 h.
2. `src/client_ip.rs`: client IP from `TRUSTED_CLIENT_IP_HEADER` (only if configured; must parse as `IpAddr`; a
   comma list → take the first entry; invalid → fall back to the peer address) else
   `ConnectInfo<SocketAddr>` peer IP. The server must be started with `into_make_service_with_connect_info`; tests
   inject `ConnectInfo` via request extensions (`MockConnectInfo` layer). IPv6 keys are the /64 prefix.
3. Wire into the contact handler hook (step 1 of §7): global check first, then per-IP; on deny → 429 JSON of §7 with
   `Retry-After`. Only POSTs to `/api/v1/contact` count.
4. Metrics (`src/telemetry.rs`): `metrics-exporter-prometheus` recorder installed once (guard against double install
   in tests — build a `PrometheusHandle` per process via `OnceLock`, or use a non-global recorder in tests).
   Metrics: `http_requests_total{method,route,status}` (route = matched path template, `unmatched` for 404s — never
   raw paths), `http_request_duration_seconds{method,route}` histogram, `contact_submissions_total{result}` (results
   as in the contact log line, plus `rate_limited`), `build_info{version}` gauge = 1.
5. Second listener in `main.rs` on METRICS_ADDR serving only `GET /metrics` (text format 0.0.4); skipped when
   METRICS_ADDR is empty; shuts down gracefully with the main server. The public router must NOT expose `/metrics`.

## Tests
- Unit (FixedClock): 5 allowed, 6th denied with retry_after ≤ 900; after the window passes → allowed again; global
  limiter 60/h; key cap: 10 001st new key denied; purge removes expired windows.
- client_ip: header configured + valid → header IP; header `1.2.3.4, 10.0.0.1` → 1.2.3.4; garbage → peer; header
  not configured but present → peer (spoofing ignored); IPv6 → /64 key.
- Integration: 6 POSTs from the same IP → the 6th is 429 with `Retry-After` and exact JSON; different IP still
  allowed; 61 POSTs from different IPs → 429 (global); GET /contact is not limited.
- `/metrics` on the public router → 404; the metrics router returns text containing `http_requests_total` and
  `contact_submissions_total` after a request.

## Verify
`make check` green; `make run` → `curl localhost:9090/metrics` shows the metrics; `curl localhost:8080/metrics` 404.
