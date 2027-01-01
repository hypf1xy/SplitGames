# SplitGames Architectural Blueprint Status (2026-12-31)

All 5 phases of `splitgames_roadmap_and_ai_blueprint.md` now have verified, tested Rust
implementations in the workspace (zero new external crate dependencies added).

| Phase | Module / Crate | Key Details | Commit |
| --- | --- | --- | --- |
| 1 | `split-core::save_guard` | Verified snapshots (`manifest.json` + `files/`), SHA-256 diff, symlink/size caps, backup-first commit & rollback | `64d4ee5` |
| 1 | `split-core::mangohud` + `wrap.rs` | `MANGOHUD_CONFIGFILE` writer, blocks `read_cfg` double-HUD (`#1566`/`#1816`), unsets `MANGOHUD_CONFIG`, exposes path via `PRESSURE_VESSEL_FILESYSTEMS_RO` & `bwrap --ro-bind` | `e5edccd`, `6aace73` |
| 1 | `split-core::pipewire_cfg` | Narrow `stream.rules` (`Video/Source` + `~gamescope.*`), `PIPEWIRE_PROPS` helper, `RECOMMENDED_CAPTURE_FORMAT = "BGRx"` (`gamescope#2489`) | `cfbfff1` |
| 1 | `split-core::input_filter` | Filters keyboard `System Control`/`Consumer Control`, composite keyboards, DualSense `uhid` `Motion Sensor`/`Touchpad`, pointers, flight sticks | `0fc4a08` |
| 1 | `split-core::sandbox` | Pure `bwrap` builder (`bubblewrap 0.13.1` path hardening, fresh `/tmp`, socket masking, `/dev/uinput` & `hidraw` masking, opt-in `--unshare-ipc`, `steam_master_ipc_name_override`, `GAMESCOPE_LIMITER_FILE`) | `0fc4a08` |
| 1 | `split-core::stagger` | Deterministic `LaunchQueue` state machine with injectable `Instant` and `AbortOnFailure`/`ContinueOnFailure` | `0fc4a08` |
| 2 | `split-core::paths` | `normalize_mount_path` & `canonical_equivalent_path` (`/var/home` <-> `/home`, `/var/mnt` <-> `/mnt`, no symlink following) | `5270ea4` |
| 2 | `split-core::tile` | `validate_session_token`, `build_kwin_js_with_session` (empty `app_id` PID tracking + signal listener cleanup) | `5270ea4` |
| 2 | `crates/split-padfwd` | Hardware-abstracted virtual Xbox 360 proxy, `RumbleScheduler` (`replay.length` fix for `steam-for-linux#13997`), `ExitChordDetector` (`Start+Select` 2s), `OverlayGate` (`HOME+L3` selective pause + stuck-key reset) | `8074d90` |
| 2 | `split-core::virtual_pad` + `split-padfwd::RumbleScheduler` | `FF_RUMBLE` `replay.length` scheduler wired into `run_virtual_x360_bridge` (verified live on 8BitDo Ultimate 2C Wireless Controller) | `9b85c9e` |
| 3 | `crates/split-scan` + CLI + GUI | `goblin 0.10` PE/ELF import inspection, engine/SDK detection, `ManifestValidator`, `splitgames scan <dir>`, `SplitApp::scanGameDir` | `0c7c4a3` |
| 3 | `crates/split-gui/qml/EditorPage.qml` | **"Scan Folder"** button wired to `SplitApp.scanGameDir(...)` (verified in installed `split-gui-rs`) | `9b85c9e` |
| 4 | `split-net::pasta_sync` | `parse_bwrap_info_pid`, `build_pasta_attach_args` (`--dns-forward 169.254.1.1`; rejects `--no-pidns` with `--netns`/PID per `passt(1)` in `v3.4.3`), UDP source-port conflict warning | `5270ea4` |
| 4 | `crates/split-net-shim` | `NetworkMode`, 16-byte big-endian `RelayFrame`, `0o600` `UserspaceRelayBroker` with per-slot write serialization | `8074d90` |
| 5 | `split-core::remote` | `BGRx` default PipeWire capture format filter against caps injection (`gamescope#2489`) | `8074d90` |
| 5 | `crates/split-rtc` | GStreamer 1.28 `webrtcsink` pipeline (`keepalive-time=1000`, `BGRx`, VA-API/x264), one-time CSPRNG `SessionToken`, `PairingState` (TTL + 3-strike lockout), `RemoteInputMsg` schema | `0c7c4a3` |

## Post-Blueprint Releases (`v3.3.2` – `v3.4.8`)

| Version | Highlights | Commit(s) |
| --- | --- | --- |
| `v3.3.2` | Desktop icon renamed to `splitgames` (avoids Breeze split fallback), borderless SVG icon in `README.md`, Obsidian Peach UI/theme polish & release updates | `82da1b8`, `ee4adb7`, `ca8c66a`, `f2bad0e` |
| `v3.4.0` | Layered game fix recognition, pre-flight checks, and `FixesPage.qml` tab (26 QML files total) | `55c8f8a` |
| `v3.4.1` | Pinned BO2 Plutonium `net_port` per slot (`4981`–`4984`) | `c435f35` |
| `v3.4.2` | Added `scripts/bo2-join` and `scripts/split-update`; synced docs and `PKGBUILD` to `v3.4.2` | `bc26fce` |
| `v3.4.3` | Workspace P0/P1/P2 audit fixes (`pasta_sync`, `add`/`upgrade` SHA-256 & no-symlink walks, in-process `.tar.zst` + hardened `tar`/`7z` precheck, `handler.rs`, INI guards, `broker.rs` `Arc::ptr_eq` + sticky guard + `FrameReader` `WouldBlock` test, `virtual_pad.rs`, `save_guard.rs`, `wrap.rs`, `register.rs` XDG Exec quoting, `runner.rs` `ActiveGuard` + 64 KiB cap, `LibraryPage.qml` meta refresh), crisp pixel-aligned `16`–`256px` icons + multi-size `tray.rs`, pinned `build-appimage.sh` SHA-256s + `usr/lib/splitgames` ELF audit, `release.yml` test gate; GitHub CI & Release green | `40b3961`, `4a6123b`, `8cc116c` |
| `v3.4.4` | Phases 1–5 security & CI hardening: `split-net` shutdown/rollback fix, `split-core` untrusted-input/archive/save/atomic-write/cmd-cap/bwrap/overlayfs/teardown hardening (`serde-saphyr 3.1.0`), `split-gui` IPC `SO_PEERCRED`/runtime dir/symlink/env hardening, `split-net-shim` `broker.rs`, CI `--locked` builds + `split-gui` tests + `scripts/split-update` ShellCheck + release tag check + `TOOLS_DIR` `0700`, `README.md`/`SECURITY.md` `bridge-nf-call-iptables` warning | `d68c3ca`, `3a46dc6`, `3c2b1fa`, `67be923`, `85e2e28`, `d3864e2` |
| `v3.4.5` | Full-workspace audit fixes: `split-core` (`stop` flock & mount cleanup, `run`/`prefix`/`wrap`/`tile`/`chord`/`add`/`register`/`remote`/`status`/`archive`/`deps`/`emu_cfg`/`handler`/`modpack`/`recipe`/`remove`/`steam_shortcut`/`upgrade` hardening & bugfixes), `split-gui`/`split-tui` state/pad/fix-backup sync & hardening, `split-net` (`split-netexec`/`split-lan-relay`/`split-net-setup` hardening), `split-net-shim`, `split-rtc`, `split-scan`, `split-backdrop`, and `scripts/build-appimage.sh` | `456353a`, `73d7c79` |
| `v3.4.6` | GUI UX & VRAM polish: Normal window mode by default (`--gamepad` / Big Picture toggle & window close button in top bar), strict `padNav` setting enforcement + Steam Deck left-stick/trigger/shoulder/2D-grid navigation, in-app `Ctrl+K` fallback + `kbuildsycoca6` sync for emergency shortcut, bounded texture `sourceSize` + SVG watermark replacing per-card `Canvas` FBOs | `a79c8a6` |
| `v3.4.7` | Fix native `LD_PRELOAD` wrapper (`env -- LD_PRELOAD=...` for AppImage/Minecraft Horizon), fix Qt Quick `Shortcut` dispatch in frameless Wayland `Window` via `appFocusScope` + `Qt.ApplicationShortcut`, and add customizable in-app keyboard & gamepad bindings in Settings (`gui-prefs.json`) with live footer/hint strip updates | `7734304`, `ee1a668` |
| `v3.4.8` | Native unshare/pivot_root sandbox backend (`crates/split-core/src/ns/`) with caller `cwd` inheritance for Proton/Wine, opt-in Landlock scopes (`SPLIT_LANDLOCK`), runtime-dir/D-Bus preservation when `isolate_dbus=false`, `split-run` scope helper + doctor/session/virtual_pad/sandbox updates, gamescope `-b` + KWin `tile.rs` `fullScreenChanged`/`maximizedChanged` snapping, `split-lan-relay` `RuntimeDirectory` + `split-netexec` / `split-net-shim` / `split-padfwd` / `split-rtc` updates, `split-add --help` exit code `0`, and `cargo-audit` CI workflow update | *this release* |

| `v3.5.0` | P3-05 performance core + GUI Recipe Builder (`PerformanceBuilder.qml`, `loadPerformanceJson`/`savePerformanceJson`), P3-06 packaging parity, `ksni 0.4.0` / `zbus 6.11.1` migration; docs sync to `898ae5a` | `dd6a025`, `898ae5a`, `6847c59`, `b4c0659` |

## Remaining Optional Follow-Ups
- Optional: embed `str0m 0.25+` signaling server inside `split-rtc` if a GStreamer-free WebRTC path is desired.
- Optional: capture and add live Hyprland and `niri` screenshots to `docs/screenshots/` and `README.md`.
