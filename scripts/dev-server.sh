#!/bin/sh
# Run a local Lumen server for UI development against a throwaway data folder.
# Usage: scripts/dev-server.sh [port]   (build the UI first: cd crates/web && trunk build --release)
set -e
cd "$(dirname "$0")/.."
PORT="${1:-8436}"
export APP_PORT="$PORT" DATA_DIR="${DATA_DIR:-$PWD/data-dev}" WEB_DIR="$PWD/crates/web/dist"
cargo build --release -p lumen-server
exec ./target/release/lumen-server
