# Deviations from design.md

Every intentional difference from `docs/rewrite/design.md`: date, section, what, why.

## 2026-12-12 — §8.2 request id format (task Rewrite 03)

- **What:** a generated `X-Request-Id` is 16 random bytes as 32 lowercase hex characters, not a "UUIDv4-like" id.
- **Why:** the task spec asks for exactly this format; it needs no `uuid` crate, satisfies the accepted-id pattern
  `^[A-Za-z0-9-]{8,64}$` and carries the same 128 bits of randomness.

## 2026-12-12 — §4 tower-http features `request-id`, `set-header` unused (task Rewrite 03)

- **What:** request id and security headers are small hand-written axum `from_fn` middlewares
  (`src/middleware/`), so the `request-id` and `set-header` features of `tower-http` are not enabled.
- **Why:** the spec asks for a hand-written id validator and for header values kept in one place with
  "set `Cache-Control` only when missing" logic; the tower-http layers would add the `uuid` dependency and still
  need custom code around them.

## 2026-12-12 — §3/§8.2 release profile no longer uses `panic = "abort"` (task Rewrite 03)

- **What:** `[profile.release]` drops `panic = "abort"` (added by the scaffold task).
- **Why:** with abort a handler panic kills the process instead of reaching `CatchPanicLayer`, so the "panics caught
  → 500" requirement of §8.2 would only hold in debug builds.
