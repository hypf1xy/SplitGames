#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PREFIX="${PREFIX:-$HOME/.local}"
BIN_DIR="$PREFIX/bin"
if [ "$PREFIX" != "$HOME/.local" ]; then
  DATA_DIR="${DATA_DIR:-$PREFIX/share}"
else
  DATA_DIR="${DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}}"
fi
ICON_DIR="$DATA_DIR/icons/hicolor"
APP_DIR="$DATA_DIR/applications"

WITH_NET=0
FORCE_BUILD=0
for arg in "$@"; do
  case "$arg" in
    --with-net) WITH_NET=1 ;;
    --build) FORCE_BUILD=1 ;;
    -h|--help)
      cat <<'USAGE'
Usage: ./install.sh [--build] [--with-net]

Options:
  --build     Force cargo build --release even if prebuilt bin/ exists
  --with-net  Install root helpers (split-netexec, split-lan-relay) to /usr/local/sbin via sudo
  -h, --help  Show this help message

Environment:
  PREFIX      Installation prefix for user binaries (default: ~/.local)
USAGE
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

MULTICALL_LINKS=(
  split-run
  split-wrap
  split-tile
  split-stop
  split-audio
  split-chord
  split-add
  split-register
  split-remove
  split-upgrade
  split-handler
  split-handler.py
  split-steam-shortcut
  split-emu-cfg
  split-modpack
  split-recipe
  split-deps
  split-doctor
  split-stream
  split-remote
  split-backup
  split-pad
  split-scan
  split-probe
  split-import
)

if [ "$FORCE_BUILD" -eq 1 ] || [ ! -d "$ROOT_DIR/bin" ]; then
  if [ ! -f "$ROOT_DIR/Cargo.toml" ]; then
    echo "ERROR: Neither prebuilt bin/ nor Cargo.toml found in $ROOT_DIR" >&2
    exit 1
  fi
  echo "[install.sh] Building release binaries..."
  (
    cd "$ROOT_DIR"
    cargo build --locked --release -p split-cli -p split-backdrop -p split-tui -p split-net
    cargo build --locked --release -p split-gui
    # Standalone binaries (not multicall symlinks): split-mcp (stdio MCP
    # server) and the optional split-wasm-host helper (wasm-hooks feature).
    cargo build --locked --release -p split-mcp
    cargo build --locked --release -p split-wasm-host --features wasm-hooks
  )
  SRC_BIN="$ROOT_DIR/target/release"
  GUI_SRC="$SRC_BIN/split-gui"
else
  SRC_BIN="$ROOT_DIR/bin"
  GUI_SRC="$SRC_BIN/split-gui-rs"
fi

echo "[install.sh] Installing user binaries into $BIN_DIR..."
install -d "$BIN_DIR"
install -m 0755 "$SRC_BIN/splitgames" "$BIN_DIR/splitgames"
install -m 0755 "$GUI_SRC" "$BIN_DIR/split-gui-rs"
install -m 0755 "$SRC_BIN/split-backdrop" "$BIN_DIR/split-backdrop"
install -m 0755 "$SRC_BIN/split-tui" "$BIN_DIR/split-tui"
# Standalone binaries (installed as themselves, not multicall symlinks):
# split-mcp is a separate stdio MCP server; split-wasm-host is an optional
# wasm-hooks helper. Install when the built/prebuilt binary is present.
for standalone in split-mcp split-wasm-host; do
  if [ -x "$SRC_BIN/$standalone" ]; then
    install -m 0755 "$SRC_BIN/$standalone" "$BIN_DIR/$standalone"
  fi
done

echo "[install.sh] Creating ${#MULTICALL_LINKS[@]} multicall symlinks..."
for link in "${MULTICALL_LINKS[@]}"; do
  ln -sfn splitgames "$BIN_DIR/$link"
done

echo "[install.sh] Installing icons and desktop entries..."
install -Dm644 "$ROOT_DIR/assets/icons/split-gui.svg" "$ICON_DIR/scalable/apps/splitgames.svg"
for sz in 16 22 24 32 48 64 128 256; do
  install -Dm644 "$ROOT_DIR/assets/icons/split-gui-${sz}.png" "$ICON_DIR/${sz}x${sz}/apps/splitgames.png"
done
for df in "$ROOT_DIR"/desktop/*.desktop; do
  [ -f "$df" ] && install -Dm644 "$df" "$APP_DIR/$(basename "$df")"
done

command -v gtk-update-icon-cache >/dev/null 2>&1 && gtk-update-icon-cache -f -t "$ICON_DIR" >/dev/null 2>&1 || true
command -v kbuildsycoca6 >/dev/null 2>&1 && kbuildsycoca6 --noincremental >/dev/null 2>&1 || true

if [ "$WITH_NET" -eq 1 ]; then
  echo "[install.sh] Installing split-net root helpers to /usr/local/sbin (via sudo)..."
  # Status socket group: create `splitgames` so split-lan-relay can
  # chown its status socket to 0660 for group members.
  sudo getent group splitgames >/dev/null || sudo groupadd splitgames
  sudo install -o root -g root -m 0755 "$SRC_BIN/split-netexec" /usr/local/sbin/split-netexec
  sudo install -o root -g root -m 0755 "$SRC_BIN/split-lan-relay" /usr/local/sbin/split-lan-relay
  for script in split-net-setup split-net-diag; do
    if [ -f "$ROOT_DIR/system/sbin/$script" ]; then
      sudo install -o root -g root -m 0755 "$ROOT_DIR/system/sbin/$script" "/usr/local/sbin/$script"
    fi
  done
  echo "[install.sh] Done. Restart split-lan-relay.service if it is currently active:"
  echo "  sudo systemctl restart split-lan-relay.service"
  echo "[install.sh] Add yourself to the splitgames group for status socket access (then re-login):"
  echo "  sudo usermod -a -G splitgames \"$USER\""
else
  echo "[install.sh] Skipped root helpers. To install/update /usr/local/sbin/split-{netexec,lan-relay,net-setup,net-diag}, re-run with --with-net."
  for helper in split-netexec split-lan-relay; do
    inst="/usr/local/sbin/$helper"
    built="$SRC_BIN/$helper"
    if [ -f "$inst" ] && [ -f "$built" ]; then
      h_inst="$(sha256sum "$inst" | awk '{print $1}')"
      h_built="$(sha256sum "$built" | awk '{print $1}')"
      if [ "$h_inst" != "$h_built" ]; then
        echo "[install.sh] WARN: $inst is OUTDATED vs $built! Run: ./install.sh --with-net && sudo systemctl restart split-lan-relay.service" >&2
      fi
    fi
  done
  for script in split-net-setup split-net-diag; do
    inst="/usr/local/sbin/$script"
    built="$ROOT_DIR/system/sbin/$script"
    if [ -f "$inst" ] && [ -f "$built" ]; then
      h_inst="$(sha256sum "$inst" | awk '{print $1}')"
      h_built="$(sha256sum "$built" | awk '{print $1}')"
      if [ "$h_inst" != "$h_built" ]; then
        echo "[install.sh] WARN: $inst is OUTDATED vs $built! Run: ./install.sh --with-net" >&2
      fi
    fi
  done
fi

echo "[install.sh] Installation complete."
