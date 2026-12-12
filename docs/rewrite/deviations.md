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

## 2026-12-12 — §4/§9 asset hashes from rust-embed, no direct `sha2` yet (task Rewrite 04)

- **What:** `ETag` and the `?v=` hash come from rust-embed's `Metadata::sha256_hash()` instead of hashing with
  `sha2` in our code; `sha2` is not a direct dependency yet (the captcha token task adds it for HMAC).
- **Why:** rust-embed already computes the SHA-256 of every file at compile time (it depends on `sha2` itself), so
  hashing the same bytes again at startup would only duplicate work. The values are the same SHA-256 the design
  asks for.

## 2026-12-12 — §2 compression layer in `src/middleware/compression.rs` (task Rewrite 04)

- **What:** the tower-http `CompressionLayer` is built in its own module `src/middleware/compression.rs` (not listed
  in §2) and applied globally in `apply_layers`. It compresses only `text/*`, JavaScript, JSON, XML, web manifests
  and SVG (gzip + br); fonts, raster images and PDFs are never compressed.
- **Why:** tower-http's default predicate would compress woff2 and PDFs (already compressed). The custom predicate
  needs a home with unit tests, and the middleware directory is where the other global layers live.

## 2026-12-12 — §9 Raleway as one variable woff2 per subset (task Rewrite 04)

- **What:** `assets/fonts/raleway/` holds two variable fonts (`raleway-latin-wght.woff2`,
  `raleway-latin-ext-wght.woff2`, weight axis 100–900) instead of one file per weight.
- **Why:** this is what the Google Fonts CSS2 API serves for `wght@100..900`; two files cover all nine weights with
  the same rendering and fewer requests. The task spec allows it.
