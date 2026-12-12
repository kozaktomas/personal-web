# Migrate static assets and serve them embedded

Move the site's CSS, fonts, images and files from `public/` to `assets/`, drop the unused vendor JavaScript, self-host
the Raleway font, embed everything in the binary and serve it at `/assets/*`, `/files/*` and `/favicon.ico` with
correct caching, ETags and path-traversal safety (design §9).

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
Crate with `build_app` and the security headers middleware.

## Steps
1. `git mv public assets`. Then delete (git rm) all of `assets/js/` (jQuery, Bootstrap JS, owl, isotope, modernizr,
   flexslider, cubeportfolio, downCount, sticky, wow, map, color-switcher, own-menu, main.js) — the TypeScript bundle
   replaces the two widgets later. Keep every CSS, font, image, `img/`, `files/` and favicon byte-identical.
   Also delete `assets/css/ionicons.min.css` ONLY if no template references it — it is referenced in
   `app/templates/@layout.latte`, so keep it. Update `.dockerignore` (remove `/public`) and the PHP Makefile's
   `upload-static` target path (`assets`) so nothing points at `public/`.
   Note: the PHP production site loads assets from static.kozak.in, so the PHP app keeps working.
2. Raleway: download the woff2 files for weights 100–900 (normal style), subsets latin + latin-ext, from the Google
   Fonts CSS API (`https://fonts.googleapis.com/css2?family=Raleway:wght@100..900&display=swap` with a modern
   Chrome User-Agent returns woff2 URLs; a variable font file per subset is fine). Store under
   `assets/fonts/raleway/`, write `assets/css/raleway.css` with matching `@font-face` rules (`font-display: swap`,
   the same `unicode-range`s Google serves) and add `assets/fonts/raleway/OFL.txt` (SIL Open Font License text from
   the google/fonts repo, `ofl/raleway/OFL.txt`).
3. `src/assets.rs`: rust-embed struct over `assets/` (exclude nothing), lookup by path; `pub fn asset_url(path) -> String`
   per §9 (`/assets/<path>?v=<10 hex>`; panics are forbidden: unknown path → returns `/assets/<path>` and logs a
   warning); content-type via `mime_guess` with `; charset=utf-8` for text types; precompute hashes lazily
   (`std::sync::LazyLock<HashMap<..>>`).
4. `src/routes/assets.rs`: `GET /assets/{*path}`, `GET /files/{name}` (maps to `assets/files/<name>`),
   `GET /favicon.ico`. Rules of §9: reject `..` segments, backslashes, NUL, `%2e%2e`-decoded traversal, empty
   segments and a leading `/` → 404; `ETag` + `If-None-Match` → 304 (empty body, ETag repeated); `Cache-Control`
   immutable 1 y only when the query `v` equals the current hash, else `public, max-age=3600`; `HEAD` supported.
   PDFs served as `application/pdf` with `Content-Disposition: inline`.
5. Compression: add tower-http `CompressionLayer` (gzip + br) for text-like types; fonts/images/PDF uncompressed.
6. A placeholder for the future frontend bundle is NOT part of this task.

## Tests
- Unit: `asset_url("css/main.css")` = `/assets/css/main.css?v=` + 10 lowercase hex; hash stable between calls;
  content-type for `.css`, `.woff2` (`font/woff2`), `.svg`, `.png`, `.pdf`, `.ico`.
- Integration `tests/assets.rs`: 200 + body bytes equal to the file on disk for `css/main.css`, `images/me.jpg`,
  `fonts/raleway/*.woff2` (one), `/files/dp.pdf`, `/favicon.ico`; `?v=<correct>` → `immutable`, `?v=wrong` and no `v`
  → `max-age=3600`; If-None-Match with the ETag → 304; `/assets/../Cargo.toml`, `/assets/%2e%2e/Cargo.toml`,
  `/assets/css/..%2fmain.css`, `/assets/` (directory) and `/assets/nope.css` → 404; `Accept-Encoding: gzip` on CSS →
  `content-encoding: gzip`; security headers present on asset responses.
- Grep check in a test or the summary: no file under `assets/` references `fonts.googleapis.com`.

## Verify
`make check` green.

## Out of scope
Templates (the `asset()` helper is wired into Askama by the template tasks), the JS bundle.
