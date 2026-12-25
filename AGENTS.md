# SplitGames agent instructions

## Overview
- Repo: https://github.com/hypf1xy/SplitGames | Branch: `main` (never delete/rewrite `legacy-python` or tags `v1.0.0..v2.0.1`).
- Version: read `Cargo.toml` (do not hardcode versions in docs).
- Stack: Rust Edition 2024 (resolver 3), `CXX-Qt 0.10` + QML (`Qt 6.12 LTS`, `QtQuick.Controls.Basic`/`Templates`, custom `Theme`/`I18n`/`Sg*`, no Kirigami), `smithay-client-toolkit`, `ratatui`, `zbus`, `nix`.
- Target OS: CachyOS (Arch-based), KDE Plasma 6.8 Wayland.
- Workflow: A coding agent (Google Antigravity, free tier) reads, edits and runs commands in the local checkout. Keep context small and edits minimal, and verify behavior.

## Source of truth (in conflict order)
1. Source code & `Cargo.toml` / crate manifests
2. `.github/workflows/` (`ci.yml`, `release.yml`)
3. Current scripts & `system/` config
4. `docs/BLUEPRINT_STATUS.md` (completed work; verify against code)
5. `docs/ROADMAP.md` (remaining planned work)
6. Other docs & historical notes

Never invent filenames, APIs, test results, or token counts. Never claim a check passed unless actually executed and observed; clearly distinguish static review from executed verification.

## Context and tokens (follow strictly)
- Do not read by default: `README.md`, `Cargo.lock` (unless resolving deps), `target/`, `.git/`, `.qmlls.ini`, backups, local game JSONs, save profiles, screenshots, or full dumps of large files (`bridge.rs`, `add.rs`, `wrap.rs`, `handler.rs`, `EditorPage.qml`, `ManagerPage.qml`, `SettingsPage.qml`, `LibraryPage.qml`, `FixesPage.qml`).
- Search before reading: Run `rg -n '<symbol>' crates/` first, then `rg -n -C 15` or read only the needed line range. Expand only when a real dependency requires it.
- Keep command output small: Prefer `--message-format=short` and `-q` for Cargo. Filter large logs to the failing lines plus context.
- One narrow task per session: One commit per successful step (ask first). Do not update `README.md`, `docs/BLUEPRINT_STATUS.md`, or `docs/ROADMAP.md` during routine `fix`/`feat` tasks unless asked; batch doc syncs before releases.
- No secrets or personal data: Redact tokens, credentials, real usernames, and personal home paths from logs and patches.

## Subagents and model routing (free tier)
- Chief (main agent) runs on `gemini-helium`. Orchestrate, edit files, synthesize findings, and run final verification—do not dump/scan whole modules yourself when delegating is cheaper.
- **Never spawn subagents with `Model: inherit`** on the free tier (it drains the chief's `gemini-helium` quota). Use:
  - `split-auditor` (`model: flash`) for single-crate/module audits (proxy fallback order: `gemini-4-hydrogen` -> `gemini-3.8-flash` -> `gemini-3.6-flash` -> `gemini-3.5-flash-lite`).
  - `split-scanner` (`model: flash_lite`) for symbol lookup, inventory, and log filtering.
- Read-only parallel, single writer: only the main agent edits files. Run at most 1–2 subagents concurrently on free tier; never allow nested subagents.
- Require concise `file:line` evidence from subagents (do not re-read files they already audited unless editing or verifying a critical bug).
- On `429` / `RESOURCE_EXHAUSTED`, do not blindly retry or `kill` errored subagents; inspect their transcript/log, preserve completed findings, and resume only remaining work.

## Workspace and file map (verify paths before editing)
`Cargo.toml` is the source of truth (10 workspace crates):
- `crates/split-core/src/`: Pure Rust core (no Qt).
  - Add/register/remove: `add.rs` *(large)*, `register.rs`, `remove.rs`
  - Launch/isolation/controllers: `run/{args,doctor,env,mod,overlay,prefix,reaper,session}.rs`, `wrap.rs`, `sandbox.rs`, `stagger.rs`, `virtual_pad.rs`, `input_filter.rs`, `chord.rs`, `stop.rs`
  - Window layout: `layout.rs`, `tile.rs`
  - Saves & backups: `save_guard.rs`, `backup.rs`
  - Untrusted input: `archive.rs`, `handler.rs` *(large)*, `recipe.rs`
  - Config & status: `config.rs`, `paths.rs`, `status.rs`
- `crates/split-cli`: Multicall `splitgames` binary (`~/.local/bin/` symlinks: `split-run`, `split-wrap`, `split-tile`, `split-stop`, `split-audio`, `split-chord`, `split-add`, `split-register`, `split-remove`, `split-upgrade`, `split-handler`, `split-handler.py`, `split-steam-shortcut`, `split-emu-cfg`, `split-modpack`, `split-recipe`, `split-deps`, `split-stream`, `split-remote`, `split-backup`, `split-pad`, `split-scan`). Verify install scripts before changing aliases.
- `crates/split-gui`: Built as `target/release/split-gui`, installed as `~/.local/bin/split-gui-rs`. Fullscreen `--gamepad` default (`--windowed`/`F11` toggles). `src/{main,bridge,gamepad,ipc,models,picker,prefs,runner,tray}.rs`; `qml/` (EN/TR `I18n.qml`, 5 themes: `obsidian`/`slate`/`moss`/`paper`/`system`, `WallpaperArt.qml`, `kdialog`/`zenity` via `picker.rs`, atomic `gui-prefs.json` via `prefs.rs`). `bridge.rs` is very large (2,983 lines)..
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
```
Do not add `--lib`. It fails on crates without a library target.

### 2. CI parity (before a PR or cross-crate change)
Verify against `.github/workflows/ci.yml`.
```bash
cargo clippy --locked --workspace --exclude split-gui --all-targets --message-format=short -- -D warnings
cargo clippy --locked -p split-gui --all-targets --message-format=short -- -D warnings
cargo test --locked -q -p split-core --lib
cargo test --locked -q -p split-net -p split-scan -p split-net-shim -p split-padfwd -p split-rtc
cargo test --locked -q -p split-gui
cargo build --locked -p split-gui
shellcheck -S warning system/sbin/split-net-setup system/sbin/split-net-diag install.sh scripts/build-appimage.sh
cargo audit
```
For `qmllint`, reuse the CI command and filter only the harmless `does not exist` / `not declared as singleton in qmldir` lines from `cxx-qt-build`'s generated `qmldir`.

### 3. Release and smoke tests (only at final handoff or release prep)
```bash
cargo build --release -p split-cli -p split-backdrop -p split-tui -p split-net -p split-gui
XDG_RUNTIME_DIR="$(mktemp -d)" && chmod 700 "$XDG_RUNTIME_DIR" \
  && QT_QPA_PLATFORM=offscreen ./target/release/split-gui --smoke; s=$?; rm -rf "$XDG_RUNTIME_DIR"; (exit $s)
./target/release/split-tui --smoke
```

Notes:
- `~/.local/bin/split-update` runs clippy, `split-core` lib tests, `split-net` tests, and `qmllint -I <qml_modules>` (ignores `--full`/`--sync`/`--sudo`/`--no-context`; does not write `~/SplitScreen-Context.md`).
- Add a test for every behavior change, especially saves, mounts, and cleanup.
- Passing checks do not prove games work. Always list what needs testing on real hardware (2–4 players, different controllers, native & Proton).

## Security and compatibility (hard constraints)
If a task seems to require weakening any rule here, explain the impact and stop before changing it.

- Privilege boundary: Never run `sudo` inside `split-gui`, `split-tui`, or `split-cli`. Keep privileged helpers in `/usr/local/sbin/`.
- Legacy XDG paths: Preserve `~/.local/share/split-screen/`, `~/.config/split-gui/ui.json` (plus GUI-only `gui-prefs.json` and optional `wallpaper-*`), `$XDG_RUNTIME_DIR/split-run/`. Schema migrations must be explicit and atomic.
- Untrusted input: Treat all user paths, handler/recipe files, archives, XML, configs, IPC, network data, and downloads as untrusted. Preserve:
  - Strict slug validation (`^[A-Za-z0-9._-]+$`, no `..`, no leading `.` or `-`)
  - Zip-Slip/symlink/SUID rejection (`zip >= 9.9`, `tar >= 0.4.46`)
  - XML `DOCTYPE`/`ENTITY` rejection (`quick-xml >= 0.42`)
  - HTTPS-only downloads, SHA-256 verification, atomic temp-file + rename writes
- Specific constraints:
  - Keep `serde_json >= 1.0.157` (`RUSTSEC-2026-0650`) and direct `libc::getpwnam_r`/`getpwuid_r` in `split-netexec` (`nix#2885`).
  - In `split-lan-relay`: never pass `O_NOFOLLOW` on `/proc/self/ns/net` (returns `ELOOP`); keep `O_NOFOLLOW` on `/run/netns/split-p*` and keep the 17-instruction cBPF filter + `SO_LOCK_FILTER`.
  - `.cargo/audit.toml` ignores `RUSTSEC-2026-0370/0371/0372` (`unmaintained` via `ksni 0.3.9` -> `zbus 5`). Remove once `ksni` migrates to `zbus 6`.
- Repo hygiene: Never commit `target/`, `.qmlls.ini`, `.bak`, local game JSONs, save profiles, real usernames, home paths, or repack/site names. Never overwrite `/usr/local/sbin/*.py.bak` or `~/.local/share/split-screen/backups/py-legacy/`. Inspect `git status --short` and diff before staging.

## Agent Workflow
- Before editing: give a short plan with the files you will change.
- Edit files directly; do not paste whole files or long diffs into chat.
- Ask before `sudo`, installing packages, running `install.sh`, launching games, deleting files, `git commit` or `git push`. Never force-push or `git reset --hard`.
- When done, report: what changed, commands run and their results, unrun checks, and what needs real-hardware testing.

## Open Tasks (only when asked, one at a time)
1. Warn in `README.md`/`SECURITY.md` that `split-net-setup` disables host bridge netfiltering (affects Docker `--icc=false`).
2. Split `add.rs`, then `bridge.rs`, into modules without changing behavior.
3. Move testable GUI logic into `split-core`.
4. Run `split-gui` tests in `ci.yml`.
5. Wire up or remove `split-rtc` and `split-net-shim`.
