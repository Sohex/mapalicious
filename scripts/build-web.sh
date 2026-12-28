#!/usr/bin/env bash
# Builds what the page loads to find land and to solve, into web/pkg/, which is
# not committed: serve web/ after running this, and deploy it with web/pkg/. The
# viewer works without it.
#
#   scripts/build-web.sh
#
# Needs the wasm32-unknown-unknown target, wasm-bindgen of the version that
# crates/mapalicious-wasm/Cargo.toml pins, and wasm-opt (from binaryen).
set -euo pipefail
cd "$(dirname "$0")/.."

# Optimised for speed, as the release profile is: at "z" detection took three
# times as long, for 3 KB saved.
# Two modules: the second holds the searches of the other projections, so that
# the page fetches them only to run one.
modules=(mapalicious_wasm mapalicious_wasm_searches)
cargo build --locked --release --target wasm32-unknown-unknown \
  -p mapalicious-wasm -p mapalicious-wasm-searches
rm -rf web/pkg
for module in "${modules[@]}"; do
  built=${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/$module.wasm
  wasm-bindgen --target web --no-typescript --out-dir web/pkg "$built"
  wasm-opt -O3 "web/pkg/${module}_bg.wasm" -o "web/pkg/${module}_bg.wasm"
done
