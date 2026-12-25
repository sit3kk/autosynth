#!/bin/sh
# Builds the WebAssembly into remote/dist. Needs the target wasm32-unknown-unknown.
set -eu
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/target}"
# A Worker has 128 MB. What asks for more than this breaks down alone.
export RUSTFLAGS="-C link-arg=--max-memory=79691776"
cargo build --release --locked --target wasm32-unknown-unknown
mkdir -p dist
cp "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/autosynth_remote.wasm" dist/autosynth.wasm
