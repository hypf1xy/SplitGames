# SplitGames v3 Roadmap

Last updated: 2026-12-20
Repository: https://github.com/hypf1xy/SplitGames
Default branch: `main` (previous Python/PySide6 v2.0.1 is on `legacy-python`)

## Verified baseline (v3.0.0)

- Workspace: Rust Edition 2024, resolver 3 (`split-core`, `split-cli`, `split-gui`, `split-backdrop`, `split-tui`, `split-net`)
- Installed user binaries (`~/.local/bin`): `splitgames` (19M), `split-gui-rs` (15M), `split-backdrop` (2.2M), `split-tui` (2.1M)
- Installed root helpers (`/usr/local/sbin`, `root:root 0755`): `split-netexec` (635K), `split-lan-relay` (500K)
- Backups kept: `/usr/local/sbin/{split-netexec,split-lan-relay}.py.bak`, `~/.local/share/split-screen/backups/py-legacy/`
- Tests and checks:
  - `cargo clippy -p split-core -p split-cli -p split-backdrop -p split-tui -p split-net --all-targets -- -D warnings`: clean
  - `cargo test -p split-core --lib`: 47/47 passed
  - `cargo test -p split-net`: 8/8 passed (`split-lan-relay`: 5, `split-netexec`: 3)
  - `qmllint` (25 QML files): 0 real warnings. The `does not exist` and `not declared as singleton in qmldir` lines from `cxx-qt-build`'s generated `qmldir` are filtered out in CI.
  - `cargo audit`: 0 vulnerabilities across 459 crates (1663 advisories); `.cargo/audit.toml` temporarily ignores `RUSTSEC-2026-0370/0371/0372` (`ksni 0.3.9` pulling `zbus 5` crates merged into `zbus 6.0`; upstream port is `iovxw/ksni#48`)
- Root service: `split-lan-relay.service` active under `Type=notify` + `hardening.conf` (`1.4M` RSS, `3M` peak vs Python `15.8M` peak + `7.7M` swap; `systemd-analyze security`: `4.0 OK`)
- Live games verified with screenshots in `docs/screenshots/`: Black Ops II (2P horizontal), Dead Island 2 (2P horizontal, EOS virtual LAN), Minecraft (2P horizontal, native)
- GitHub CI (`ci.yml`): `check-and-test` (`pkg-config`, `libxkbcommon-dev`, `libwayland-dev`) + `audit` both green
- Docs: `README.md`, `SECURITY.md`, `AGENTS.md`, `docs/split-gui.png`, `docs/screenshots/{bo2,di2,mc}.jpg`

## Competitive snapshot (December 2026)

| Feature | SplitGames v3.0.0 | PartyDeck v0.8.7-f | CouchPlay v0.6.x / v0.7.1 (pre) |
| --- | --- | --- | --- |
| Stack | Rust + CXX-Qt 0.10 (`Basic` QML) + TUI | Rust + egui | C++ + Kirigami |
| Virtual LAN (EOS + Goldberg) | Built-in cBPF raw UDP relay (1.4M RSS) | Limited / none | Host network |
| Root needed | Optional `netns` only | No (rootless) | No (rootless sandbox) |
| Pad isolation | `/dev/null` bind-masking | Whitelist (own device only) | Isolated per-player controllers |
| Packaging | Source build | AppImage + SteamOS tarball + AUR | Flatpak |
| Compositors | KWin 6, Hyprland, niri | Mostly KWin 6 | KWin 6 / Wayland |

## P0 — v3.0.1 (completed on `main`, tag `v3.0.1`)

1. **[x] Add application icon to the repo**
   - `desktop/split-gui.desktop` uses `Icon=split-gui`, but no icon file exists in the repo.
   - Add `assets/icons/split-gui.svg` plus `64x64`, `128x128`, `256x256` PNGs and document install path in `README.md`.
2. **[x] Close CI gaps (`.github/workflows/ci.yml`)**
   - Add `shellcheck -S warning system/sbin/split-net-setup system/sbin/split-net-diag` (regressed from v2.0.1 CI).
   - Add `split-gui` clippy, build, `qmllint`, and `QT_QPA_PLATFORM=offscreen` `--smoke` checks (Qt 6 dev packages only; no Kirigami).
3. **[x] GitHub metadata and community files**
   - Replace the old `pyside6` and `kirigami` topics with `rust`, `qt6`, and `cxx-qt`:
     `gh repo edit hypf1xy/SplitGames --remove-topic pyside6 --remove-topic kirigami --add-topic rust --add-topic qt6 --add-topic cxx-qt`
   - Add `.github/dependabot.yml` (weekly Cargo + GitHub Actions).
   - Add `.github/ISSUE_TEMPLATE/{bug_report,game_compatibility}.yml` and `CONTRIBUTING.md`.
   - Consider renaming default branch `v3-rust` -> `main` (optional; keep `legacy-python` untouched).
4. **[x] Silence harmless `qmllint` `qmldir` noise in `split-update`**
   - Filter only the exact `is listed as component in .*qmldir but does not exist` lines while keeping all real `[import]`, `[unqualified]`, and `[missing-property]` warnings visible (or stage a temp `-I` dir with symlinked `qml/`).
   - [x] Removed unused Context / `--sync` / `--full` / `--sudo` buttons from `SystemPage.qml` and stale `context` arm in `bridge.rs`.
5. **[x] `split-lan-relay` observability (`crates/split-net/src/bin/split-lan-relay.rs`)**
   - Log a warning if `SO_LOCK_FILTER` fails instead of `let _ =`.
   - Send systemd `STATUS=active (N/4 slots)` via `NOTIFY_SOCKET` and update it if a slot socket is removed on `EPOLLERR`/`EPOLLHUP`.
   - Optional follow-up: detect recreated `/run/netns/split-p*` inodes and re-open sockets.

## P1 — v3.1.0 (completed on `main`)

1. **[x] Split `crates/split-core/src/run.rs` (~2,650 lines)**
   - Refactor into `crates/split-core/src/run/{mod,args,env,prefix,overlay,session,reaper}.rs` without behavior changes.
2. **[x] Pre-flight game diagnostics (`split-run` doctor)**
   - Warn before launch on known pitfalls found in real testing:
     - Hook references `10.200.1.1` while `netns` is `false`.
     - Plutonium `info.json` `revision < 5202` with `netns: false` (LAN GUID was random before r5202, causing intermittent "You are already connected to the server." errors; r5202+ derives LAN GUID from username hash).
     - Duplicate SteamID/EOS ID across active player profiles.
3. **[x] Pure Rust UTF-16/UTF-8 INI patching in `split-handler`**
   - Support UTF-16 BOM/LE INI files declaratively so games like Black Ops II no longer need a standalone Python `bo2_res_hook.py` pre-hook.
4. **[x] Release automation and packaging**
   - Add `justfile` or `install.sh` (build, install binaries, create symlinks, install icon and `.desktop` files, optional `split-net` install prompt).
   - Add `.github/workflows/release.yml` on tag push (`v*`) to upload release tarballs + `SHA256SUMS`.
   - Add `packaging/aur/PKGBUILD` (`splitgames-git` / `splitgames-bin`) for Arch/CachyOS.
5. **[x] Trim `cxx-qt-lib` features and track upstream updates**
   - Replace `features = ["qt_full"]` in root `Cargo.toml` with selective features (`qt_gui`, `qt_qml`, `qt_quickcontrols`, etc.) to reduce compile time and binary size.
   - Track upcoming `cxx-qt` releases beyond `0.10.0` (still latest as of Dec 2026).
   - Track `ksni` `zbus 6` migration (`iovxw/ksni#48`, not yet on crates.io as of Dec 2026); remove `.cargo/audit.toml` once `RUSTSEC-2026-0370/0371/0372` disappear.
6. **[x] Hardening and parser tests**
   - Add integration/property tests (`proptest` or `cargo-fuzz`) for `split-lan-relay` packet parsing and `rewrite_eos_candidates`, `archive.rs` Zip-Slip/symlink/bomb handling, `handler.rs` XML safety, and `steam_shortcut.rs` binary VDF round-trips.
7. **[x] Compatibility matrix (`docs/COMPATIBILITY.md`)**
   - Document verified games, layouts, `netns`/`eos`/`goldberg` modes, and known quirks (starting with Black Ops II MP/ZM, Dead Island 2, and Minecraft).
   - Optionally add sanitized example JSON recipes in `docs/recipes/` (no copyrighted files or game assets).

## P2 — v3.2.0 (major UX upgrades)

1. **[x] Virtual Xbox 360 (`uinput`) + `/dev/input` whitelist isolation** (`split-pad` + opt-in `input_whitelist` in `split-wrap`)
   - Replace `/dev/null` bind-masking with clean per-slot `/dev/input` whitelisting.
   - Add optional per-player virtual Xbox 360 controller via `/dev/uinput` so DualSense/Switch/unusual pads behave uniformly as XInput and survive wireless sleep/reconnect without losing slots.
2. **[x] Replace JSON string props in `crates/split-gui/src/bridge.rs` (~1,000+ lines)** (`GameListModel`, `PadListModel`, `ProfileListModel` via `QAbstractListModel` in `models.rs`)
   - Move `gamesJson`, `padsJson`, `profilesJson`, etc. to `QAbstractListModel` / typed `QObject`s so QML stops calling `JSON.parse()` on updates and gets real `qmllint` type checking.
3. **[x] PipeWire capture + VA-API for `split-remote`** (`gst-launch-1.0 pipewiresrc` + `vah264enc`, automatic `x11grab` fallback)
   - Replace `ffmpeg x11grab` MJPEG preview with `gamescope`'s native PipeWire video node and hardware encoding where available.
4. **Sequential launching and UX polish**
   - [x] Wait for slot 1 window readiness (`gspid`, up to 10s default for 2+ gamescope players; override with `wait_for_window_sec` or `sequential_launch: false`).
   - [x] Add `split-backup` (`tar.zst` export/list/import via `zstd 0.14.5` with `window_log_max(27)` and symlink/size caps).
   - Optional i18n (English + Turkish via Qt Linguist `.ts`).
   - [x] Fullscreen gamepad UI mode (`split-gui-rs --gamepad`, 1280x800 + auto `padNav`); optional `systemd-sysext` remains backlog.
   - Test and document Hyprland and `niri` backends with screenshots.

## Next chat starter prompt

Read `AGENTS.md` and `docs/ROADMAP.md` (bundled in `splitgames-handoff.txt`) and implement **P0 (v3.0.1)** step by step:
1. Verify current repo state (`git status`, `git log -n 5 --oneline`).
2. Add the app icon under `assets/icons/`, update `ci.yml` (`shellcheck` + `split-gui` build/smoke), update GitHub topics, add `dependabot.yml` / issue templates / `CONTRIBUTING.md`, clean up `qmllint` noise in `split-update`, and add `STATUS=` + `SO_LOCK_FILTER` logging to `split-lan-relay`.
3. Give copy-pasteable commands step by step and verify each change before committing.
