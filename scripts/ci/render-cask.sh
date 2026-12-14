#!/usr/bin/env bash
# Renders packaging/homebrew/clove-app.rb.in to stdout from the release's
# .sha256 files in the current directory. Without both AppImage checksums
# (the Linux build failed), Linux keeps the AppImages of the cask it replaces,
# or, if that had none, the cask is macOS-only.
#   render-cask.sh v0.2.0 [current Casks/clove-app.rb] > Casks/clove-app.rb
set -euo pipefail
tag="$1"
prev="${2:-}"
v="${tag#v}"
tmpl="$(dirname "$0")/../../packaging/homebrew/clove-app.rb.in"
sha() { cut -d' ' -f1 "clove-app-${tag}-$1.sha256"; }

lv="" arm="" intel=""
if [ -f "clove-app-${tag}-aarch64.AppImage.sha256" ] && [ -f "clove-app-${tag}-x86_64.AppImage.sha256" ]; then
  lv="$v" arm=$(sha aarch64.AppImage) intel=$(sha x86_64.AppImage)
elif [ -f "$prev" ]; then
  lv=$(sed -n '/on_linux do/,/^  end/s/^ *version "\(.*\)"/\1/p' "$prev")
  arm=$(sed -n 's/^ *arm64_linux: *"\([0-9a-f]*\)".*/\1/p' "$prev")
  intel=$(sed -n 's/^ *x86_64_linux: *"\([0-9a-f]*\)".*/\1/p' "$prev")
fi

if [ -n "$lv" ] && [ -n "$arm" ] && [ -n "$intel" ]; then
  [ "$lv" = "$v" ] || echo "no Linux AppImages for $tag: Linux stays on $lv" >&2
  linux=(-e "/# linux:begin/d" -e "/# linux:end/d" -e "s/@LINUX_VERSION@/$lv/"
    -e "s/@SHA_LINUX_ARM@/$arm/" -e "s/@SHA_LINUX_INTEL@/$intel/")
else
  echo "no Linux AppImages for $tag or before: the cask is macOS-only" >&2
  linux=(-e "/# linux:begin/,/# linux:end/d" -e "/_linux: /d" -e "/^ *intel: /d"
    -e 's/sha256 arm: *\("[^"]*"\),$/sha256 \1/')
fi
out=$(sed -e "s/@VERSION@/$v/g" -e "s/@SHA_APP@/$(sha universal.dmg)/" "${linux[@]}" "$tmpl")
if grep -q "@[A-Z_]*@" <<<"$out"; then
  echo "unrendered placeholders left in the cask" >&2
  exit 1
fi
printf '%s\n' "$out"
