# Visual regression against the PHP baseline

Run the visual spec (`e2e/tests/visual.spec.ts`, baselines from the PHP production site in
`e2e/tests/__screenshots__/`) against the Rust app in Docker and fix CSS/markup until every page matches within the
threshold (design §11.5). This is the proof that the look did not change.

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
Visual spec + 12 baseline PNGs (captured from PHP production), `docker-compose.e2e.yml`, `e2e/run.sh`, all pages
ported.

## Steps
1. Tag the visual tests `@visual`; Makefile `visual`: `e2e-up` → `BASE_URL=http://localhost:8080 ./e2e/run.sh --grep @visual`
   → `e2e-down`. The masks must work on the new markup too (same selectors); external resources are blocked as in
   the functional fixture (masked anyway).
2. Run `make visual`. For each failing page open the diff images in `e2e/test-results/` (Read tool) and fix the
   cause in templates or `assets/css/rewrite.css` — typical causes: whitespace between inline-block elements (Latte
   `{block|strip}` collapsed whitespace in production), self-hosted Raleway vs Google Fonts metrics, MathML vs
   MathJax size (masked, but its box height affects layout — match the height), the honeypot/messages elements
   taking space, missing `ionicons`/font files, `loading="lazy"` images. Never edit the original CSS files from
   `public/`; put overrides in `rewrite.css` and comment why.
3. **Never update the baselines** to make the test pass. The only allowed baseline change: if a difference is caused
   by a deliberate design decision (listed in design.md: e.g. the live banner is gone — it was not shown anyway),
   document it in `docs/rewrite/deviations.md` and widen a mask for that region instead.
4. When all 12 screenshots pass, run `make visual` twice more to confirm stability.

## Verify
`make visual` green 3× in a row; `make e2e` and `make check` still green. In the summary list every fix you made and
the final max diff ratio per page (from the Playwright output).
