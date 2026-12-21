# SplitGames Architectural Blueprint Status (2026-12-21)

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
| 4 | `split-net::pasta_sync` | `parse_bwrap_info_pid`, `build_pasta_attach_args` (`--no-pidns`, `--dns-forward 169.254.1.1`), UDP source-port conflict warning | `5270ea4` |
| 4 | `crates/split-net-shim` | `NetworkMode`, 16-byte big-endian `RelayFrame`, `0o600` `UserspaceRelayBroker` with per-slot write serialization | `8074d90` |
| 5 | `split-core::remote` | `BGRx` default PipeWire capture format filter against caps injection (`gamescope#2489`) | `8074d90` |
| 5 | `crates/split-rtc` | GStreamer 1.28 `webrtcsink` pipeline (`keepalive-time=1000`, `BGRx`, VA-API/x264), one-time CSPRNG `SessionToken`, `PairingState` (TTL + 3-strike lockout), `RemoteInputMsg` schema | `0c7c4a3` |

## Remaining Optional Follow-Ups
- Optional: embed `str0m 0.25+` signaling server inside `split-rtc` if a GStreamer-free WebRTC path is desired.
- Optional: capture and add live Hyprland and `niri` screenshots to `docs/screenshots/` and `README.md`.
