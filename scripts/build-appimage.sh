#!/usr/bin/env bash
set -euo pipefail
umask 022

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="${1:-$(sed -n 's/^version = "\(.*\)"/\1/p' "$ROOT_DIR/Cargo.toml" | head -n 1)}"
OUT_DIR="${2:-$ROOT_DIR/dist}"
TOOLS_DIR="${TOOLS_DIR:-${RUNNER_TEMP:-/tmp}/splitgames-appimage-tools}"
WORK_DIR="$(mktemp -d)"
APPDIR="$WORK_DIR/SplitGames.AppDir"
trap 'rm -rf "$WORK_DIR"' EXIT

for cmd in curl desktop-file-validate file patchelf; do
  if ! command -v "$cmd" >/dev/null 2>&1; then
    echo "ERROR: Required build tool missing: $cmd" >&2
    exit 1
  fi
done

QMAKE_BIN="$(command -v qmake6 || true)"
[ -z "$QMAKE_BIN" ] && [ -x /usr/lib/qt6/bin/qmake6 ] && QMAKE_BIN=/usr/lib/qt6/bin/qmake6
if [ -z "$QMAKE_BIN" ]; then
  echo "ERROR: qmake6 not found." >&2
  exit 1
fi

QT_QML_DIR="$("$QMAKE_BIN" -query QT_INSTALL_QML)"
QT_PLUGINS_DIR="$("$QMAKE_BIN" -query QT_INSTALL_PLUGINS)"

mkdir -p "$OUT_DIR" "$TOOLS_DIR" "$APPDIR/usr/bin" "$APPDIR/usr/lib/splitgames"

# 1) Release ikilileri zaten hazir degilse derle
if [ ! -x "$ROOT_DIR/target/release/split-gui" ] || [ ! -x "$ROOT_DIR/target/release/splitgames" ]; then
  (
    cd "$ROOT_DIR"
    cargo build --release -p split-cli -p split-backdrop -p split-tui -p split-net
    cargo build --release -p split-gui
  )
fi

# 2) AppImage araclarini ve static type2-runtime dosyasini indir
fetch_and_extract() {
  local name="$1" url="$2" bin_rel="$3"
  local dir="$TOOLS_DIR/$name"
  if [ ! -x "$dir/$bin_rel" ]; then
    rm -rf "$dir"
    local img="$TOOLS_DIR/${name}.AppImage"
    curl -fsSL --retry 3 --retry-delay 2 -o "$img" "$url"
    chmod 0755 "$img"
    (
      cd "$TOOLS_DIR"
      rm -rf squashfs-root
      "$img" --appimage-extract >/dev/null
      mv squashfs-root "$dir"
      rm -f "$img"
    )
    [ -x "$dir/$bin_rel" ] || { echo "ERROR: Missing $dir/$bin_rel after extract" >&2; exit 1; }
  fi
}

fetch_and_extract "linuxdeploy" \
  "https://github.com/linuxdeploy/linuxdeploy/releases/download/continuous/linuxdeploy-x86_64.AppImage" \
  "usr/bin/linuxdeploy"
fetch_and_extract "linuxdeploy-plugin-qt" \
  "https://github.com/linuxdeploy/linuxdeploy-plugin-qt/releases/download/continuous/linuxdeploy-plugin-qt-x86_64.AppImage" \
  "usr/bin/linuxdeploy-plugin-qt"
fetch_and_extract "appimagetool" \
  "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage" \
  "usr/bin/appimagetool"

RUNTIME_FILE="$TOOLS_DIR/runtime-x86_64"
if [ ! -s "$RUNTIME_FILE" ]; then
  curl -fsSL --retry 3 --retry-delay 2 -o "$RUNTIME_FILE" \
    "https://github.com/AppImage/type2-runtime/releases/download/continuous/runtime-x86_64"
fi

# 3) Desktop + ikilileri stage et
DESKTOP_TMP="$WORK_DIR/split-gui.desktop"
cp "$ROOT_DIR/desktop/split-gui.desktop" "$DESKTOP_TMP"

install -m 0755 "$ROOT_DIR/target/release/split-gui" "$APPDIR/usr/bin/split-gui-rs"
install -m 0755 "$ROOT_DIR/target/release/splitgames" "$APPDIR/usr/bin/splitgames"
install -m 0755 "$ROOT_DIR/target/release/split-backdrop" "$APPDIR/usr/bin/split-backdrop"
install -m 0755 "$ROOT_DIR/target/release/split-tui" "$APPDIR/usr/bin/split-tui"

# 4) Qt 6.10+ (libqwayland.so) veya eski Qt (libqwayland-egl/generic.so) otomatik algila
WAYLAND_PLAT_PLUGINS=()
for p in libqwayland.so libqwayland-egl.so libqwayland-generic.so; do
  [ -f "$QT_PLUGINS_DIR/platforms/$p" ] && WAYLAND_PLAT_PLUGINS+=("$p")
done
if [ "${#WAYLAND_PLAT_PLUGINS[@]}" -gt 0 ]; then
  EXTRA_PLATFORM_PLUGINS="$(IFS=';'; echo "${WAYLAND_PLAT_PLUGINS[*]}")"
  export EXTRA_PLATFORM_PLUGINS
  echo "Using Wayland platform plugin(s): $EXTRA_PLATFORM_PLUGINS"
else
  unset EXTRA_PLATFORM_PLUGINS
  echo "WARNING: No Wayland platform plugin found under $QT_PLUGINS_DIR/platforms" >&2
fi

export PATH="$TOOLS_DIR/linuxdeploy-plugin-qt/usr/bin:$PATH"
export QMAKE="$QMAKE_BIN"
export QML_SOURCES_PATHS="$ROOT_DIR/crates/split-gui/qml"
export DISABLE_COPYRIGHT_FILES_DEPLOYMENT=1
export NO_STRIP=1

"$TOOLS_DIR/linuxdeploy/usr/bin/linuxdeploy" \
  --appdir "$APPDIR" \
  --executable "$APPDIR/usr/bin/split-gui-rs" \
  --executable "$APPDIR/usr/bin/splitgames" \
  --executable "$APPDIR/usr/bin/split-backdrop" \
  --executable "$APPDIR/usr/bin/split-tui" \
  --desktop-file "$DESKTOP_TMP" \
  --icon-file "$ROOT_DIR/assets/icons/split-gui-256.png" \
  --icon-filename "split-gui" \
  --plugin qt

# 5) Kirigami + org.kde.desktop + Wayland eklentilerini eksiksiz kopyala
copy_qml_mod() {
  local rel="$1"
  if [ -d "$QT_QML_DIR/$rel" ] && [ ! -d "$APPDIR/usr/qml/$rel" ]; then
    mkdir -p "$APPDIR/usr/qml/$(dirname "$rel")"
    cp -a "$QT_QML_DIR/$rel" "$APPDIR/usr/qml/$rel"
  fi
}
for mod in \
  org/kde/kirigami \
  org/kde/desktop \
  org/kde/qqc2desktopstyle \
  org/kde/sonnet \
  org/kde/iconstheme \
  QtQml/Models \
  QtQuick/Dialogs; do
  copy_qml_mod "$mod"
done

for pdir in \
  wayland-decoration-client \
  wayland-graphics-integration-client \
  wayland-shell-integration \
  kf6/kirigami \
  iconengines \
  imageformats; do
  if [ -d "$QT_PLUGINS_DIR/$pdir" ] && [ ! -d "$APPDIR/usr/plugins/$pdir" ]; then
    mkdir -p "$APPDIR/usr/plugins/$(dirname "$pdir")"
    cp -a "$QT_PLUGINS_DIR/$pdir" "$APPDIR/usr/plugins/$pdir"
  fi
done

if [ ! -d "$APPDIR/usr/qml/org/kde/kirigami" ]; then
  echo "ERROR: org.kde.kirigami QML module missing from AppDir!" >&2
  exit 1
fi

# linuxdeploy --deploy-deps-only recursive DEGIL; .so iceren TUM alt klasorleri tek tek ver
mapfile -t DEP_SUBDIRS < <(
  find "$APPDIR/usr/qml" "$APPDIR/usr/plugins" -type f \( -name '*.so' -o -name '*.so.*' \) -printf '%h\n' 2>/dev/null | sort -u
)
if [ "${#DEP_SUBDIRS[@]}" -gt 0 ]; then
  DEP_ARGS=()
  for d in "${DEP_SUBDIRS[@]}"; do
    DEP_ARGS+=(--deploy-deps-only "$d")
  done
  echo "Deploying dependencies recursively for ${#DEP_SUBDIRS[@]} QML/plugin subdirectory(ies)..."
  "$TOOLS_DIR/linuxdeploy/usr/bin/linuxdeploy" --appdir "$APPDIR" "${DEP_ARGS[@]}"
fi

# Kati denetim: hicbir .so 'not found' vermemeli ve hicbir Qt6/KF6/Kirigami/ICU host /usr/lib'den gelmemeli
python3 - "$APPDIR" <<'AUDIT'
import os, re, subprocess, sys
from pathlib import Path

appdir = Path(sys.argv[1]).resolve()
lib_dir = str((appdir / "usr" / "lib").resolve()) + os.sep
env = os.environ.copy()
env["LD_LIBRARY_PATH"] = str((appdir / "usr" / "lib").resolve())

targets = []
for sub in ("usr/bin", "usr/qml", "usr/plugins", "usr/lib"):
    base = appdir / sub
    if not base.is_dir():
        continue
    for p in sorted(base.rglob("*")):
        if not p.is_file() or p.is_symlink():
            continue
        if sub == "usr/bin" or p.name.endswith(".so") or ".so." in p.name:
            targets.append(p)

sensitive = re.compile(r"^(libQt6|libKF6|libKirigami|libicu)")
errors = []
for t in targets:
    res = subprocess.run(["ldd", str(t)], env=env, text=True, capture_output=True)
    for line in res.stdout.splitlines():
        s = line.strip()
        if "not found" in s:
            errors.append(f"{t.relative_to(appdir)}: {s}")
        elif "=>" in s:
            left, right = s.split("=>", 1)
            soname = left.strip()
            rpath = right.strip().split(" ", 1)[0]
            if sensitive.match(soname) and rpath.startswith("/") and not rpath.startswith(lib_dir):
                errors.append(f"{t.relative_to(appdir)}: LEAKED {soname} -> {rpath}")

if errors:
    print("ERROR: AppDir library audit failed:", file=sys.stderr)
    for e in errors[:80]:
        print("  " + e, file=sys.stderr)
    if len(errors) > 80:
        print(f"  ... ({len(errors) - 80} more)", file=sys.stderr)
    sys.exit(1)
print(f"OK: Audited {len(targets)} ELF/plugin file(s); zero missing or leaked Qt6/KF6/Kirigami/ICU libs.")
AUDIT

# 6) 21 multicall symlink
MULTICALL_LINKS=(
  split-run split-wrap split-tile split-stop split-audio split-chord
  split-add split-register split-remove split-upgrade split-handler
  split-handler.py split-steam-shortcut split-emu-cfg split-modpack
  split-recipe split-deps split-stream split-remote split-backup split-pad split-scan
)
for link in "${MULTICALL_LINKS[@]}"; do
  ln -sfn splitgames "$APPDIR/usr/bin/$link"
done

# 7) Opt-in root yardimcilari ve referans sistem dosyalari
install -m 0755 "$ROOT_DIR/target/release/split-netexec" "$APPDIR/usr/lib/splitgames/split-netexec"
install -m 0755 "$ROOT_DIR/target/release/split-lan-relay" "$APPDIR/usr/lib/splitgames/split-lan-relay"
install -m 0755 "$ROOT_DIR/system/sbin/split-net-setup" "$APPDIR/usr/lib/splitgames/split-net-setup"
install -m 0755 "$ROOT_DIR/system/sbin/split-net-diag" "$APPDIR/usr/lib/splitgames/split-net-diag"
cp -a "$ROOT_DIR/system" "$APPDIR/usr/lib/splitgames/system"
install -m 0644 "$ROOT_DIR/assets/icons/split-gui.svg" "$APPDIR/usr/share/icons/hicolor/scalable/apps/split-gui.svg"

# 8) Ozel AppRun (once linuxdeploy symlink'ini sil; yoksa split-gui-rs ustune yazar!)
rm -f "$APPDIR/AppRun"
cat <<'APPRUN' > "$APPDIR/AppRun"
#!/usr/bin/env bash
set -euo pipefail
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin:$PATH"

case "${1:-}" in
  --cli)
    shift
    exec "$HERE/usr/bin/splitgames" "$@"
    ;;
  --tui)
    shift
    exec "$HERE/usr/bin/split-tui" "$@"
    ;;
  --extract-net)
    DEST="${2:-./splitgames-net}"
    mkdir -p "$DEST"
    cp -a "$HERE/usr/lib/splitgames/." "$DEST/"
    echo "Extracted split-net helpers to $DEST"
    echo "Install root helpers manually with:"
    echo "  sudo install -o root -g root -m 0755 $DEST/split-netexec /usr/local/sbin/split-netexec"
    echo "  sudo install -o root -g root -m 0755 $DEST/split-lan-relay /usr/local/sbin/split-lan-relay"
    exit 0
    ;;
esac

export SPLIT_ORIG_LD_LIBRARY_PATH="${LD_LIBRARY_PATH:-}"
export LD_LIBRARY_PATH="$HERE/usr/lib${LD_LIBRARY_PATH:+:$LD_LIBRARY_PATH}"
export QT_PLUGIN_PATH="$HERE/usr/plugins"
export QT_QPA_PLATFORM_PLUGIN_PATH="$HERE/usr/plugins/platforms"
export QML_IMPORT_PATH="$HERE/usr/qml"
export QML2_IMPORT_PATH="$HERE/usr/qml"
if [ "${SPLIT_KEEP_QT_THEME:-0}" != "1" ]; then
  unset QT_QPA_PLATFORMTHEME QT_STYLE_OVERRIDE
fi
if [ -z "${QT_QUICK_CONTROLS_STYLE:-}" ]; then
  if [ -d "$HERE/usr/qml/org/kde/desktop" ]; then
    export QT_QUICK_CONTROLS_STYLE="org.kde.desktop"
  else
    export QT_QUICK_CONTROLS_STYLE="Fusion"
  fi
fi

exec "$HERE/usr/bin/split-gui-rs" "$@"
APPRUN
chmod 0755 "$APPDIR/AppRun"

# 9) AppDir butunluk kontrolu ve paketleme
DESKTOP_COUNT="$(find "$APPDIR" -maxdepth 1 -name '*.desktop' | wc -l)"
if [ "$DESKTOP_COUNT" -ne 1 ]; then
  echo "ERROR: Expected exactly 1 .desktop file in AppDir root, found $DESKTOP_COUNT" >&2
  exit 1
fi
desktop-file-validate "$APPDIR"/*.desktop
if [ ! -e "$APPDIR/.DirIcon" ]; then
  if [ -e "$APPDIR/split-gui.png" ]; then
    ln -sfn split-gui.png "$APPDIR/.DirIcon"
  else
    cp -a "$ROOT_DIR/assets/icons/split-gui-256.png" "$APPDIR/.DirIcon"
  fi
fi
[ -e "$APPDIR/.DirIcon" ] || { echo "ERROR: .DirIcon missing in $APPDIR" >&2; exit 1; }
[ ! -L "$APPDIR/AppRun" ] && [ -f "$APPDIR/AppRun" ] && [ -x "$APPDIR/AppRun" ] || {
  echo "ERROR: AppRun must be a regular executable file in $APPDIR" >&2
  exit 1
}
SPLIT_GUI_TYPE="$(file -b "$APPDIR/usr/bin/split-gui-rs")"
case "$SPLIT_GUI_TYPE" in
  *ELF*) ;;
  *)
    echo "ERROR: split-gui-rs is not an ELF binary: $SPLIT_GUI_TYPE" >&2
    exit 1
    ;;
esac
chmod -R a+rX "$APPDIR"

APPIMAGE_NAME="SplitGames-${VERSION}-x86_64.AppImage"
if [ -d "$TOOLS_DIR/appimagetool/usr/lib/appimagekit" ]; then
  export PATH="$TOOLS_DIR/appimagetool/usr/lib/appimagekit:$PATH"
fi
ARCH=x86_64 VERSION="$VERSION" "$TOOLS_DIR/appimagetool/usr/bin/appimagetool" \
  --no-appstream \
  --comp zstd \
  --mksquashfs-opt -Xcompression-level --mksquashfs-opt 10 \
  --runtime-file "$RUNTIME_FILE" \
  "$APPDIR" \
  "$OUT_DIR/$APPIMAGE_NAME"

chmod 0755 "$OUT_DIR/$APPIMAGE_NAME"
echo "OK: $OUT_DIR/$APPIMAGE_NAME"
