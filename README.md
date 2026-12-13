# kozak.in

Personal website of Tomáš Kozák, live at [https://kozak.in](https://kozak.in): an about page, a resumé, talks,
"my setup" and a contact form that sends messages to a Discord channel.

## Architecture

- One Rust binary (axum 0.8, tokio) serves the pages, the static assets, the frontend bundle and the contact API.
- Pages are server-rendered Askama templates (`templates/`); the texts of the resumé and the talks live in
  `content/*.toml`, embedded in the binary and validated at startup.
- CSS, fonts, images and PDFs from `assets/` are embedded too (rust-embed) and served with ETags and
  cache-busting `?v=` URLs. The site has no database and sets no cookies.
- A small TypeScript bundle (`frontend/`, no runtime dependencies) adds the mobile menu, the skill accordion and
  the contact form client.
- The contact API checks a signed integral captcha, rate limits per IP and globally, and posts to a Discord
  webhook. Prometheus metrics are on a separate port.

The rewrite from PHP (Nette) followed the contract in [docs/rewrite/design.md](docs/rewrite/design.md); documentation
for coding agents is in [doc/](doc/) and [CLAUDE.md](CLAUDE.md).

## Quick start

You need Rust (the toolchain from `rust-toolchain.toml`, installed by rustup), Node 24 with npm, and Docker for
the image and the browser tests.

```bash
make run    # cargo run with APP_ENV=development on http://localhost:8080
make up     # the production image with APP_ENV=development on :8080 (metrics on :9090); make down stops it
```

In development the captcha secret is random per process and contact messages are only logged, so nothing needs
to be configured.

## Make targets

`make` (or `make help`) prints this list.

| Target | What it does |
|---|---|
| `check` | everything CI checks without Docker: frontend build, typecheck, lint and vitest, `cargo fmt --check`, clippy with `-D warnings`, `cargo test` |
| `frontend` | builds `frontend/dist/app.js` (runs `npm ci` when `node_modules` is missing or stale) |
| `frontend-check` | typecheck, lint and unit tests of the frontend |
| `fmt` / `fmt-check` | format the Rust code / fail when it is not formatted |
| `lint` | clippy on all targets, warnings are errors |
| `test` | Rust unit and integration tests |
| `run` | the app from the working tree, development mode |
| `build` | the release binary `target/release/kozak-in` |
| `image` | the production Docker image as `kozak-in:dev` |
| `up` / `down` | start / stop the image locally (`docker-compose.yml`) |
| `e2e-up` / `e2e-down` | start / stop the e2e stack: production image plus a mock Discord on :3000 (`docker-compose.e2e.yml`) |
| `e2e` | functional Playwright suite against the e2e stack (starts and always stops it) |
| `visual` | visual regression suite against the committed baselines (same stack handling) |
| `visual-baseline` | re-captures the baseline screenshots from https://kozak.in (see "Visual baselines" below) |
| `security` | `deny` + `audit` + `hadolint` + `actionlint`, the CI job `security` |
| `deny` | cargo-deny: advisories, licenses, bans and sources (`deny.toml`; needs `cargo install cargo-deny --locked`) |
| `audit` | `npm audit --audit-level=high` in `frontend/` and `e2e/` |
| `hadolint` | lints `Dockerfile` and `e2e/mock-discord/Dockerfile` (pinned image) |
| `actionlint` | lints the GitHub Actions workflows (pinned image) |

## Configuration

Environment variables, read once at startup (`src/config.rs`). An invalid value stops the process with exit
code 2 and one log line naming the variable; secret values are never printed.

| Variable | Default | Secret | Meaning |
|---|---|---|---|
| `APP_ENV` | `production` | no | `production` or `development`. Development relaxes: missing `CAPTCHA_SECRET` → random per-process secret (warning), missing webhook → messages are only logged, `http://localhost:*` origins allowed. |
| `LISTEN_ADDR` | `0.0.0.0:8080` | no | public HTTP: pages, assets, API, `/healthz` |
| `METRICS_ADDR` | `0.0.0.0:9090` | no | Prometheus `/metrics` only; an empty string disables the metrics listener |
| `PUBLIC_BASE_URL` | `https://kozak.in` | no | absolute URLs in the sitemap and robots.txt; the allowed `Origin` of the contact API. No trailing slash. |
| `CAPTCHA_SECRET` | required in production | **yes** | HMAC key of the captcha tokens, at least 32 bytes |
| `DISCORD_WEBHOOK_URL` | required in production | **yes** (the URL contains the token) | webhook the contact messages go to; must be `https://` in production |
| `TRUSTED_CLIENT_IP_HEADER` | empty | no | header carrying the real client IP, e.g. `CF-Connecting-IP`. Empty: the TCP peer address is the client IP. Set it only behind a proxy that overwrites the header. |
| `ALLOW_INSECURE_BASE_URL` | `false` | no | `true` allows an `http://` `PUBLIC_BASE_URL` in production (e2e stack only) |
| `ALLOW_INSECURE_WEBHOOK` | `false` | no | `true` allows an `http://` `DISCORD_WEBHOOK_URL` in production (e2e stack only) |
| `RUST_LOG` | `info` | no | tracing filter; logs are JSON lines on stdout |

In production the two secrets come from 1Password through an ExternalSecret in the botel cluster. Never put
real values into git; tests use fake ones.

## Adding content

The resumé and the talks are data, not templates:

| File | Holds |
|---|---|
| `content/experience.toml` | jobs (`[[job]]`), newest first |
| `content/education.toml` | schools (`[[school]]`), optional faculty and thesis link |
| `content/skills.toml` | skill rows (`[[skill]]`) and the tag clouds `other` and `less_used` |
| `content/projects.toml` | projects (`[[project]]`) |
| `content/talks.toml` | talks (`[[talk]]` with `[[talk.link]]` badges), newest first |

Each file starts with a comment describing its fields. To add a talk, copy an existing `[[talk]]` block to the
top of `content/talks.toml`, fill it in, put a picture (if it has no YouTube video) under `assets/images/`, and
run `make check`. A job or a skill works the same way in its file.

Fields ending in `_html` are inserted unescaped, so they may contain links and entities. Everything else is
plain text. The files are validated at startup and in the tests; a mistake stops the app with a list of problems
like these:

- `content/talks.toml: line 12: …` (a TOML syntax error, a missing field or a wrong type, with the line number)
- `talks.toml talk #1: set youtube_id or image` or `set either youtube_id or image, not both`
- `talks.toml talk #1: youtube_id "abc" is not 11 characters of [A-Za-z0-9_-]`
- `talks.toml talk #1: image needs image_alt`
- `experience.toml job #2: logo: asset "images/foo.png" not found in assets/`
- `talks.toml talk #1 link #1: url: "http://…" is not an https:// URL`
- `talks.toml talk #1 link #1: icon "slides" is not a Font Awesome class (fa-…)`
- `skills.toml skill #4: duplicate skill id "ci-cd" (also skill #3)`
- `… description_html contains <script>` / `a style attribute` / `an on*= event handler attribute`
- `… description_html: link "http://…" is neither https:// nor a local /path`
- `… title is empty` / `title has leading or trailing whitespace`

Some tests pin the content to the archived production HTML of the original site (counts, order, exact markup),
so new content also means updating those tests and the visual baseline of the page. [doc/recipes.md](doc/recipes.md)
lists the exact places.

## Testing

| Layer | Where | Run |
|---|---|---|
| Rust unit tests | `#[cfg(test)]` modules next to the code | `make test` |
| Rust integration tests | `tests/*.rs` (router called in-process, fixed clock, capturing notifier, wiremock) | `make test` |
| Frontend unit tests | `frontend/src/**/*.test.ts` (vitest + happy-dom) | `make frontend-check` |
| E2E functional | `e2e/tests/*.spec.ts` (Playwright against the Docker image and a mock Discord) | `make e2e` |
| Visual regression | `e2e/tests/visual.spec.ts`, desktop 1280×800 and mobile 390×844 | `make visual` |

`make check` runs the first three layers. Playwright always runs inside the pinned image
`mcr.microsoft.com/playwright:v<version>-noble` (`e2e/run.sh`), so screenshots match between machines and CI.
CI runs all five layers on every pull request.

### Visual baselines

The PNGs in `e2e/tests/__screenshots__/` were captured from the PHP production site before the rewrite. They are
the proof that the look did not change, and the Rust site matches them pixel for pixel outside the masked
regions (age, experience, footer year, captcha formula, YouTube frames, hotlinked GIFs).

Never update a baseline to make a failing test pass. Re-capturing is allowed only when the page is meant to look
different: new content, or a design change that was asked for. Then re-capture only the affected pages, look at
the new PNGs and say in the commit why they changed:

```bash
make e2e-up
BASE_URL=http://localhost:8080 ./e2e/run.sh tests/visual.spec.ts --grep talks --update-snapshots=all
make e2e-down
```

`make visual-baseline` captures every page from https://kozak.in instead. It is only useful to resynchronise with
what production serves.

## Release

1. Merge to `master`. CI publishes `ghcr.io/kozaktomas/personal-web:master`.
2. Tag the release: `git tag -a vX.Y.Z -m "vX.Y.Z" && git push origin vX.Y.Z`. CI runs every check again and
   publishes `ghcr.io/kozaktomas/personal-web:vX.Y.Z`, the exact image Trivy and the browser tests checked.
3. Bump the image tag in the botel repository (`panbotka/botel`, `k8s/manifests/kozak-in/`); ArgoCD deploys it.

## Security notes

- **CSP** without `unsafe-inline`: scripts, styles, fonts and XHR only from the site itself, images also from two
  GIF hosts, frames only from youtube-nocookie.com. Templates contain no inline scripts, `style=` or `on*=`
  attributes, and a test fails if one appears. The policy lives in `src/middleware/security_headers.rs`.
- **Captcha token**: the challenge travels in an HMAC-SHA256 signed token, valid from 3 s to 2 hours and only once
  (an in-memory replay cache). The client cannot pick its own challenge any more.
- **Rate limits** on the contact API: 5 requests per IP per 15 minutes and 60 per hour in total; then `429` with
  `Retry-After`.
- The contact API accepts only JSON from the site's own `Origin`, at most 16 KiB. Messages are not stored and
  never logged; Discord mentions are disabled and control characters stripped.
- **Metrics** are on port 9090, a separate listener. Do not expose it publicly; the public port does not serve
  `/metrics`.
- The image is distroless and static, runs as uid 65532 and writes nothing, so it works with a read-only root
  filesystem.
- Dependencies are checked by cargo-deny, npm audit and a Trivy image scan in CI; dependabot opens weekly
  updates.
