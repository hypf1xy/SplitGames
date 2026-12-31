#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 SplitGames Contributors
# SPDX-License-Identifier: GPL-3.0-or-later
#
# Dynamic multicall + standalone-binary parity check (P3-06):
# extracts the multicall link lists from install.sh, PKGBUILD and
# build-appimage.sh and compares them as sets (no hardcoded count), then
# checks that the standalone binaries split-mcp / split-wasm-host are
# built and installed in all three packaging paths.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

extract_install() {
  sed -n '/^MULTICALL_LINKS=(/,/^)/p' "$ROOT_DIR/install.sh" \
    | grep -oE 'split-[[:alnum:]._-]+' | sort -u
}
extract_pkgbuild() {
  sed -n '/for link in/,/done/p' "$ROOT_DIR/packaging/aur/PKGBUILD" \
    | grep -oE 'split-[[:alnum:]._-]+' | sort -u
}
extract_appimage() {
  sed -n '/^MULTICALL_LINKS=(/,/^)/p' "$ROOT_DIR/scripts/build-appimage.sh" \
    | grep -oE 'split-[[:alnum:]._-]+' | sort -u
}

install_list="$(extract_install)"
pkgbuild_list="$(extract_pkgbuild)"
appimage_list="$(extract_appimage)"

fail=0
for name in install pkgbuild appimage; do
  case "$name" in
    install) list="$install_list" ;;
    pkgbuild) list="$pkgbuild_list" ;;
    appimage) list="$appimage_list" ;;
  esac
  count="$(printf '%s\n' "$list" | grep -c . || true)"
  echo "$name: $count multicall links"
done

if [ "$install_list" != "$pkgbuild_list" ]; then
  echo "ERROR: install.sh vs PKGBUILD multicall lists differ:" >&2
  diff <(printf '%s\n' "$install_list") <(printf '%s\n' "$pkgbuild_list") || true
  fail=1
fi
if [ "$install_list" != "$appimage_list" ]; then
  echo "ERROR: install.sh vs build-appimage.sh multicall lists differ:" >&2
  diff <(printf '%s\n' "$install_list") <(printf '%s\n' "$appimage_list") || true
  fail=1
fi

# Standalone binaries: built + installed in all three paths (never symlinks).
for bin in split-mcp split-wasm-host; do
  for file in install.sh packaging/aur/PKGBUILD scripts/build-appimage.sh; do
    if ! grep -q "$bin" "$ROOT_DIR/$file"; then
      echo "ERROR: $bin missing from $file" >&2
      fail=1
    fi
  done
done

# split-mcp must stay a separate binary: no multicall dispatch in split-cli.
if grep -q '"split-mcp"' "$ROOT_DIR/crates/split-cli/src/main.rs"; then
  echo "ERROR: split-mcp appears as a multicall dispatch in split-cli" >&2
  fail=1
fi

if [ "$fail" -ne 0 ]; then
  exit 1
fi
echo "OK: multicall lists identical ($(printf '%s\n' "$install_list" | grep -c .) links); split-mcp + split-wasm-host standalone in all packaging paths."
