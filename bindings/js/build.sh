#!/bin/sh
# Build the npm package into pkg/. Needs the wasm32-unknown-unknown target
# and wasm-bindgen-cli 0.2.100 (`cargo install wasm-bindgen-cli --version 0.2.100`).
set -e
cd "$(dirname "$0")"
cargo build --target wasm32-unknown-unknown --release
rm -rf pkg
wasm-bindgen --target web --out-dir pkg/wasm --out-name weaver_genui \
  target/wasm32-unknown-unknown/release/weaver_genui_js.wasm
mkdir -p pkg/js
cp js/index.js js/index.d.ts pkg/js/
