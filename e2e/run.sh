#!/usr/bin/env bash
# Runs the Playwright suite inside the pinned Playwright image (design.md §11.4), so
# rendering is identical locally and in CI. Works with rootless docker.
#
#   BASE_URL=https://kozak.in ./e2e/run.sh tests/visual.spec.ts --update-snapshots
#
# BASE_URL defaults to http://localhost:8080; extra args go to `npx playwright test`.
set -euo pipefail

E2E_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

# Image version = the exact @playwright/test version in package.json.
PW_VERSION="$(sed -nE 's/.*"@playwright\/test": *"([0-9][^"]*)".*/\1/p' "$E2E_DIR/package.json")"
if [[ -z "$PW_VERSION" ]]; then
  echo "run.sh: cannot read the @playwright/test version from package.json" >&2
  exit 1
fi
IMAGE="mcr.microsoft.com/playwright:v${PW_VERSION}-noble"

# node_modules installed on the host (or for another image) may not match the
# container: reinstall when the marker written after `npm ci` differs.
MARKER="node_modules/.installed-for"
read -r -d '' SCRIPT <<'SH' || true
set -e
want="$PW_IMAGE $(uname -sm) node-$(node -p process.versions.modules)"
if [ ! -f "$MARKER" ] || [ "$(cat "$MARKER")" != "$want" ]; then
  npm ci --no-audit --no-fund
  printf '%s' "$want" > "$MARKER"
fi
exec npx playwright test "$@"
SH

TTY_ARGS=()
if [[ -t 1 ]]; then TTY_ARGS=(-t); fi

exec docker run --rm --init "${TTY_ARGS[@]}" \
  --network host \
  --ipc host \
  -v "$E2E_DIR:/work" \
  -w /work \
  -e BASE_URL="${BASE_URL:-http://localhost:8080}" \
  -e CI="${CI:-}" \
  -e PW_IMAGE="$IMAGE" \
  -e MARKER="$MARKER" \
  -e NPM_CONFIG_UPDATE_NOTIFIER=false \
  "$IMAGE" \
  bash -c "$SCRIPT" run.sh "$@"
