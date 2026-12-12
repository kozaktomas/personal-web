# Rust app (kozak-in). Works without ~/.cargo/bin on PATH (Botka verification runs from a service environment).
CARGO ?= $(shell command -v cargo 2>/dev/null || echo $(HOME)/.cargo/bin/cargo)

# Linters run from pinned images, identical locally and in CI (job `security`, .github/workflows/ci.yml).
HADOLINT_IMAGE ?= hadolint/hadolint:v2.16.1@sha256:e34c5043282e5d76212d5aff8e0cf002fb9348d6ccf19bd487b4a4675a16ff6d
ACTIONLINT_IMAGE ?= rhysd/actionlint:1.7.12@sha256:b1934ee5f1c509618f2508e6eb47ee0d3520686341fec936f3b79331f9315667

.PHONY: check frontend frontend-check fmt fmt-check lint test run build e2e visual visual-baseline \
	image up down e2e-up e2e-down security deny audit hadolint actionlint \
	php-up php-prerelease php-test php-e2e php-e2e-local-open php-e2e-local-run php-cmd php-stop php-cache \
	php-clean php-upload-static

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

## deny: advisories, bans, licenses and sources of the Rust dependencies (deny.toml). Needs cargo-deny:
## cargo install cargo-deny --locked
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

fmt:
	$(CARGO) fmt

fmt-check:
	$(CARGO) fmt --check

lint:
	$(CARGO) clippy --all-targets --locked -- -D warnings

test:
	$(CARGO) test --locked

run: frontend
	APP_ENV=development RUST_LOG=debug $(CARGO) run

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

## visual: visual regression (@visual) against the PHP production baselines in e2e/tests/__screenshots__ (design.md
## §11.5). Same stack and teardown as `e2e`; never update the baselines to make it pass.
visual:
	@status=0; \
	$(MAKE) --no-print-directory e2e-up && BASE_URL=http://localhost:8080 ./e2e/run.sh --grep @visual \
		|| status=$$?; \
	$(MAKE) --no-print-directory e2e-down; exit $$status

## visual-baseline: (re)capture the screenshots from the PHP production site
visual-baseline:
	BASE_URL=https://kozak.in ./e2e/run.sh tests/visual.spec.ts --update-snapshots

# Legacy PHP app (removed by the "Remove PHP" rewrite task).
php-up:
	touch .env
	mkdir -p temp/cache
	mkdir -p temp/sessions
	mkdir -p log
	podman compose -f docker-compose.php.yml up -d php lb
	podman compose -f docker-compose.php.yml exec php composer install
	@echo "App is running on http://localhost:8081"

php-prerelease: php-test php-e2e php-upload-static

php-test:
	podman compose -f docker-compose.php.yml exec php php vendor/bin/tester -c tests/unit/php.ini tests/unit/
	podman compose -f docker-compose.php.yml exec php php vendor/bin/phpstan analyse -c phpstan.neon --memory-limit=256M -l max app

php-e2e:
	@echo "Running E2E tests"
	podman compose -f docker-compose.php.yml run e2e

php-e2e-local-open:
	@echo "npm needs to be installed"
	npm install --prefix tests/e2e
	node tests/e2e/node_modules/.bin/cypress open --env APP_BASE_URL=http://localhost:8081 -P tests/e2e/

php-e2e-local-run:
	@echo "npm needs to be installed"
	npm install --prefix tests/e2e
	node tests/e2e/node_modules/.bin/cypress run --env APP_BASE_URL=http://localhost:8081 -P tests/e2e/

php-cmd:
	podman compose -f docker-compose.php.yml up -d
	podman compose -f docker-compose.php.yml exec php bash

php-stop:
	podman compose -f docker-compose.php.yml stop

php-cache:
	podman compose -f docker-compose.php.yml exec php rm -rf temp/*
	podman compose -f docker-compose.php.yml exec php rm -rf log/*
	podman compose -f docker-compose.php.yml exec php mkdir -p temp/sessions
	podman compose -f docker-compose.php.yml exec php mkdir -p log

php-clean: php-cache
	podman compose -f docker-compose.php.yml down

php-upload-static:
	rsync -auvz assets/ root@prodvps:/root/apps/vps/static/static/kozak-in/public/
