#!/usr/bin/env bash
# Golden test (docs/ALGORITHME.md §13.6): the SVGs of small scenes, Logo, Illustration and Photo presets,
# must be the same bits natively and in WebAssembly (simd128). Usage: scripts/golden-wasm.sh
set -euo pipefail
cd "$(dirname "$0")/.."

DIR=target/golden
mkdir -p "$DIR"
cargo build --quiet --release -p openvectorizer-cli
cargo build --quiet -p openvectorizer-wasm --target wasm32-unknown-unknown --release
wasm-bindgen target/wasm32-unknown-unknown/release/openvectorizer_wasm.wasm --target nodejs --out-dir target/wasm-node
target/release/openvectorizer perf --golden "$DIR" | sort > "$DIR/native.txt"
node scripts/perf-wasm.mjs "$DIR" --hash | sort > "$DIR/wasm.txt"
if diff -u "$DIR/native.txt" "$DIR/wasm.txt"; then
  echo "Golden test: $(wc -l < "$DIR/native.txt") SVGs identical in native and WASM"
else
  echo "Golden test failed: native and WASM SVGs differ" >&2
  exit 1
fi
