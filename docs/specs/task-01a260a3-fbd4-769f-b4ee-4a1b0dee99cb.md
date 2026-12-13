# Contact API endpoint

Implement `POST /api/v1/contact` exactly per design §7: CSRF defences (JSON-only + Origin check), body limits,
field validation with the original messages, signed captcha verification, honeypot, notifier call, and the error
contract that always returns a fresh challenge.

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
`CaptchaSigner` (token.rs), `Notifier` + `CapturingNotifier` (`test-util` feature), security middleware.
(Rate limiting is a separate later task — leave a clearly named hook point, e.g. a `check_rate_limit` call that
currently always allows, in the order position §7 step 1.)

## Steps
1. `src/domain/validation.rs`: `ContactInput` (trimmed strings) → `Result<ValidContact, Vec<FieldError>>`
   implementing the table of §7 (all field errors collected; exact messages; char counts; control-char rule for
   name/email; captcha_answer parsed as integer 0..=999999, leading `+`/spaces rejected as "Really?").
2. `src/routes/contact.rs`: handler with the check order of §7 (1 rate-limit hook, 2 content-type → 415,
   3 Origin/Sec-Fetch-Site → 403, 4 413/400 for body/JSON problems — use a custom extractor so axum's default
   rejection texts never leak), then validation → 422, token → 422 messages per §7 steps 5–7, honeypot → fake 200,
   notifier error → 502, success → 200. Every 422/502 body includes `errors`, `form_errors` and a fresh `captcha`
   object (`token`, `d3`, `d0`, `lower`, `upper`). `Cache-Control: no-store`.
3. Development mode: Origin `http://localhost:<port>` and `http://127.0.0.1:<port>` allowed in addition to
   PUBLIC_BASE_URL.
4. Logging: one INFO line per submission with `result` (ok, honeypot, invalid, captcha_wrong, captcha_invalid,
   captcha_expired, notify_failed, forbidden, unsupported) and `client` = first 12 hex of SHA-256(ip ‖ secret).
   Never log name/e-mail/content.

## Tests (`tests/contact_api.rs`; FixedClock, fixed secret, CapturingNotifier)
Helper: GET /contact (or issue directly) → token + challenge; advance clock 10 s; POST JSON.
- happy path → 200 + exact success JSON; CapturingNotifier received exactly name/email/content (trimmed).
- `text/plain` body → 415; `application/x-www-form-urlencoded` → 415.
- `Origin: https://evil.example` → 403; no Origin + `Sec-Fetch-Site: cross-site` → 403; no Origin, no
  Sec-Fetch-Site → allowed; `Origin: https://kozak.in` → allowed.
- 17 KiB body → 413; `{` → 400 with the generic message; unknown field → 400; number instead of string → 400.
- empty content → 422 errors `[content: "Write something."]`; "abcd" → min-length message; 2001 chars → max
  message; name 201 chars; email "foo" → "Please enter a valid e-mail address."; email "a b@c.d" invalid; empty email
  OK; captcha "" → "Please calculate definite integral"; "-1", "1000000", "12a" → "Really?"; several invalid fields at
  once → all errors returned; notifier not called.
- wrong answer → 422 form error WolframAlpha message; retrying the same token with the right answer → 422 expired
  message (single use).
- tampered token → "It looks like you are trying hack my website. Please try something better!"; token 1 s old →
  expired message; 2 h + 1 s old → expired message.
- honeypot "http://spam" with valid everything → 200 success JSON, notifier NOT called.
- notifier failing → 502 with the "Could not send message to Tomas…" form error.
- every 422/502 response has a `captcha.token` that verifies (after advancing the clock) — fresh challenge.
- responses carry security headers + `Cache-Control: no-store`.

## Verify
`make check` green; manual: `make run` (development) and a curl POST with a token scraped from /contact → 200 and
the LogNotifier line in the log (paste the curl in the summary, no secrets).
