# kozak.in

Personal website of Tomáš Kozák, production at [https://kozak.in](https://kozak.in).

One Rust binary (axum + Askama) with the content in `content/*.toml`, the templates in `templates/` and the static
assets embedded from `assets/`; a small TypeScript bundle (`frontend/`) adds the menu, the skill accordion and the
contact form. The design contract is [docs/rewrite/design.md](docs/rewrite/design.md).

## Development

`make help` lists the targets. The usual ones:

- `make check`: frontend build, typecheck, lint and tests, `cargo fmt --check`, clippy and `cargo test` (what CI runs)
- `make run`: the app from the working tree on http://localhost:8080
- `make image`, `make up` / `make down`: the production Docker image, locally on :8080
- `make e2e`, `make visual`: Playwright functional and visual regression suites against the image

CI (`.github/workflows/ci.yml`) runs all of them and publishes `ghcr.io/kozaktomas/personal-web` on `master` and on
`v*` tags.
