# TypeScript frontend toolchain + collapse widgets

Create the `frontend/` TypeScript project (design §10), bundle it with esbuild into `frontend/dist/app.js`, embed
the bundle in the Rust binary at `/assets/js/app.js`, and replace the two jQuery/Bootstrap widgets: the mobile menu
toggle and the resumé skill accordion. Wire the frontend checks into `make check`.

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
Layout that renders the `<script type="module">` tag when `js/app.js` exists, embedded assets (`src/assets.rs`),
resumé page with skill rows.

## Steps
1. `frontend/package.json` (private, `"type": "module"`), exact devDependencies per §10, scripts:
   `typecheck` (`tsc --noEmit`), `lint` (`eslint .`), `test` (`vitest run`), `build` (`node build.mjs`).
   `package-lock.json` committed. `tsconfig.json` per §10. `eslint.config.js` with `@eslint/js` recommended +
   `typescript-eslint` strictTypeChecked. `build.mjs`: esbuild bundle `src/main.ts` → `dist/app.js`, ES2022, ESM,
   minify, `legalComments: 'none'`, sourcemap only when `NODE_ENV=development`.
2. `frontend/dist/.gitkeep` committed; `.gitignore`: `frontend/node_modules/`, `frontend/dist/*`, `!frontend/dist/.gitkeep`.
3. Rust: second rust-embed folder `frontend/dist/` merged into the asset lookup under `js/` (so `asset("js/app.js")`
   works and `/assets/js/app.js` is served with the §9 caching rules). `cargo build` must succeed with only
   `.gitkeep` present (the script tag is then omitted).
4. `src/main.ts` + `src/nav.ts` + `src/accordion.ts` per §10: menu button `.navbar-toggle[data-target="#nav-tabis"]`
   toggles `in` on `#nav-tabis` and `collapsed` on the button, sets `aria-expanded`; accordion: links
   `a[data-toggle="collapse"][href^="#"]` toggle `in` on the target and `collapsed` on the link, `aria-expanded`,
   `preventDefault`; multiple panels may be open (as Bootstrap without `data-parent`). Each module exports an
   `init(root: ParentNode)` returning a cleanup function; `main.ts` calls them on DOMContentLoaded.
5. Makefile: `frontend` target (`cd frontend && npm ci` when `node_modules` is missing or `package-lock.json` is
   newer, then `npm run build`); `frontend-check` (typecheck, lint, test); `check` = `frontend frontend-check
   fmt-check lint test` (frontend built first so the bundle is embedded).

## Tests
- vitest + happy-dom: nav toggles classes and aria-expanded twice (open/close); accordion opens two panels
  independently; clicking a link whose target does not exist does nothing and does not throw; cleanup removes
  listeners.
- Rust integration: after `make frontend`, `/assets/js/app.js` → 200 `application/javascript; charset=utf-8`;
  `/resume` contains the module script tag with `?v=`. (Guard the test so it is skipped with a clear message when the
  bundle is absent — `make check` always builds it, so in CI it runs.)

## Verify
`make check` green; agent-browser (private session) on `make run`: on a 390 px wide viewport the MENU button opens
and closes the nav; on /resume clicking "GoLang" expands its GIF panel. Note it in the summary.
