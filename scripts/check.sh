#!/usr/bin/env bash
# Local mirror of the CI gates. Usage: scripts/check.sh [--no-gui]
set -euo pipefail
cd "$(dirname "$0")/.."

GUI=1
case "${1:-}" in
  "") ;;
  --no-gui) GUI=0 ;;
  *) echo "Usage: $0 [--no-gui]" >&2; exit 2 ;;
esac

tmp="$(mktemp -d)"
smoke=""
cleanup() {
  rm -rf "$tmp"
  if [ -n "$smoke" ]; then rm -rf "$smoke"; fi
}
trap cleanup EXIT

PKGS=()
for p in core cli backdrop tui net scan net-shim padfwd rtc handler-spec trust sandbox orchestrator probe import wasm-host mcp; do PKGS+=(-p "split-$p"); done

cargo clippy --locked "${PKGS[@]}" --all-targets --message-format=short -- -D warnings
cargo test -q --locked -p split-core --lib
cargo test -q --locked -p split-net -p split-scan -p split-net-shim -p split-padfwd \
  -p split-rtc -p split-backdrop -p split-tui -p split-handler-spec -p split-trust -p split-sandbox -p split-orchestrator -p split-probe -p split-import -p split-mcp
cargo test -q --locked -p split-wasm-host --features wasm-hooks
# P3-04: Sigstore Bundle v0.3 verification (split-trust `sigstore` feature).
cargo clippy --locked -p split-trust --features sigstore --all-targets --message-format=short -- -D warnings
cargo test -q --locked -p split-trust --features sigstore

if command -v shellcheck >/dev/null; then
  shellcheck -S warning system/sbin/split-net-setup system/sbin/split-net-diag \
    install.sh scripts/build-appimage.sh scripts/split-update scripts/check.sh \
    scripts/check-packaging-parity.sh
else
  echo "SKIPPED: shellcheck not installed" >&2
fi

# P3-06: dynamic multicall + standalone-binary packaging parity.
scripts/check-packaging-parity.sh
# Security gates: --frozen (== --locked --offline) keeps this runnable
# in offline environments; advisories failing here must not be committed
# as done without explicit user approval.
cargo deny --all-features --frozen check licenses advisories bans sources
cargo audit --deny unsound
if command -v reuse >/dev/null; then
  reuse lint
else
  echo "SKIPPED: reuse not installed" >&2
fi

if [ "$GUI" -eq 0 ]; then
  echo "OK (GUI checks skipped)"
  exit 0
fi

cargo clippy --locked -p split-gui --all-targets --message-format=short -- -D warnings
cargo build -q --locked -p split-gui
cargo test -q --locked -p split-gui

QMLLINT="$(command -v qmllint || command -v qmllint6 || true)"
if [ -z "$QMLLINT" ] && [ -x /usr/lib/qt6/bin/qmllint ]; then QMLLINT=/usr/lib/qt6/bin/qmllint; fi
if [ -n "$QMLLINT" ]; then
  mods="$(find target -path '*/split-gui/*/out/qt-build-utils/qml_modules' -type d -printf '%T@ %p\n' \
    | sort -nr | head -n 1 | cut -d' ' -f2- || true)"
  [ -n "$mods" ] || { echo "ERROR: generated qml_modules not found" >&2; exit 1; }
  mkdir -p "$tmp/inc"
  cp -a "$mods/." "$tmp/inc/"
  while IFS= read -r f; do
    d="$(dirname "$f")"
    if grep -q 'qml/' "$f" && [ ! -e "$d/qml" ]; then ln -s "$PWD/crates/split-gui/qml" "$d/qml"; fi
  done < <(find "$tmp/inc" -name qmldir -type f)
  mapfile -t files < <(find crates/split-gui -name '*.qml' -type f | sort)
  noise='is listed as component in .*qmldir but does not exist|not declared as singleton in qmldir'
  rc=0
  "$QMLLINT" -I "$tmp/inc" "${files[@]}" >"$tmp/out" 2>&1 || rc=$?
  filtered="$(grep -Ev "$noise" "$tmp/out" | sed '/^[[:space:]]*$/d' || true)"
  if [ -n "$filtered" ]; then
    printf '%s\n' "$filtered" >&2
    exit 1
  fi
  if [ "$rc" -ne 0 ] && ! grep -qE "$noise" "$tmp/out"; then
    cat "$tmp/out" >&2
    exit "$rc"
  fi
else
  echo "SKIPPED: qmllint not found" >&2
fi

smoke="$(mktemp -d)"
chmod 700 "$smoke"
XDG_RUNTIME_DIR="$smoke" QT_QPA_PLATFORM=offscreen ./target/debug/split-gui --smoke
echo "OK"
