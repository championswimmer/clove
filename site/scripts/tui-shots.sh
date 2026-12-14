#!/usr/bin/env bash
# The terminal UI shots in public/shots, from demo data (crates/clove-tui/src/tests/shots.rs).
# Usage: scripts/tui-shots.sh [out-dir]
set -euo pipefail
site="$(cd "$(dirname "$0")/.." && pwd)"
out="$(cd "$site" && mkdir -p "${1:-public/shots}" && cd "${1:-public/shots}" && pwd)"
pages="$(mktemp -d)"
trap 'rm -rf "$pages"' EXIT
(cd "$site/.." && CLOVE_TUI_SHOTS="$pages" cargo test -q -p clove-tui --lib site_shots -- --ignored >/dev/null)
for page in "$pages"/*.html; do
  name="$(basename "$page" .html)"
  pnpm dlx playwright@1 screenshot --browser chromium --wait-for-timeout 1500 \
    --viewport-size "$(cat "$pages/$name.size")" "file://$page" "$out/$name.png" >/dev/null 2>&1
  echo "$out/$name.png"
done
