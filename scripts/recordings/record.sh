#!/usr/bin/env bash
# Records each clip as a GIF (vhs) and an asciinema cast into site/public/casts.
# Usage: record.sh [clip...]   (default: all four). Linux only, see README.md.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=site/public/casts
mkdir -p "$out"
clips=("$@")
[ ${#clips[@]} -gt 0 ] || clips=(new checkpoint trash ls)

for c in "${clips[@]}"; do
  echo "== $c: gif"
  DEMO_ROOT=/tmp/clove-demo-gif vhs "scripts/recordings/$c.tape"
  gifsicle -O3 -b "$out/$c.gif"
  pkill -f src/server.js || true

  echo "== $c: cast"
  DEMO_ROOT=/tmp/clove-demo-cast asciinema rec --overwrite -q -i 4 --cols 100 --rows 26 \
    -c "scripts/recordings/play.sh $c" "$out/$c.cast"
  python3 scripts/recordings/trim-cast.py "$out/$c.cast"
  pkill -f src/server.js || true
  ls -l "$out/$c".*
done
