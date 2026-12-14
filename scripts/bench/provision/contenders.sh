#!/usr/bin/env bash
# Installs the pinned contenders into ~/.local/share/clove-bench/tools/bin:
# worktrunk (wt), git-worktree-runner (git-gtr), rift, wtp. macOS and Linux.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=versions.env
. "$here/versions.env"

root="${BENCH_TOOLS_DIR:-$HOME/.local/share/clove-bench/tools}"
bin="$root/bin"
mkdir -p "$bin"
os=$(uname -s)
arch=$(uname -m)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

have() { [ -x "$bin/$1" ] && "$bin/$1" --version 2>/dev/null | grep -q "$2"; }

if ! have wt "$WORKTRUNK_VERSION"; then
  case "$os-$arch" in
    Darwin-arm64) t=aarch64-apple-darwin ;;
    Darwin-x86_64) t=x86_64-apple-darwin ;;
    Linux-aarch64) t=aarch64-unknown-linux-musl ;;
    Linux-x86_64) t=x86_64-unknown-linux-musl ;;
  esac
  curl -fsSL "https://github.com/max-sixty/worktrunk/releases/download/v$WORKTRUNK_VERSION/worktrunk-$t.tar.xz" | tar -xJ -C "$tmp"
  find "$tmp" -type f -name wt -exec cp {} "$bin/wt" \;
  chmod +x "$bin/wt"
fi

if [ ! -d "$root/gtr-$GTR_VERSION" ]; then
  git clone -q --depth 1 --branch "v$GTR_VERSION" https://github.com/coderabbitai/git-worktree-runner.git "$root/gtr-$GTR_VERSION"
fi
ln -sf "$root/gtr-$GTR_VERSION/bin/git-gtr" "$bin/git-gtr"

if ! have wtp "$WTP_VERSION"; then
  case "$os-$arch" in
    Darwin-arm64) t=Darwin_arm64 ;;
    Linux-aarch64) t=Linux_arm64 ;;
    Linux-x86_64) t=Linux_x86_64 ;;
    *) t= ;;
  esac
  if [ -n "$t" ]; then
    curl -fsSL "https://github.com/satococoa/wtp/releases/download/v$WTP_VERSION/wtp_${WTP_VERSION}_$t.tar.gz" | tar -xz -C "$tmp"
    cp "$tmp/wtp" "$bin/wtp"
    chmod +x "$bin/wtp"
  fi
fi

if [ "$(cat "$bin/rift.version" 2>/dev/null)" != "$RIFT_VERSION" ]; then
  case "$os-$arch" in
    Darwin-arm64) t=aarch64-apple-darwin ;;
    Darwin-x86_64) t=x86_64-apple-darwin ;;
    Linux-x86_64) t=x86_64-unknown-linux-gnu ;;
    *) t= ;;
  esac
  if [ -n "$t" ]; then
    curl -fsSL "https://github.com/anomalyco/rift/releases/download/v$RIFT_VERSION/rift-v$RIFT_VERSION-$t.tar.gz" | tar -xz -C "$tmp"
    find "$tmp" -type f -name rift -exec cp {} "$bin/rift" \;
  else
    # No prebuilt linux-arm64 binary: build the same tag.
    cargo install -q --git https://github.com/anomalyco/rift --tag "v$RIFT_VERSION" --locked --root "$tmp/cargo" rift-cli
    cp "$tmp/cargo/bin/rift" "$bin/rift"
  fi
  chmod +x "$bin/rift"
  echo "$RIFT_VERSION" >"$bin/rift.version"
fi

# rift has no --version.
for t in wt git-gtr wtp; do
  printf '%s: ' "$t"
  if [ -x "$bin/$t" ]; then "$bin/$t" --version 2>&1 | head -1 || true; else echo missing; fi
done
printf 'rift: %s\n' "$(cat "$bin/rift.version" 2>/dev/null || echo missing)"
