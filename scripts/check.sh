#!/usr/bin/env bash
# Every check Lumen holds itself to, run locally (there is no hosted CI).
#
#   scripts/check.sh            server, web and desktop checks
#   scripts/check.sh all        the above, plus end-to-end tests and the Docker image
#   scripts/check.sh server web e2e   pick sections
#
# Needs: the Rust toolchain (rust-toolchain.toml), pnpm, Docker (Postgres for
# the server tests and E2E; the image build), and cargo-deny if installed.
# The server tests use DATABASE_URL when set; otherwise a throwaway Postgres
# container is started and removed again.
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
SECTIONS=("$@")
[ ${#SECTIONS[@]} -eq 0 ] && SECTIONS=(server web desktop)
[ "${SECTIONS[0]}" = all ] && SECTIONS=(server web desktop e2e docker)

PG_IMAGE=pgvector/pgvector:pg17
CLEANUP=()
cleanup() { for c in "${CLEANUP[@]:-}"; do [ -n "$c" ] && eval "$c" >/dev/null 2>&1 || true; done; }
trap cleanup EXIT

step() { printf '\n\033[1m▶ %s\033[0m\n' "$*"; }
free_port() { python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])'; }

# A throwaway Postgres; its URL goes to PG_URL. Called directly (not in
# `$(…)`), so its cleanup reaches the EXIT trap and the container is removed.
start_postgres() {
  local port name
  port=$(free_port)
  name="lumen-check-$port"
  docker run -d --rm --name "$name" -e POSTGRES_USER=lumen -e POSTGRES_PASSWORD=lumen \
    -e POSTGRES_DB=lumen -p "127.0.0.1:$port:5432" "$PG_IMAGE" -c max_connections=400 >/dev/null
  CLEANUP+=("docker rm -f $name")
  for _ in $(seq 1 60); do
    docker exec "$name" pg_isready -U lumen -h 127.0.0.1 >/dev/null 2>&1 && break
    sleep 1
  done
  sleep 1
  PG_URL="postgres://lumen:lumen@127.0.0.1:$port/lumen"
}

check_server() {
  cd "$ROOT/apps/server"
  step "server: fmt, clippy"
  cargo fmt --all -- --check
  cargo clippy --workspace --all-targets --locked -- -D warnings
  step "server: tests"
  local url=${DATABASE_URL:-}
  if [ -z "$url" ]; then
    start_postgres
    url=$PG_URL
  fi
  DATABASE_URL=$url cargo test --workspace --locked --no-fail-fast
  step "server: openapi.json is current"
  cargo run --locked -q -p lumen-server -- openapi | diff -u openapi.json -
  if command -v cargo-deny >/dev/null; then
    step "server: cargo deny"
    cargo deny check
  else
    echo "cargo-deny not installed: skipping advisories/licenses (cargo install cargo-deny --locked)"
  fi
}

check_web() {
  cd "$ROOT/apps/web"
  step "web: install, API types, typecheck, lint, tests, locales, build, size"
  pnpm install --frozen-lockfile
  pnpm check:api
  pnpm typecheck
  pnpm exec biome ci .
  pnpm test
  pnpm check:locales
  pnpm build
  pnpm check:size
}

check_desktop() {
  cd "$ROOT/apps/desktop"
  step "desktop: fmt, clippy, tests"
  # The shell compiles against the web build; a stub page stands in if there is none.
  if [ ! -f ../web/dist/index.html ]; then
    mkdir -p ../web/dist
    echo '<!doctype html><title>Lumen</title>' >../web/dist/index.html
  fi
  cargo fmt -- --check
  cargo clippy --all-targets --locked -- -D warnings
  cargo test --locked --no-fail-fast
}

check_e2e() {
  step "e2e: build server and web, run Playwright"
  (cd "$ROOT/apps/server" && cargo build --locked -q -p lumen-server)
  cd "$ROOT/apps/web"
  pnpm install --frozen-lockfile
  pnpm build
  pnpm exec playwright install chromium webkit
  local url port log
  start_postgres
  url=$PG_URL
  port=$(free_port)
  log=$(mktemp)
  DATABASE_URL=$url LUMEN_LISTEN=127.0.0.1:$port LUMEN_WEB_DIR="$ROOT/apps/web/dist" \
    "$ROOT/apps/server/target/debug/lumen-server" >"$log" 2>&1 &
  local pid=$!
  CLEANUP+=("kill $pid")
  for _ in $(seq 1 60); do curl -sf "http://127.0.0.1:$port/api/v1/health" >/dev/null && break; sleep 1; done
  if ! LUMEN_E2E_URL=http://127.0.0.1:$port FEED_PORT=$(free_port) pnpm e2e; then
    echo "server log: $log"
    return 1
  fi
}

check_docker() {
  step "docker: server image builds"
  docker build -q -t lumen-server:check --build-context web="$ROOT/apps/web" "$ROOT/apps/server" >/dev/null
  docker image rm lumen-server:check >/dev/null
}

for s in "${SECTIONS[@]}"; do
  case $s in
    server | web | desktop | e2e | docker) "check_$s" ;;
    *) echo "unknown section: $s (server, web, desktop, e2e, docker, all)" >&2; exit 2 ;;
  esac
done
printf '\n\033[1;32m✔ all checks passed: %s\033[0m\n' "${SECTIONS[*]}"
