#!/bin/sh
# Builds the page into web/dist. Needs the target wasm32-unknown-unknown.
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
cargo build --release --locked --target wasm32-unknown-unknown
rm -rf dist
cp -R page dist
cp ../docs/format.md dist/format.md
cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/autosynth_web.wasm" dist/autosynth.wasm
