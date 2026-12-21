# SplitGames Agent Instructions

## Overview
- Repository: https://github.com/hypf1xy/SplitGames
- Default branch: `main` (legacy Python/PySide6 v2.0.1 stays on `legacy-python`; do not delete or rewrite `legacy-python` or tags `v1.0.0..v2.0.1`).
- Stack: Rust Edition 2024 (Cargo resolver 3), `CXX-Qt 0.10` + QML (`Qt 6.12 LTS`, `QtQuick.Controls.Basic` and `QtQuick.Templates`, custom `Theme`, `I18n`, and `Sg*` components, no Kirigami), `smithay-client-toolkit 0.21`, `ratatui 0.30`, `zbus =6.6.0`, `nix 0.32`.
- Target OS: CachyOS (Arch-based), KDE Plasma 6.8 Wayland.

## Workspace Layout
- `crates/split-core`: Pure Rust core library (no Qt dependency).
- `crates/split-cli`: Multicall binary `splitgames`, symlinked in `~/.local/bin/` as `split-run`, `split-wrap`, `split-tile`, `split-stop`, `split-audio`, `split-chord`, `split-add`, `split-register`, `split-remove`, `split-upgrade`, `split-handler`, `split-handler.py`, `split-steam-shortcut`, `split-emu-cfg`, `split-modpack`, `split-recipe`, `split-deps`, `split-stream`, `split-remote`, `split-backup`, `split-pad`, `split-scan`.
- `crates/split-gui`: Built as `target/release/split-gui`, installed as `~/.local/bin/split-gui-rs`. Opens in fullscreen `--gamepad` mode by default (`--windowed` or `F11` switches to windowed mode). Sets `desktopFileName=split-gui`. Supports English and Turkish (`I18n.qml`), five themes (`obsidian`, `slate`, `moss`, `paper`, `system`), a built-in wallpaper (`WallpaperArt.qml`) or a custom image, `kdialog`/`zenity` file dialogs (`src/picker.rs`), and atomic writes for `gui-prefs.json` (`src/prefs.rs`).
- `crates/split-backdrop`: Wayland `zwlr_layer_shell_v1` black backdrop helper.
- `crates/split-tui`: Terminal UI (`split-tui`).
- `crates/split-net`: Hardened root helpers (`split-netexec`, `split-lan-relay`), installed to `/usr/local/sbin/` (`root:root`, `0755`).
- `system/`: Bash `split-net-setup` / `split-net-diag`, systemd units, `hardening.conf`, example `sudoers`.

## Verification Commands
```bash
cargo clippy -p split-core -p split-cli -p split-backdrop -p split-tui -p split-net -p split-gui --all-targets -- -D warnings
cargo test -p split-core --lib
cargo test -p split-gui
cargo test -p split-net
cargo audit
```

Build release binaries:
```bash
cargo build --release -p split-cli -p split-backdrop -p split-tui -p split-net
cargo build --release -p split-gui
./target/release/split-gui --smoke
./target/release/split-tui --smoke
```

Notes on existing scripts and tooling:
- `~/.local/bin/split-update` runs clippy, `split-core` lib tests, `split-net` tests, and `qmllint -I <qml_modules>`. It currently ignores `--full`/`--sync`/`--sudo`/`--no-context` and does not write `~/SplitScreen-Context.md`.
- All 26 QML files pass `qmllint` with no real warnings. Filter out the `does not exist` and `not declared as singleton in qmldir` lines from `cxx-qt-build`'s generated `qmldir`; they are harmless, and `.github/workflows/ci.yml` ignores them.

## Security and Compatibility Rules
- Never run `sudo` inside `split-gui`, `split-tui`, or `split-cli`.
- Keep all XDG paths compatible with `legacy-python`: `~/.local/share/split-screen/`, `~/.config/split-gui/ui.json` (plus GUI-only `~/.config/split-gui/gui-prefs.json` and optional `wallpaper-*`), `$XDG_RUNTIME_DIR/split-run/`.
- Preserve strict slug validation (`^[A-Za-z0-9._-]+$`, no `..`, no leading `.` or `-`), Zip-Slip/symlink/SUID rejection (`zip >= 9.9`, `tar >= 0.4.46`), XML `DOCTYPE`/`ENTITY` rejection (`quick-xml >= 0.42`), HTTPS-only downloads, and atomic temp-file + rename writes.
- Keep `serde_json >= 1.0.157` (RUSTSEC-2026-0650) and direct `libc::getpwnam_r`/`getpwuid_r` in `split-netexec` (avoids `nix#2885`).
- In `split-lan-relay`, never pass `O_NOFOLLOW` when opening `/proc/self/ns/net` (procfs magic link returns `ELOOP`), keep `O_NOFOLLOW` on `/run/netns/split-p*`, and keep the 17-instruction cBPF filter + `SO_LOCK_FILTER` intact.
- `.cargo/audit.toml` ignores `RUSTSEC-2026-0370/0371/0372` (`unmaintained` crates pulled by `ksni 0.3.9` -> `zbus 5`). Remove it once `ksni` migrates to `zbus 6`.
- Do not commit `target/`, `.qmlls.ini`, `.bak` files, local game JSONs, save profiles, real usernames, home paths, or repack/site names.
- Never overwrite `/usr/local/sbin/*.py.bak` or `~/.local/share/split-screen/backups/py-legacy/`.

## Working Style
- Give complete, copy-pasteable commands without placeholders (`TODO`, `unimplemented!()`).
- Prefer small, verifiable step-by-step edits. Test before committing.
- Current prioritized backlog lives in `docs/ROADMAP.md`.
