# Rust app (kozak-in). Works without ~/.cargo/bin on PATH (Botka verification runs from a service environment).
CARGO ?= $(shell command -v cargo 2>/dev/null || echo $(HOME)/.cargo/bin/cargo)

# Linters run from pinned images, identical locally and in CI (job `security`, .github/workflows/ci.yml).
HADOLINT_IMAGE ?= hadolint/hadolint:v2.16.1@sha256:e34c5043282e5d76212d5aff8e0cf002fb9348d6ccf19bd487b4a4675a16ff6d
ACTIONLINT_IMAGE ?= rhysd/actionlint:1.7.12@sha256:b1934ee5f1c509618f2508e6eb47ee0d3520686341fec936f3b79331f9315667

.PHONY: check frontend frontend-check fmt fmt-check lint test run build e2e visual visual-baseline \
	image up down e2e-up e2e-down security deny audit hadolint actionlint help

## help: list the targets with a one-line description
help:
	@grep -E '^## [a-z0-9/-]+:' $(MAKEFILE_LIST) | sed -e 's/^## //' \
		| awk '{ i = index($$0, ": "); printf "  %-22s %s\n", substr($$0, 1, i - 1), substr($$0, i + 2) }'

## check: everything CI checks; the frontend is built first so the bundle is embedded in the binary under test
check: frontend frontend-check fmt-check lint test

## frontend: build frontend/dist/app.js (npm ci when node_modules is missing or older than package-lock.json)
frontend: frontend/node_modules/.package-lock.json
	cd frontend && npm run build

# npm ci writes node_modules/.package-lock.json, so its mtime says when the install last ran.
frontend/node_modules/.package-lock.json: frontend/package-lock.json frontend/package.json
	cd frontend && npm ci
	@touch $@

## frontend-check: typecheck, lint and unit-test the frontend
frontend-check: frontend/node_modules/.package-lock.json
	cd frontend && npm run typecheck
	cd frontend && npm run lint
	cd frontend && npm test

## security: the checks of the CI job `security` (needs network and docker; not part of `check`)
security: deny audit hadolint actionlint

## deny: advisories, bans, licenses and sources of the Rust dependencies (deny.toml)
# Needs cargo-deny: cargo install cargo-deny --locked
deny:
	$(CARGO) deny check

## audit: known vulnerabilities (high and critical) in the frontend and e2e npm lock files
audit:
	cd frontend && npm audit --audit-level=high
	cd e2e && npm audit --audit-level=high

## hadolint: lint the production and mock Discord Dockerfiles
hadolint:
	docker run --rm -i $(HADOLINT_IMAGE) < Dockerfile
	docker run --rm -i $(HADOLINT_IMAGE) < e2e/mock-discord/Dockerfile

## actionlint: lint the GitHub Actions workflows (the image bundles shellcheck for `run:` scripts)
actionlint:
	docker run --rm -v "$(CURDIR):/repo:ro" -w /repo $(ACTIONLINT_IMAGE)

## fmt: format the Rust code in place
fmt:
	$(CARGO) fmt

## fmt-check: fail when the Rust code is not formatted
fmt-check:
	$(CARGO) fmt --check

## lint: clippy on all targets, warnings are errors
lint:
	$(CARGO) clippy --all-targets --locked -- -D warnings

## test: the Rust unit and integration tests
test:
	$(CARGO) test --locked

## run: the app with APP_ENV=development from the working tree (cargo run)
run: frontend
	APP_ENV=development RUST_LOG=debug $(CARGO) run

## build: the release binary target/release/kozak-in
build: frontend
	$(CARGO) build --release --locked

## image: the production image as kozak-in:dev (multi-stage Dockerfile, builds the frontend itself)
image:
	docker build -t kozak-in:dev --build-arg VERSION=dev --build-arg REVISION=$$(git rev-parse HEAD) .

## up/down: the image with APP_ENV=development on :8080 (metrics :9090), docker-compose.yml
up:
	docker compose up -d --build --wait

down:
	docker compose down

## e2e-up/e2e-down: production image + mock Discord (:3000) for Playwright, docker-compose.e2e.yml
e2e-up:
	docker compose -f docker-compose.e2e.yml up -d --build --wait

e2e-down:
	docker compose -f docker-compose.e2e.yml down

## e2e: functional Playwright suite against the e2e stack (pinned Docker image, e2e/run.sh); not part of `check`
## because it is slow. Starts the stack, runs everything except @visual, always tears the stack down and keeps the
## exit code of the test run.
e2e:
	@status=0; \
	$(MAKE) --no-print-directory e2e-up && BASE_URL=http://localhost:8080 ./e2e/run.sh --grep-invert @visual \
		|| status=$$?; \
	$(MAKE) --no-print-directory e2e-down; exit $$status

## visual: visual regression (@visual) against the production baselines in e2e/tests/__screenshots__
## (design.md §11.5). Same stack and teardown as `e2e`; never update the baselines to make it pass.
visual:
	@status=0; \
	$(MAKE) --no-print-directory e2e-up && BASE_URL=http://localhost:8080 ./e2e/run.sh --grep @visual \
		|| status=$$?; \
	$(MAKE) --no-print-directory e2e-down; exit $$status

## visual-baseline: (re)capture the baseline screenshots from the production site https://kozak.in
visual-baseline:
	BASE_URL=https://kozak.in ./e2e/run.sh tests/visual.spec.ts --update-snapshots
