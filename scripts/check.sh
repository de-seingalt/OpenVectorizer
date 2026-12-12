#!/usr/bin/env bash
# Full local verification — the same gates as CI. Run before every commit.
# Usage: scripts/check.sh [--quick]   (--quick skips the browser e2e test)
set -euo pipefail
cd "$(dirname "$0")/.."

step() { printf '\n\033[1;34m▶ %s\033[0m\n' "$*"; }

step "Rust: format";         cargo fmt --all -- --check
step "Rust: clippy";         cargo clippy --all-targets -- -D warnings
step "Constants labeled";   node scripts/check-constants.mjs
# The heavy steps run through the safety harness (memory cap, low priority, at most four at once);
# they are compiled first, outside of it.
SAFE=scripts/safe-run.sh
step "Rust: tests";          cargo test --quiet --no-run
RUST_TEST_THREADS=4 $SAFE cargo test --quiet
step "TS types up to date";  git diff --exit-code -- app/src/lib/engine/generated \
  || { echo "Generated TS types changed: commit them."; exit 1; }
step "Quality benchmark";    cargo build --quiet --release -p openvectorizer-cli
$SAFE target/release/openvectorizer eval testdata --baseline testdata/baseline.json
step "WASM build";           scripts/build-wasm.sh
step "Golden test (native = WASM)"; scripts/golden-wasm.sh
cd app
step "App: types";           pnpm --silent check
step "App: lint";            pnpm --silent lint
step "App: unit tests";      pnpm --silent test
step "App: build";           pnpm --silent exec vite build --logLevel warn
if [[ "${1:-}" != "--quick" ]]; then
  step "App: e2e";           pnpm --silent test:e2e
fi
printf '\n\033[1;32m✔ All checks passed\033[0m\n'
