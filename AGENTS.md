# AGENTS.md — SplitGames

Linux Wayland split-screen game launcher (1–4 players, single install).
Branch: `main` (never rewrite/delete `legacy-python` or tags `v1.0.0..v2.0.1`).
Version: read `Cargo.toml` (`[workspace.package]`), never hardcode it.
Stack: Rust 2024 (resolver 3), CXX-Qt 0.10 + QML (`QtQuick.Controls.Basic`/`Templates`, custom `Theme`/`I18n`/`Sg*`, no Kirigami), `smithay-client-toolkit`, `ratatui`, `zbus 6.8`, `nix`/`rustix`.
Target: Linux Wayland (KWin 6, Hyprland, niri; tested on CachyOS + KDE Plasma).

## Commands
- Inner loop (edited crate only):
  `cargo clippy --locked -p <crate> --all-targets --message-format=short -- -D warnings && cargo test --locked -q -p <crate>`
  *(Never add `--lib` generically; it fails on bin-only crates.)*
- `split-core` tests: `cargo test --locked -q -p split-core --lib`
- Full CI parity before handoff: `scripts/check.sh` (`--no-gui` without Qt). See `.agents/skills/verify/SKILL.md`.
- Local check with `/usr/local/sbin` SHA-256 drift warning: `scripts/split-update`.

## Map (10 workspace crates)
- `crates/split-core`: Pure Rust core (no Qt). `run/` (incl. `scope.rs`), `ns/` (native `unshare`/`pivot_root`, `landlock`), `wrap.rs`, `sandbox.rs`, `mangohud.rs`, `pipewire_cfg.rs`, `virtual_pad.rs`, `input_filter.rs`, `stagger.rs`, `layout.rs`, `tile.rs`, `audio.rs`, `stop.rs`, `save_guard.rs`, `backup.rs`, `archive.rs`, `handler.rs`, `recipe.rs`, `add.rs`/`register.rs`/`remove.rs`/`upgrade.rs`, `config.rs`, `paths.rs`, `status.rs`, `validate.rs`.
- `crates/split-cli`: Multicall `splitgames` binary (23 symlinks incl. `split-doctor`; internal `__ns-helper`). Keep `install.sh`, `scripts/build-appimage.sh`, and `packaging/aur/PKGBUILD` in sync.
- `crates/split-gui`: Binary `split-gui`, installed as `split-gui-rs`. Normal window default (`--gamepad`/`--fullscreen` for fullscreen, `--windowed` forces normal, `F11` toggles). `src/{main,bridge,models,gamepad,ipc,picker,prefs,runner,tray}.rs` + `qml/` (EN/TR `I18n.qml`, 5 themes, `WallpaperArt.qml`).
- `crates/split-backdrop`: Wayland `zwlr_layer_shell_v1` backdrop/dividers.
- `crates/split-tui`: Terminal UI (`ratatui 0.30`).
- `crates/split-net`: Hardened root helpers `split-netexec`, `split-lan-relay` (`/usr/local/sbin/`, `root:root 0755`) + `pasta_sync`.
- `split-scan`, `split-padfwd`: Supporting libs (wired into `split-cli`/`split-gui`/`split-core`).
- `split-net-shim`, `split-rtc`: Standalone CI-tested libs (not wired into binaries yet; verify callers first).
- `crates/split-mcp`: Separate binary `split-mcp` (stdio MCP 2026-07-28, `rmcp 3.17.0` `default-features = false` + `chrono` kapalı, 1 MiB cap; 9 §6.9 tools, fail-closed smoke/screenshot backends, static-only probe). Drift test: `schemas/mcp-tools.snapshot.json`.
- `system/`: `split-net-setup`, `split-net-diag`, systemd units, `hardening.conf`, sudoers example.
- Area rules (read before editing those areas): `.agents/rules/split-net.md`, `.agents/rules/split-ns.md`, `.agents/rules/split-gui.md`.

## Boundaries
**Always:**
- Search (`rg -n`) first; read only needed line ranges of large files (`bridge.rs`, `add.rs`, `wrap.rs`, `handler.rs`, large QML pages).
- Do not read by default: `README.md`, `Cargo.lock` (unless resolving deps), `target/`, `.git/`, `.qmlls.ini`, backups, screenshots, local game JSONs/saves.
- Give a short file plan before editing. Edit files directly; do not paste whole files or long diffs into chat.
- Add or update a test for every Rust behavior change (especially saves, mounts, cleanup).
- Report only checks actually executed and list what needs real-hardware testing (2–4 players, controllers, native & Proton).

**Ask first:**
- `git commit`, `git push`, tags, deleting files, installing packages, `install.sh`, launching games, new dependencies or crates.
- Changes to `ns/`, `sandbox.rs`, `split-net/`, `system/`, sudoers, `.github/workflows/`.

**Never:**
- Run `sudo`, `install.sh --with-net`, or `systemctl` yourself; print the command for the user.
- Force-push, `git reset --hard`, or delete/rewrite `legacy-python` or tags `v1.0.0..v2.0.1`.
- Add Qt deps to `split-core`, or Kirigami to `split-gui` unless asked.
- Commit `target/`, `.qmlls.ini`, `.bak`, secrets, personal paths, IP logs, real usernames, game files, saves, `.dll`/`.so`, or repack/site names.
- Overwrite `/usr/local/sbin/*.py.bak` or `~/.local/share/split-screen/backups/py-legacy/`.

## Security & Legacy Invariants
- Never weaken privilege boundaries or input validation without stopping and explaining the impact. Read `SECURITY.md` first.
- Preserve XDG paths: `~/.local/share/split-screen/`, `~/.config/split-gui/ui.json` (`gui-prefs.json`, `wallpaper-*`), `$XDG_RUNTIME_DIR/split-run/`.
- Untrusted input: slug regex `^[A-Za-z0-9._-]+$` (no `..`, leading `.`/`-`), Zip-Slip/symlink/SUID rejection (`zip >= 9.9`, `tar >= 0.4.46`), XML `DOCTYPE`/`ENTITY` rejection (`quick-xml >= 0.42`), HTTPS-only + SHA-256 + atomic writes, strip recipe hooks by default.
- Specific pins: `serde_json >= 1.0.157` (`RUSTSEC-2026-0650`); `split-netexec` direct `libc::getpwnam_r`/`getpwuid_r` (`nix#2885`); `split-lan-relay` no `O_NOFOLLOW` on `/proc/self/ns/net` (`ELOOP`), keep `O_NOFOLLOW` on `/run/netns/split-p*` and 17-insn cBPF + `SO_LOCK_FILTER`; `.cargo/audit.toml` ignores only `RUSTSEC-2026-0370/0371/0372` (`ksni 0.3.9` -> `zbus 5`).

## Conventions & Refactor Direction
- Small diffs; never mix big refactors with behavior changes. Preserve public APIs, CXX-Qt declarations, QML contracts and signals.
- UI: `QtQuick.Controls.Basic`/`Templates`, `Theme`, `I18n`, `Sg*` components (all new UI strings go through `I18n`).
- Refactor targets (when asked): `bridge.rs` -> `bridge/`, `handler.rs` -> `handler/`, split `add.rs` gradually, extract QML components.
- Sync `README.md`, `docs/BLUEPRINT_STATUS.md`, `docs/ROADMAP.md` only when asked or before a release.

## Source of Truth (highest first)
Source & `Cargo.toml` > `.github/workflows/` > `install.sh`, `scripts/`, `system/` > `docs/BLUEPRINT_STATUS.md` > `docs/ROADMAP.md` > `README.md`.
Never invent filenames, APIs, test results, or token counts; separate static review from executed checks.

## Auto-Workflow (Default When Not Specified)
- Broad file/symbol/caller searches: delegate to the `split-scanner` subagent (`flash_lite`) before reading many files yourself.
- Single-crate, QML, or CI/system read-only audits: delegate to `split-auditor` (`flash`) for verified `file:line` findings.
- Bugs, Wayland/gamepad/mount/net regressions: follow `diagnosing-bugs` (build a red-capable repro loop before editing).
- Rust behavior changes: apply `tdd` + `rust-patterns` + `rust-testing`.
- After every edit: follow `.agents/skills/verify/SKILL.md` (inner-loop clippy+test while iterating, `scripts/check.sh` before handoff) and run a `code-review` pass on `git diff`.
- Keep all existing **Ask first** and **Never** boundaries above strictly enforced.

## Area Rules Bridge (`.agents/rules/*.md`)
Read the matching rule file before editing the listed area:

| Rule file | Applies to |
|---|---|
| `.agents/rules/decisions.md` | Project decisions / phase order (`@docs/specs/DECISIONS.md` wins on conflict) |
| `.agents/rules/split-gui.md` | `crates/split-gui/**` (CXX-Qt 0.10, QML, Theme/I18n) |
| `.agents/rules/split-mcp.md` | `crates/split-mcp/**`, `schemas/mcp-tools.snapshot.json` |
| `.agents/rules/split-net.md` | `crates/split-net/**`, `system/**` |
| `.agents/rules/split-ns.md` | `crates/split-core/src/ns/**`, `sandbox.rs`, `wrap.rs` |
| `.agents/rules/split-security.md` | `crates/split-trust/**`, `crates/split-sandbox/**`, `crates/split-handler-spec/**`, `crates/split-orchestrator/**`, `crates/split-wasm-host/**` |

## Auto Skills
- `verify`: run before declaring any coding task finished (inner-loop clippy+test while iterating, `scripts/check.sh` before handoff); never omit skipped checks or claim a check passed if it was not executed.
- `rust-review`: invoke when writing or reviewing Rust code touching `unsafe`, FFI, concurrency, crypto, parsing, auth, subprocesses, or filesystem paths.
- `differential-review`: invoke when reviewing a git diff, PR, or multi-file change before commit/push.
- `security-audit` and `release`: invoke **only** when the user explicitly asks for a full/phase/release security audit or a release/version bump/tag.
