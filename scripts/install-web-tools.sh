#!/usr/bin/env bash
# For CI: installs what scripts/build-web.sh needs beside the Rust target, each
# at a pinned version, into ~/.cargo/bin.
set -euo pipefail
cd "$(dirname "$0")/.."

# The version the wasm crate is pinned to, which the tool's has to match.
bindgen=$(sed -n 's/^wasm-bindgen = "=\(.*\)"$/\1/p' crates/mapalicious-wasm/Cargo.toml)
cargo install --locked wasm-bindgen-cli --version "${bindgen:?no pinned wasm-bindgen}"

binaryen=version_134.a
archive=binaryen-$binaryen-x86_64-linux.tar.gz
sha256=1d36402f83ccef82f7d53ed5cc4a1f55b73b4e9e141e469397cdcdc33d46f6dd
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
curl -sSfL -o "$dir/$archive" \
  "https://github.com/WebAssembly/binaryen/releases/download/$binaryen/$archive"
echo "$sha256  $dir/$archive" | sha256sum -c -
tar -xzf "$dir/$archive" -C "$dir"
install "$dir/binaryen-$binaryen/bin/wasm-opt" "${CARGO_HOME:-$HOME/.cargo}/bin/"
