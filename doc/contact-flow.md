# Contact flow, end to end

## 1. Page render — `GET /contact` (`src/routes/contact.rs::page`)

- `new_challenge(&state)`: `random_challenge(&mut rand::rng())` picks one of the 99 table entries
  (`src/domain/captcha.rs`; all have lower = 2, upper = 4, answer = `60·d3 + 2·d0`), then `state.captcha.issue()`
  signs it. Synchronous on purpose: the thread-local RNG must not live across an `.await`.
- `templates/pages/contact.html` renders the form (`#contact_form_main`, `action="/contact" method="post" novalidate`),
  the integral `templates/partials/integral.html` (`<p class="integral" data-d3 data-d0 data-lower data-upper>` with
  MathML, one line, no whitespace inside the math), the hidden `captcha_token`, the honeypot `website` inside
  `.hp-field` (hidden by `assets/css/rewrite.css`, `tabindex="-1"`, `aria-hidden`), `<noscript>` notice, and the
  empty `#contact_success` slot above the content.
- Response `Cache-Control: no-store`. `POST /contact` (JavaScript off) → `303` back to `/contact`.

## 2. Token (`src/domain/token.rs`)

- `v1.<payload b64url>.<mac b64url>`, payload 32 bytes big-endian: `d3:u16 | d0:u16 | lower:u16 | upper:u16 |
  issued_at:u64 | nonce:[u8;16]`; MAC = HMAC-SHA256(`CAPTCHA_SECRET`, `"kozak-in-captcha-v1" || payload`).
- `verify` order: format/version → base64 (canonical, unpadded) → MAC (constant time, `verify_slice`) → challenge is
  a table entry → age ≥ 3 s (`TooFresh`) → age ≤ 2 h (`Expired`) → replay cache (`Replayed`).
- Only a token that passes everything before the replay check consumes its nonce. So garbage cannot fill the cache,
  and a visitor who submits within 3 s may retry with the same token.
- `ReplayCache`: nonce → token expiry, purge of expired entries at most once a minute on insert, cap 50 000 (full →
  every new nonce rejected as `Replayed`, fail closed).

## 3. Client (`frontend/src/contact/`)

- `index.ts` `init` finds every element (form, `#contact_form_messages`, `#contact_success`, `p.integral`, inputs,
  submit button); if one is missing it does nothing. On submit: `preventDefault`, build the payload. Note the HTML
  input is `name="captcha"` but the JSON field is `captcha_answer`.
- `validate.ts` mirrors `src/domain/validation.rs`: same rules, order, messages, Unicode White_Space trimming and
  scalar-value counting. Errors → rendered locally, no request.
- `api.ts` `submitContact` POSTs JSON to `/api/v1/contact` and checks the response shape at runtime:
  - `200` + `{status:"ok", message}` → success: clear errors, show the flash message in `#contact_success`, `form.reset()`
    (the token input keeps its value because it is also written as `defaultValue`);
  - `422`/`502` with the error shape → render `form_errors` then field `errors`, replace the integral and the token
    with the fresh `captcha` from the response, clear the answer;
  - any other 4xx → its `message`; malformed bodies, other 5xx and network errors → "Could not send message to Tomas.
    Please try to contact him via email.".
- `render.ts` builds everything with DOM APIs and `textContent`; MathML via `createElementNS`. No HTML string sinks
  anywhere (ESLint rule + `frontend/src/no-html-sinks.test.ts`).
- After a success the page still shows the spent integral; a second message in the same page view gets the
  "expired" error plus a fresh challenge. Accepted on purpose.

## 4. API — `POST /api/v1/contact` (`src/routes/contact.rs::api`)

The first failing check wins:

| # | Check | Status | Body / form error | Log `result` |
|---|---|---|---|---|
| 0 | `Content-Length` > 16 KiB (outer `RequestBodyLimitLayer` + `payload_too_large_json`, before the handler) | 413 | `{"status":"error","message":"Invalid form input data. Please try again."}` | none (handler never runs) |
| 1 | rate limit: global 60/h, then per IP 5/15 min | 429 + `Retry-After` | `Too many messages. Please try again later.` | `rate_limited` |
| 2 | `Content-Type` media type is not `application/json` | 415 | `Unsupported content type.` | `unsupported` |
| 3 | `Origin` present and ≠ `PUBLIC_BASE_URL` (dev: also `http://localhost[:port]`, `http://127.0.0.1[:port]`); or no `Origin` and `Sec-Fetch-Site: cross-site` | 403 | `Forbidden.` | `forbidden` |
| 4a | streamed body over 16 KiB / read error | 413 | as row 0 | `malformed` |
| 4b | not a JSON object, unknown/duplicate field, `null` or non-string value | 400 | `Invalid form input data. Please try again.` | `malformed` |
| 5 | field validation (all fields, one error each); missing fields count as empty | 422 | `errors: [{field, message}]` | `invalid` |
| 6 | token malformed / bad MAC | 422 | `It looks like you are trying hack my website. Please try something better!` | `captcha_invalid` |
| 7 | token too fresh / expired / replayed | 422 | `Your challenge has expired. Please solve the new one.` | `captcha_expired` |
| 8 | wrong answer (token already consumed by step 6/7) | 422 | `Your result is incorrect. Have you tried WolframAlpha?` | `captcha_wrong` |
| 9 | honeypot `website` non-empty | 200 (fake success, nothing sent) | success body | `honeypot` |
| 10 | notifier error | 502 | `Could not send message to Tomas. Please try to contact him via email.` | `notify_failed` |
| 11 | delivered | 200 | `{"status":"ok","message":"Wonderful job! Thank You. Your Message has been submitted and I will respond ASAP!"}` | `ok` |

- 422/502 body: `{"status":"error","errors":[…],"form_errors":[…],"captcha":{"token","d3","d0","lower","upper"}}`;
  both arrays always present, `captcha` always a fresh challenge.
- The body is parsed by hand (`serde_json::from_slice` into `ContactRequest` with `deny_unknown_fields`), not with
  axum's `Json`, so axum rejection texts never leak. A leading `{` is required because serde's struct visitor would
  also accept a JSON array.
- All values are trimmed. Field rules: `src/domain/validation.rs` (name/email ≤ 200, no control chars; email exactly
  one `@`, no whitespace; content 5..=2000; answer integer 0..=999999). A field error does not consume the token.
- Every response has `Cache-Control: no-store` and the security headers.

## 5. Notifier (`src/notify/`)

- `state.notifier` is `Arc<dyn Notifier>`: `DiscordNotifier` when `DISCORD_WEBHOOK_URL` is set, `LogNotifier` in
  development without it (logs lengths only), an internal "unavailable" notifier if the HTTP client cannot be built.
- Discord: text `__**NEW MESSAGE - YYYY-MM-DD HH:MM**__\n**Name:** …\n**Email:** …\n\n<body>` (Europe/Prague time);
  all control chars stripped from name/email, ASCII control chars except `\n` from the body (`\r\n` → `\n`); trailing
  whitespace trimmed; split into chunks ≤ 2000 chars (preferring a `\n` in the last 200 chars), blank chunks dropped,
  sent in order. Payload `{"username":"kozak.in BOT","content":…,"allowed_mentions":{"parse":[]}}`.
- reqwest with rustls, timeout 5 s, connect 3 s, no redirects, no retry, `User-Agent: kozak-in/<crate version>`. Any
  non-2xx → `NotifyError` (never contains the URL or the content) → 502.

## 6. What is logged

- One INFO line per submission: `result`, `client` = first 12 hex of SHA-256(ip + `CAPTCHA_SECRET`) (`unknown` without
  an IP), `status`. Plus `contact_submissions_total{result}`.
- On notifier failure an extra WARN with the error and notifier name.
- Never: name, e-mail, message text, token, webhook URL. `ContactMessage`'s `Debug` prints lengths only.

## 7. Rate limiter details (`src/ratelimit.rs`, `src/client_ip.rs`)

- Client IP: first comma-separated entry of `TRUSTED_CLIENT_IP_HEADER` if configured and a valid IP, else the TCP peer.
  IPv4-mapped IPv6 → IPv4. IPv6 is keyed by its /64.
- Fixed windows start at a key's first request (not wall-clock aligned). Denied requests are not counted; a request
  the per-IP limiter denies is refunded to the global limiter. `Retry-After` = seconds until the window ends (≥ 1).
- Memory: expired windows purged at most once a minute; at 10 000 keys a new key is denied (known keys still work).

## 8. Single-replica assumption

The replay cache and both rate limiters live in process memory. With more than one replica a token could be replayed
once per replica and the limits would multiply by the replica count. The deployment runs one replica; scaling out
needs a shared store (e.g. Redis) for both, or sticky routing by client IP. A restart empties both (tokens issued
before a restart can be used once more; acceptable for a contact form).
