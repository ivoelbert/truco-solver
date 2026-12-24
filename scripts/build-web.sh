#!/bin/sh
# Builds the web page into dist/ from a finished sweep: scripts/build-web.sh DATA_DIR
set -eu
cd "$(dirname "$0")/.."
data=${1:?usage: scripts/build-web.sh DATA_DIR}
RUSTFLAGS="-C target-feature=+simd128" cargo build --profile web --lib --target wasm32-unknown-unknown
target=${CARGO_TARGET_DIR:-target}
rm -rf dist
mkdir -p dist/data
cp web/* dist/
cp "$target/wasm32-unknown-unknown/web/truco_solver.wasm" dist/solver.wasm
cp "$data/equity.bin" dist/data/
for f in "$data"/*-*.bin; do
  gzip -9 -n -c "$f" > "dist/data/$(basename "$f").gz"
done
touch dist/.nojekyll
du -sh dist
