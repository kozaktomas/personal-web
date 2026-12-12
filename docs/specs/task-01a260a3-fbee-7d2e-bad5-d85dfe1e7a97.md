# Docker image and compose files

Package frontend + backend into one small, non-root, read-only-friendly image (design §12) and add compose files for
local development and for e2e tests with a mock Discord server.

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
`make check` green with frontend build; `kozak-in healthcheck` subcommand; METRICS_ADDR listener.

## Steps
1. Replace the root `Dockerfile` (the PHP one; PHP dev files under `docker/` stay until the PHP removal task) with
   the multi-stage build of §12:
   - stage `frontend`: `node:24-bookworm-slim`, copy `frontend/package*.json` → `npm ci` → copy sources →
     `npm run build`;
   - stage `build`: `rust:<channel from rust-toolchain.toml>-bookworm`, `rustup target add x86_64-unknown-linux-musl`,
     `apt-get install -y --no-install-recommends musl-tools`; dependency caching (copy `Cargo.toml`/`Cargo.lock`,
     build a dummy `src/main.rs`+`src/lib.rs`, then copy real sources) or BuildKit cache mounts
     (`--mount=type=cache,target=/usr/local/cargo/registry` and `/app/target`) — prefer cache mounts; copy
     `frontend/dist` from stage 1 before `cargo build --release --locked --target x86_64-unknown-linux-musl`;
   - final: `gcr.io/distroless/static-debian12:nonroot` pinned by digest (comment with the tag), copy the binary to
     `/kozak-in`, `USER 65532:65532`, `EXPOSE 8080 9090`, `ENV APP_ENV=production`, `HEALTHCHECK` per §12,
     `ENTRYPOINT ["/kozak-in"]`, OCI labels with `ARG VERSION` / `ARG REVISION`.
   Base images (`node`, `rust`) also pinned by digest with the tag in a comment (dependabot updates them).
2. `.dockerignore`: allowlist style — ignore everything (`*`) then re-include `Cargo.toml`, `Cargo.lock`,
   `rust-toolchain.toml`, `askama.toml`, `src/`, `templates/`, `content/`, `assets/`, `frontend/` (minus
   `frontend/node_modules`, `frontend/dist/*` except `.gitkeep`).
3. `docker-compose.yml` (dev): service `app` built from the Dockerfile, ports `8080:8080`, `9090:9090`,
   `APP_ENV=development`, `read_only: true`, `cap_drop: [ALL]`, `security_opt: [no-new-privileges:true]`,
   `user: 65532:65532`.
4. `e2e/mock-discord/`: a tiny dependency-free Node HTTP server (`server.mjs`, Node 24 stdlib only) —
   `POST /webhook` records `{received_at, body}` and returns 204; `GET /messages` → JSON array; `DELETE /messages`
   clears; `GET /healthz` → 200; plus its `Dockerfile` (`node:24-alpine` pinned by digest, non-root).
5. `docker-compose.e2e.yml`: `mock-discord` + `app` (image `kozak-in:e2e` built from the Dockerfile; `APP_ENV=production`,
   `PUBLIC_BASE_URL=http://localhost:8080` — allow `http://` in production ONLY when an explicit
   `ALLOW_INSECURE_BASE_URL=true` is set: add that tiny config option to `src/config.rs` with a test and document it
   in design §5 via deviations.md —, `CAPTCHA_SECRET` fake 40-char value, `DISCORD_WEBHOOK_URL=http://mock-discord:3000/webhook`
   (same: allowed only with `ALLOW_INSECURE_WEBHOOK=true`, tested), `read_only`, `cap_drop`, healthchecks; app depends
   on mock-discord healthy). Ports 8080 and 3000 published to localhost.
6. Makefile: `image` (`docker build -t kozak-in:dev --build-arg VERSION=dev --build-arg REVISION=$(git rev-parse HEAD) .`),
   `up`/`down` for docker-compose.yml, `e2e-up`/`e2e-down` for the e2e compose (`up -d --build --wait`).

## Checks (run them, paste the outputs in the summary)
- `make image` succeeds; `docker image inspect` → size < 40 MB, `Config.User` = `65532:65532`.
- `docker run --rm --read-only kozak-in:dev` without env → exits 2 with a config error naming `CAPTCHA_SECRET`.
- `make e2e-up` → both containers healthy; `curl -s localhost:8080/healthz` → ok; `curl localhost:8080/` has the
  security headers; `curl localhost:8080/assets/js/app.js` 200; `make e2e-down`.
- `docker run --rm --entrypoint /kozak-in kozak-in:dev healthcheck` → exit 1 (nothing listening) proves the
  subcommand exists.
- hadolint (run via `docker run --rm -i hadolint/hadolint < Dockerfile`) reports nothing above `info`.

## Out of scope
Playwright tests (next tasks), CI.
