#!/bin/sh
# Start a throwaway Lumen server for the end-to-end tests (fresh data every run).
# Expects the UI to be built: cd crates/web && trunk build --release
set -e
cd "$(dirname "$0")/.."
PORT="${E2E_PORT:-8477}"
DATA="$PWD/e2e/.data"
if [ ! -f crates/web/dist/index.html ]; then
  echo "crates/web/dist is missing: build the UI first (cd crates/web && trunk build --release)" >&2
  exit 1
fi
rm -rf "$DATA"
mkdir -p "$DATA"
BIN="${LUMEN_BIN:-}"
if [ -z "$BIN" ]; then
  cargo build --release -p lumen-server
  BIN=./target/release/lumen-server
fi
# The feed and media fixtures run on 127.0.0.1, and the tests create more
# than one account (which would otherwise block private addresses).
export APP_BIND=127.0.0.1 APP_PORT="$PORT" DATA_DIR="$DATA" WEB_DIR="$PWD/crates/web/dist" BLOCK_PRIVATE_NETWORKS=false
exec "$BIN"
