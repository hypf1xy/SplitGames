# SplitGames agent instructions

## Overview
- Repo: https://github.com/hypf1xy/SplitGames | Branch: `main` (never delete/rewrite `legacy-python` or tags `v1.0.0..v2.0.1`).
- Version: read `Cargo.toml` (do not hardcode versions in docs).
- Stack: Rust Edition 2024 (resolver 3), `CXX-Qt 0.10` + QML (`Qt 6.12 LTS`, `QtQuick.Controls.Basic`/`Templates`, custom `Theme`/`I18n`/`Sg*`, no Kirigami), `smithay-client-toolkit`, `ratatui`, `zbus`, `nix`.
- Target OS: Linux Wayland (KWin, Hyprland, niri; tested on CachyOS, KDE Plasma 6.8 Wayland).
- Workflow: A coding agent reads, edits, and runs commands in the local checkout. Keep context small and edits minimal, and verify behavior.

## Source of truth (in conflict order)
1. Source code, `Cargo.toml`, and crate manifests
2. `.github/workflows/` (`ci.yml`, `release.yml`)
3. Current scripts (`install.sh`, `scripts/`) & `system/` config
4. `docs/BLUEPRINT_STATUS.md` (completed work; verify against code)
5. `docs/ROADMAP.md` (remaining planned work)
6. Other docs & historical notes

Never invent filenames, APIs, test results, or token counts. Never claim a check passed unless actually executed and observed; clearly distinguish static review from executed verification.

## Context and tokens (follow strictly)
- Do not read by default: `README.md` (unless editing docs/releases), `Cargo.lock` (unless resolving deps), `target/`, `.git/`, `.qmlls.ini`, backups, local game JSONs, save profiles, screenshots, or full dumps of large files (`bridge.rs`, `add.rs`, `wrap.rs`, `handler.rs`, `EditorPage.qml`, `ManagerPage.qml`, `SettingsPage.qml`, `LibraryPage.qml`, `FixesPage.qml`).
- Search before reading: Run `rg -n '<symbol>' crates/` first, then `rg -n -C 15` or read only the needed line range. Expand only when a real dependency requires it.
- Keep command output small: Prefer `--message-format=short` and `-q` for Cargo. Filter large logs to the failing lines plus context.
- One narrow task per session: One commit per successful step (ask first). Do not update `README.md`, `docs/BLUEPRINT_STATUS.md`, or `docs/ROADMAP.md` during routine `fix`/`feat` tasks unless asked; batch doc syncs before releases.
- No secrets or personal data: Redact tokens, credentials, real usernames, and personal home paths from logs and patches.

## Workspace and file map (verify paths before editing)
`Cargo.toml` is the source of truth (10 workspace crates):
- `crates/split-core/src/`: Pure Rust core (no Qt).
  - Add/register/remove: `add.rs` *(large)*, `register.rs`, `remove.rs`
  - Launch/isolation/controllers: `run/{args,doctor,env,mod,overlay,prefix,reaper,session}.rs`, `wrap.rs`, `sandbox.rs`, `stagger.rs`, `virtual_pad.rs`, `input_filter.rs`, `chord.rs`, `stop.rs`
  - Window layout: `layout.rs`, `tile.rs`
  - Saves & backups: `save_guard.rs`, `backup.rs`
  - Untrusted input: `archive.rs`, `handler.rs` *(large)*, `recipe.rs`
  - Config & status: `config.rs`, `paths.rs`, `status.rs`
- `crates/split-cli`: Multicall `splitgames` binary (`~/.local/bin/` symlinks; source of truth: `install.sh`). Verify install scripts before changing aliases.
- `crates/split-gui`: Built as `target/release/split-gui`, installed as `~/.local/bin/split-gui-rs`. Supports windowed and `--gamepad` fullscreen modes (`F11` toggles; verify default in `src/main.rs`). `bridge.rs` *(large)*.
- `crates/split-backdrop`: Wayland `zwlr_layer_shell_v1` black backdrop helper.
- `crates/split-tui`: Terminal UI (`split-tui`).
- `crates/split-net`: Hardened root helpers (`split-netexec`, `split-lan-relay`), installed to `/usr/local/sbin/` (`root:root`, `0755`).
- Auxiliary crates (included in CI tests): `split-scan` & `split-padfwd` (supporting libs); `split-rtc` & `split-net-shim` (not yet wired to other crates; verify callers before editing).
- `system/`: Bash `split-net-setup` / `split-net-diag`, systemd units, `hardening.conf`, example `sudoers`.
- `docs/`: Backlog in `ROADMAP.md`, completed phases in `BLUEPRINT_STATUS.md`.

## Architecture and refactoring
- Keep `split-core` free of Qt dependencies and keep plain QML (no Kirigami unless asked).
- Add a new crate only for a separate binary, heavy dependency, or clear security boundary. Prefer private modules inside existing crates.
- Do not mix large refactors with behavior changes. Split by responsibility and preserve public APIs, FFI/CXX-Qt declarations, QML contracts, signals, and tests:
  - `crates/split-gui/src/bridge.rs`: move new/refactored `impl qobject::SplitApp` logic under `bridge/{library,gamepad,editor,manager,fixes,settings,wallpaper,logs_tray}.rs`.
  - `crates/split-core/src/handler.rs`: split under `handler/{mod,encoding,vars,ini_text,xml}.rs` (mirror `run/`).
  - `crates/split-core/src/add.rs`: split incrementally by responsibility.
  - Large QML pages (`EditorPage`, `ManagerPage`, `SettingsPage`, `LibraryPage`, `FixesPage`): extract reusable components to `crates/split-gui/qml/components/`.

## Verification
If `scripts/check.sh` exists, prefer it after changes (`--no-gui` without Qt).

### 1. Inner loop (only crates you edited)
```bash
cargo clippy -p <crate> --all-targets --message-format=short -- -D warnings
cargo test -q -p <crate>