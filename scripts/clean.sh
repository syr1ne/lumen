#!/usr/bin/env bash
# Frees disk: Rust build caches (every target/ in the repo, including a stale
# one at the root from the old single-workspace layout), the web build and
# test output. Installed dependencies (node_modules) and local data
# (backups/, .env) stay.
#
#   scripts/clean.sh
set -euo pipefail
shopt -s nullglob

ROOT=$(cd "$(dirname "$0")/.." && pwd)
cd "$ROOT"

paths=(target apps/*/target apps/web/dist apps/web/test-results apps/web/playwright-report apps/web/blob-report)
existing=()
for p in "${paths[@]}"; do [[ -e $p ]] && existing+=("$p"); done

if ((${#existing[@]} == 0)); then
  echo "Nothing to clean."
  exit 0
fi
du -sh "${existing[@]}"
rm -rf "${existing[@]}"
find . -name .DS_Store -not -path './.git/*' -not -path '*/node_modules/*' -delete
echo "Removed. Repo now: $(du -sh . | cut -f1)"
