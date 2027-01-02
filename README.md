<div align="center">
  <img src="assets/icons/split-gui.svg" alt="SplitGames logo" width="84" height="84">

# SplitGames

Run 1–4 player local split-screen co-op on one Linux PC from a single game install.

[![CI](https://github.com/hypf1xy/SplitGames/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/hypf1xy/SplitGames/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/hypf1xy/SplitGames)](https://github.com/hypf1xy/SplitGames/releases)
[![License: GPL-3.0-or-later](https://img.shields.io/badge/License-GPL--3.0--or--later-blue.svg)](LICENSE)
![Platform](https://img.shields.io/badge/Platform-Linux%20%7C%20KWin%20%C2%B7%20Hyprland%20%C2%B7%20niri-informational)

[Install](#install) · [Quick start](#quick-start) · [Screenshots](#in-game-screenshots) · [How it works](#how-it-works) · [CLI reference](#cli-reference) · [Virtual LAN](#optional-virtual-lan-netns) · [Troubleshooting](#troubleshooting) · [Credits](#credits)

</div>

> [!NOTE]
> SplitGames ships launcher code, Qt/QML UI sources, and system configuration templates. It includes no games, save files, artwork, or emulator binaries. Use your own legally obtained games.
>
> This project is built entirely with AI coding assistants and tested on real hardware; see [How this project is built](#how-this-project-is-built). The older Python/PySide6 release (v2.0.1) stays on the [legacy-python](https://github.com/hypf1xy/SplitGames/tree/legacy-python) branch.

<p align="center">
  <img src="docs/split-gui.png" alt="SplitGames Rust and CXX-Qt launcher showing the game library, screen layout preview, and launch controls" width="820">
</p>

## In-game screenshots

Two-player horizontal split-screen sessions captured on KDE Plasma 6 Wayland (1920x1080).

<p align="center">
  <img src="docs/screenshots/bo2.jpg" alt="Call of Duty: Black Ops II running in 2-player top and bottom split-screen" width="820"><br>
  <sub>Call of Duty: Black Ops II (2 players, horizontal split, Plutonium LAN)</sub>
</p>

| Dead Island 2 | Minecraft |
| :---: | :---: |
| <img src="docs/screenshots/di2.jpg" alt="Dead Island 2 running in 2-player horizontal split-screen with virtual LAN" width="400"> | <img src="docs/screenshots/mc.jpg" alt="Minecraft running in 2-player horizontal split-screen" width="400"> |
| 2 players, horizontal split (virtual LAN / EOS) | 2 players, horizontal split (native Linux) |

## Install

Pick the option that fits your system. Every option still needs the runtime tools listed below (`gamescope`, `bubblewrap`, `fuse-overlayfs`, and `umu-launcher` or `lutris` for Windows games).

### 1. AppImage (easiest)

Releases from `v3.2.1` onward include `SplitGames-<tag>-x86_64.AppImage`, `splitgames-<tag>-linux-x86_64.tar.gz`, and `SHA256SUMS` on the [Releases](https://github.com/hypf1xy/SplitGames/releases) page. Check the hash before running:

```bash
sha256sum -c SHA256SUMS
chmod +x SplitGames-<tag>-x86_64.AppImage
```

The AppImage is built on Ubuntu 26.04 (glibc 2.43) with Qt 6 (`QtQuick.Controls.Basic`, without Kirigami) and a static runtime, so it does not require `libfuse2`. It requires glibc ≥ 2.43: Fedora 44+, SteamOS 3.9+, Ubuntu 26.04+, Debian Testing (forky), and current Arch/CachyOS. It does **not** run on Ubuntu 24.04 (glibc 2.39), Debian 13 stable (glibc 2.41), Fedora ≤ 43, or SteamOS 3.8 (glibc 2.41) — build from source on those instead.

```bash
./SplitGames-<tag>-x86_64.AppImage            # Normal window mode (default; F11 or header button toggles Big Picture)
./SplitGames-<tag>-x86_64.AppImage --gamepad  # Big Picture fullscreen + gamepad navigation
./SplitGames-<tag>-x86_64.AppImage --tui      # Terminal UI
./SplitGames-<tag>-x86_64.AppImage --cli split-run <slug>
./SplitGames-<tag>-x86_64.AppImage --extract-net ./splitgames-net
```

Root helpers cannot run from a user-mounted AppImage. `--extract-net` copies all four helpers (`split-netexec`, `split-lan-relay`, `split-net-setup`, `split-net-diag`) plus the `system/` tree into a local directory so you can review and install them with `sudo`. See [Optional: virtual LAN (netns)](#optional-virtual-lan-netns).

### 2. Prebuilt tarball and `install.sh`

Extract `splitgames-<tag>-linux-x86_64.tar.gz` and run `install.sh` from inside it (or from a cloned repo). It installs user binaries to `~/.local/bin`, creates the 23 multicall symlinks listed in `install.sh`, and installs icons and `.desktop` files. Pass `--with-net` to install `/usr/local/sbin/split-netexec`, `/usr/local/sbin/split-lan-relay`, `/usr/local/sbin/split-net-setup`, and `/usr/local/sbin/split-net-diag` via `sudo` (systemd units in `system/` are installed and enabled separately; `--with-net` prints a restart hint if `split-lan-relay.service` is active). Pass `--build` to force a local release build.

```bash
tar -xzf splitgames-<tag>-linux-x86_64.tar.gz
cd splitgames-<tag>-linux-x86_64
./install.sh
./install.sh --with-net
```

### 3. Arch and CachyOS (`PKGBUILD`)

`packaging/aur/PKGBUILD` builds a system package that puts root helpers and setup scripts under `/usr/lib/splitgames/` and leaves `/usr/local` untouched.

```bash
git clone https://github.com/hypf1xy/SplitGames.git
cd SplitGames/packaging/aur
makepkg -si
```

### 4. Build from source

Tested on CachyOS (Arch-based) with KDE Plasma 6.8.4 Wayland and Qt 6.12.1.

```bash
sudo pacman -S gamescope bubblewrap fuse-overlayfs umu-launcher lutris iproute2 iptables \
  rust qt6-base qt6-declarative qt6-svg qt6-tools pkgconf libxkbcommon wayland cmake gcc make ninja
```

You can use `rust` or `rustup` (`rustup default stable`, plus `clippy` for `scripts/split-update`, a development-only check script — not an installed multicall command; game refreshes use `split-upgrade`). The Qt 6 packages and the C++ toolchain (`cmake`, `gcc`, `make`/`ninja`) are only needed for `split-gui` (CXX-Qt). Install `kdialog` or `zenity` if you want native Plasma or GTK file dialogs. For optional PipeWire capture and VA-API encoding in `split-remote`, install `gst-plugins-good`, `gst-plugin-pipewire`, and `gst-plugin-va` (or `ffmpeg` for `x11grab` fallback).

```bash
git clone https://github.com/hypf1xy/SplitGames.git
cd SplitGames

cargo build --release -p split-cli -p split-backdrop -p split-tui -p split-net
cargo build --release -p split-gui

mkdir -p ~/.local/bin ~/.local/share/applications
install -m 755 target/release/splitgames     ~/.local/bin/splitgames
install -m 755 target/release/split-gui      ~/.local/bin/split-gui-rs
install -m 755 target/release/split-backdrop ~/.local/bin/split-backdrop
install -m 755 target/release/split-tui      ~/.local/bin/split-tui

for name in split-add split-audio split-backup split-chord split-deps split-doctor \
            split-emu-cfg split-handler split-handler.py split-modpack split-pad \
            split-recipe split-register split-remote split-remove split-run split-scan \
            split-steam-shortcut split-stop split-stream split-tile split-upgrade \
            split-wrap; do
  ln -sf ~/.local/bin/splitgames ~/.local/bin/"$name"
done

install -m 644 desktop/split-gui.desktop desktop/split-stop.desktop ~/.local/share/applications/
mkdir -p ~/.local/share/icons/hicolor/scalable/apps
install -m 644 assets/icons/split-gui.svg ~/.local/share/icons/hicolor/scalable/apps/splitgames.svg 2>/dev/null || true
update-desktop-database ~/.local/share/applications

# Optional root helpers (split-netexec, split-lan-relay, split-net-setup,
# split-net-diag) are not installed by the snippet above; use the
# repo's install.sh instead:
#   ./install.sh --with-net   # installs the 4 helpers via sudo
```

Make sure `~/.local/bin` is in `PATH`. If you install manually instead of running `install.sh`, add the desktop icons too:

```bash
install -Dm644 assets/icons/split-gui.svg ~/.local/share/icons/hicolor/scalable/apps/splitgames.svg
for sz in 16 22 24 32 48 64 128 256; do
  install -Dm644 "assets/icons/split-gui-${sz}.png" ~/.local/share/icons/hicolor/${sz}x${sz}/apps/splitgames.png
done
gtk-update-icon-cache -f -t ~/.local/share/icons/hicolor 2>/dev/null || true
kbuildsycoca6 --noincremental 2>/dev/null || true
```

## Quick start

Desktop launcher:

```bash
split-gui-rs            # normal desktop window
split-gui-rs --gamepad  # 1280x800 fullscreen controller mode
```

Command line:

```bash
split-wrap --list              # check detected controllers
splitgames scan <game-dir>     # inspect a game folder (engine, arch, SDK hints)
split-add <lutris-slug|file>   # configure a Windows or native Linux game
split-run <slug> --players 2   # start 2-player split-screen
split-tile swap                # swap active window positions
split-stop <slug>              # stop and unmount cleanly
```

Terminal UI (useful over SSH):

```bash
split-tui
```

If you are using the AppImage, prefix CLI calls with `./SplitGames-<tag>-x86_64.AppImage --cli` (for example `--cli split-run <slug>`).

## How it works

Each player runs inside a separate sandbox that mounts the same game directory through `fuse-overlayfs`. Saves, profiles, and input devices stay separate per slot, and a reaper process cleans up mounts and audio sinks when the session ends.

```mermaid
flowchart LR
    UI["split-gui-rs / split-tui / CLI"] --> RUN["split-run"]
    RUN --> OVL["fuse-overlayfs<br/>(shared install + per-slot saves)"]
    RUN --> WRAP["split-wrap<br/>(gamescope + bubblewrap)"]
    WRAP --> P1["Player 1<br/>own pad · home · profile"]
    WRAP --> P2["Players 2–4<br/>own pad · home · profile"]
    RUN --> TILE["split-tile<br/>(KWin 6 · Hyprland · niri)"]
    WRAP -. optional .-> NET["br-split + split-lan-relay<br/>(10.200.1.1..4/24)"]
```

| Layer | Component | Role |
| :--- | :--- | :--- |
| Game files | `fuse-overlayfs` | Shares one install across slots with separate upper dirs for saves and config |
| Isolation | `bubblewrap` | Exposes only the assigned `event*`, `js*`, and `hidraw*` devices and profile folder to each slot |
| Windows and Proton | `gamescope` + `umu-launcher` | Runs per-slot prefixes (`--reflink=auto`) at exact split dimensions |
| Tiling | `split-tile` | Detects KDE KWin 6, Hyprland, or niri to tile and swap game windows |
| Backdrop | `split-backdrop` | Wayland `zwlr_layer_shell_v1` black layer with optional divider bars |
| Audio | `split-audio` | Optional per-player PipeWire/PulseAudio sinks (`null`, `left`, `right`, or a hardware sink) |
| Virtual LAN | Linux `netns` + `split-lan-relay` | Optional `10.200.1.1..4/24` bridge and raw UDP relay for Goldberg and EOS |
| Interface | `split-gui-rs` and `split-tui` | CXX-Qt 0.10 + QML launcher (`QtQuick.Controls.Basic`, English/Turkish, normal window mode by default; `F11` or header button toggles Big Picture) and a `ratatui` terminal launcher |

## Workspace layout

The Cargo workspace contains 18 crates. The first 6 ship the installed binaries and core library; the other 12 are newer modules wired into `split-core`, `split-cli`, and `split-gui` or prepared for upcoming work.

| Crate | Output | Role |
| :--- | :--- | :--- |
| `crates/split-core` | library | Pure Rust core with no Qt dependency (config, layouts, handlers, archives, Lutris/Steam shortcuts, overlay, audio, backups, virtual pads, `save_guard`, `mangohud`, `pipewire_cfg`, `input_filter`, `sandbox`, `stagger`) |
| `crates/split-cli` | `splitgames` | Multicall binary invoked via symlinks such as `split-run`, `split-wrap`, `split-tile`, `split-add`, and `split-scan` |
| `crates/split-gui` | `split-gui-rs` | CXX-Qt 0.10 + QML launcher with English/Turkish text, five themes, built-in or custom wallpaper, setting tooltips, `kdialog`/`zenity` file dialogs, `QAbstractListModel` diff updates, `ksni` tray icon, and Wayland `desktopFileName=split-gui` |
| `crates/split-backdrop` | `split-backdrop` | Wayland layer-shell backdrop helper (`smithay-client-toolkit 0.21`) |
| `crates/split-tui` | `split-tui` | Terminal UI for SSH and headless use (`ratatui 0.30` + `crossterm`) |
| `crates/split-net` | `split-netexec`, `split-lan-relay`, lib | Root network namespace launcher, cBPF raw UDP bridge, and `pasta_sync` helpers |
| `crates/split-scan` | library | Static game folder scanner (`goblin 0.10` PE/ELF import inspection, engine and SDK detection, `ManifestValidator`), exposed via `splitgames scan` and the GUI **Scan Folder** button |
| `crates/split-padfwd` | library | Hardware-abstracted virtual Xbox 360 proxy, `RumbleScheduler` (used by `split-core::virtual_pad`), `ExitChordDetector`, and selective `OverlayGate` |
| `crates/split-net-shim` | library | `NetworkMode` enum, 16-byte big-endian `RelayFrame` protocol, and `UserspaceRelayBroker` Unix-socket relay |
| `crates/split-rtc` | library | GStreamer 1.28+ `webrtcsink` pipeline builder, one-time `SessionToken`, PIN `PairingState`, and `RemoteInputMsg` schema |

The `system/` directory holds the Bash scripts (`split-net-setup`, `split-net-diag`), systemd unit files, `hardening.conf`, and an example sudoers rule. See [docs/BLUEPRINT_STATUS.md](docs/BLUEPRINT_STATUS.md) for the module-by-module status.

## Desktop app and shortcuts

The library view shows a cover grid (Lutris art with local Steam `librarycache` fallback), search, live layout preview, click-to-swap pad slots, and per-launch overrides for D-Bus, Wayland, `/dev`, WM backend, monitor, and debug output.

Game settings cover seven tabs: display and performance, runner and emulator, isolation and paths, KBM input, per-slot identity and DLC flags (EOS, Galaxy, Goldberg), environment variables, and raw JSON. Click **Scan Folder** next to **Reload** to detect the executable, architecture, and SDK hints from a game directory and fill the form without saving automatically.

Add and remove wraps `split-add`, multi-game `split-upgrade`, AppImage and Goldberg updates, backup pruning, portable JSON/ZIP recipes, overlay BepInEx plugin management, Steam Non-Steam shortcuts, Remote Play export, and SHA256-checked dependency downloads.

Controllers and profiles handle persistent pad ordering (`Up`, `Down`, `Swap`, `Reset`), Press to Identify, Press to Assign P1–P4, and per-profile SteamID64 editing.

The launcher opens in normal window mode by default (`F11`, the header Big Picture button, or `--gamepad` / `--fullscreen` toggles fullscreen gamepad mode). System and maintenance shows service state, RAM and component status, `split-lan-relay` counters, panel restore, KWin script unload, audio sink cleanup, and health checks. Global settings switch between English and Turkish without a restart and cover five themes (`obsidian`, `slate`, `moss`, `paper`, `system`, mapping legacy `midnight`, `graphite`, and `emerald` values automatically). They also include the built-in Obsidian Peach wallpaper or a custom PNG, JPG, or WebP image, hover and `?` tooltips, a Modern 2026 defaults preset (`gamescope`, `fit`, 60 FPS, `black_backdrop`, `hide_panels`, `cpu_affinity=auto`, `PROTON_USE_NTSYNC=1`, `WOW64=auto`, `grab_cursor=off`), the emergency stop shortcut (`split-stop.desktop`), and global environment variables.

| Input | Action |
| :--- | :--- |
| `Ctrl+L` | Launch selected game |
| `Ctrl+K` | Stop selected game |
| `Ctrl+T` | Swap active split-screen positions |
| `Ctrl+R` | Refresh library, monitors, and controllers |
| Hold Start + Select (2s default) | Exit the running session (`split-chord`) |
| Gamepad UI nav (optional) | D-pad left/right picks game, up/down changes player count, `X` toggles layout, `Y` swaps pads, `A` launches (pauses automatically in game) |

## Screen layouts

Example window sizes on a 1920x1080 display:

| Mode | Window geometry |
| :--- | :--- |
| 1P | Fullscreen (1920x1080) |
| 2P (dual monitor) | One monitor per player (`--split` forces a single monitor) |
| 2P (`--vertical`, default) | Side by side, 960x1080 left and 960x1080 right |
| 2P (`--horizontal`) | Top and bottom, 1920x540 each |
| 3P (`auto`) | P1 bottom-left (960x540), P2 bottom-right (960x540), P3 top wide (1920x540) |
| 3P (`3x1` / `1x3`) | Three equal columns or rows |
| 4P | 2x2 grid, 960x540 each |

Optional settings include `divider_px` and `border_color` (`#RRGGBB`) via `split-backdrop`, `player_monitors` mapping, `--monitor IDX`, and `hide_panels` for KDE panel auto-hide during play.

## CLI reference

Common commands:

| Command | Action |
| :--- | :--- |
| `splitgames scan <game-dir> [--max-depth N]` | Detect engine, executable, arch, and SDKs as JSON |
| `split-run <slug> --players 3 --horizontal` | Override player count and layout for one launch |
| `split-run <slug> --swap-pads` or `--pads 1,0` | Swap or pick controller indices for one launch |
| `split-run <slug> --netns` / `--no-netns` | Enable or disable virtual LAN isolation |
| `split-run <slug> --wm kwin\|hyprland\|niri` | Force a tiling backend |
| `split-wrap --swap-order` / `--reset-order` | Change or reset persistent controller order |
| `split-tile swap` / `--restore-panels` | Swap active windows or restore hidden KDE panels |
| `split-pad --virtual-x360 --match "DualSense"` | Run a virtual Xbox 360 pad bridge with rumble |
| `split-backup export out.tar.zst` | Export configs, handlers, and pad order |
| `split-remove <slug> --keep-saves` | Remove game config and prefix while keeping overlay saves |
| `split-upgrade <slug>` or `--all` | Refresh configs, overlays, and shortcuts |

<details>
<summary>All commands</summary>

Launcher and management:
- `split-gui-rs [--smoke] [--gamepad|--fullscreen|--windowed]`: desktop launcher (`F11` toggles Big Picture).
- `split-tui [--smoke]`: `ratatui` terminal launcher.
- `splitgames scan <game-dir> [--max-depth N]` (also symlinked as `split-scan` in manual installs): scan a game directory and emit a draft manifest plus validation warnings as JSON.
- `split-add <lutris-slug|file> [flags]`: configure a Lutris entry or direct file (`.exe`, `.AppImage`, `.sh`, `.yml`).
- `split-run <slug> [flags]`: launch isolated player slots and start the session reaper.
- `split-stop [slug]`: stop one or all sessions, restore panels and audio, and unmount overlays.
- `split-tile [flags] | swap | --unload | --restore-panels`: tile or swap windows on KWin 6, Hyprland, or niri.
- `split-wrap --list | --swap-order | --set-order 1,0 | --reset-order`: manage persistent pad order and wrap player slots.
- `split-register <slug> [--no-desktop]`: create or refresh Lutris and desktop shortcuts.
- `split-remove <slug> [--delete-saves [--yes]] [--keep-saves] | --list`: remove a game entry and prefix (keeps saves by default).
- `split-upgrade [slug | --all] [--force] [--net] [--goldberg <dir|archive>] [--appimage <file>] [--prune-backups [N]] [--no-context]`: refresh overlays, prefixes, AppImage installs, Goldberg files, and backups.

Audio, input, overlays, and integrations:
- `split-audio --list | --create <slug> <slot> [null|left|right|<sink>] [master] | --cleanup [slug]`: manage per-player PipeWire/PulseAudio sinks.
- `split-backdrop`: Wayland layer-shell black backdrop and divider bars.
- `split-backup export|list|import <archive.tar.zst> [--dry-run|--force]`: export and restore configs, pad order, handlers, `configs.user.ini`, and `ui.json`.
- `split-chord`: non-grabbing Start+Select exit chord listener.
- `split-pad --list | --whitelist-preview <dev...> | --virtual-x360 [--event <dev>|--match <substr>] [--name <label>] [--ready-file <path>] [--no-grab]`: virtual Xbox 360 bridge with `FF_RUMBLE` scheduling and `/dev/input` whitelist helper.
- `split-handler` (also symlinked as `split-handler.py`): declarative INI/text/XML overlay patcher (UTF-8 and UTF-16) with Zip-Slip and DTD/ENTITY rejection.
- `split-emu-cfg`: read and edit per-slot EOS, Galaxy, and Goldberg settings with automatic backups.
- `split-deps`: check dependencies and install SHA256-verified HTTPS archives.
- `split-modpack`: manage overlay-only BepInEx plugins without editing original game files.
- `split-recipe`: import and export portable JSON/ZIP recipes (strips hooks by default on import).
- `split-steam-shortcut`: write Non-Steam entries to Steam binary `shortcuts.vdf`.
- `split-stream` and `split-remote`: audio/Sunshine/Apollo preparation and loopback token-protected MJPEG preview (PipeWire or `x11grab`).

Root helpers (installed to `/usr/local/sbin/`):
- `split-netexec <1|2|3|4> <env_fp> <cmd...>`: enters `/run/netns/split-p<slot>`, drops privileges to `SUDO_USER`/`SUDO_UID`, reads `env_fp` safely, and executes or supervises the command with `pidfd_open`.
- `split-lan-relay`: systemd `Type=notify` raw UDP bridge for Goldberg (`47584–47599` over `10.200.1.X`) and EOS (`127.255.255.255` and `127.0.0.11..14` rewritten to `127.0.0.1` with source `127.0.0.1<src_slot>` and SDP `a=candidate:` rewriting). Send `SIGUSR1` to log counters.

</details>

## Tools and runtime options

Pre-flight checks (`split-run`): before creating prefixes or launching a game, `split-run` prints `[WARN] [doctor]` messages (without blocking the launch) if a config, handler, or hook references `10.200.1.1` while `netns` is `false`, if a Plutonium `info.json` has `revision < 5202` with `netns: false` (older builds generated random LAN GUIDs and caused `"You are already connected to the server."`), or if active player profiles share a SteamID, EOS `EpicId`, or EOS `ProductUserId`. For two or more gamescope players, `split-run` waits up to 10 seconds for each slot's `gspid` file before launching the next slot (`wait_for_window_sec`, 0 to 60, or `"sequential_launch": false`).

UTF-16 and UTF-8 patching (`split-handler`): reads and writes UTF-8, UTF-8 BOM, UTF-16LE/BE BOM, and BOM-less UTF-16LE/BE INI and text files in pure Rust while keeping original encoding and line endings (`\r\n` or `\n`). Set `"encoding"` in a handler patch (for example `"utf-16le-bom"`) so games like Black Ops II do not need a Python pre-hook for resolution edits.

Backups (`split-backup`): exports game configs, `pad_order.json`, handler JSONs, profile `configs.user.ini` files, and `ui.json` into a single `.tar.zst` archive with mode `0600`. Imports reject symlinks and traversal paths, cap the zstd window at 128 MiB, limit individual files to 16 MiB, and limit total extracted size to 128 MiB.

```bash
split-backup export splitgames-backup.tar.zst
split-backup list splitgames-backup.tar.zst
split-backup import splitgames-backup.tar.zst --dry-run
split-backup import splitgames-backup.tar.zst --force
```

Virtual Xbox 360 and input whitelist (`split-pad`): creates a persistent virtual Xbox 360 controller through `/dev/uinput` so physical pads can sleep or reconnect without losing the slot. It forwards `FF_RUMBLE` using `split_padfwd::RumbleScheduler` so effects stop automatically when `replay.length` expires (tested on an 8BitDo Ultimate 2C Wireless Controller). Set `"input_whitelist": true` in a game config (or `SPLIT_INPUT_WHITELIST=1`) so `split-wrap` mounts `--tmpfs /dev/input` and binds only that slot's `event*` and `js*` nodes instead of masking other pads with `/dev/null`. Other players' `/dev/hidraw*` nodes stay masked.

MangoHud config file: `split-wrap` writes a per-slot `mangoapp.conf`, sets `MANGOHUD_CONFIGFILE`, unsets `MANGOHUD_CONFIG` (avoiding MangoHud 0.8.x duplicate HUD bugs and `read_cfg` overrides), and exposes the file via `PRESSURE_VESSEL_FILESYSTEMS_RO` and `bwrap --ro-bind` when isolation is enabled.

PipeWire capture (`split-remote`): on Wayland, `split-remote --mjpeg-preview` uses `gst-launch-1.0 pipewiresrc` with `jpegenc` when `pipewiresrc`, `multipartmux`, and `jpegenc` are available and a matching PipeWire node is active (default `target-object=gamescope`), falling back to `ffmpeg x11grab` otherwise. Capture defaults to `BGRx` to avoid zero-byte green NV12 frames on NVIDIA proprietary drivers (`gamescope#2489`). Override with `SPLIT_REMOTE_SOURCE=pipewire|x11`, `SPLIT_REMOTE_TARGET=<node>`, and `SPLIT_REMOTE_PW_FORMAT=<fmt>`. `split-remote --check` reports `pipewire_capture` and `vaapi_enc` (`vah264enc` with `/dev/dri/renderD128`).

## Optional: virtual LAN (netns)

Some LAN co-op games expect each player to have a distinct IP address (`10.200.1.1..4/24`) and rely on loopback or broadcast UDP traffic (`47584–47599` and `127.255.255.255`).

> [!WARNING]
> Review everything under `system/` and `crates/split-net/` before installing as root. The GUI never runs `sudo`.

<details>
<summary>Setup steps</summary>

If you are upgrading from the Python release, back up the old helpers first so you can roll back:

```bash
sudo cp -a /usr/local/sbin/split-netexec /usr/local/sbin/split-netexec.py.bak
sudo cp -a /usr/local/sbin/split-lan-relay /usr/local/sbin/split-lan-relay.py.bak
```

> **Warning (Docker / bridge firewall):** `split-net-setup` sets `net.bridge.bridge-nf-call-iptables=0` globally on the host while active (and attempts to restore the previous value on teardown). This disables host bridge netfiltering and can affect Docker rules such as `--icc=false` and `--userland-proxy=false`.

Install the Bash scripts, Rust root helpers, systemd units, and hardening drop-in:

```bash
sudo install -m 755 -o root -g root system/sbin/split-net-setup system/sbin/split-net-diag /usr/local/sbin/
sudo install -m 755 -o root -g root target/release/split-netexec target/release/split-lan-relay /usr/local/sbin/
sudo install -m 644 system/etc/systemd/system/*.service /etc/systemd/system/
sudo mkdir -p /etc/systemd/system/split-lan-relay.service.d
sudo install -m 644 system/etc/systemd/system/split-lan-relay.service.d/hardening.conf /etc/systemd/system/split-lan-relay.service.d/
sudo systemctl daemon-reload
sudo systemctl enable --now split-net.service split-lan-relay.service
```

Copy `system/etc/sudoers.d/split-net.example` to `/etc/sudoers.d/split-screen` (mode `0440`) and replace `<YOUR_USER>` with your username:

```text
<YOUR_USER> ALL=(root) NOPASSWD: /usr/local/sbin/split-netexec
<YOUR_USER> ALL=(root) NOPASSWD: /usr/local/sbin/split-net-diag
```

Check service status and counters:

```bash
systemctl status split-lan-relay.service
sudo systemctl kill -s SIGUSR1 split-lan-relay.service
journalctl -u split-lan-relay.service -n 10 --no-pager
```

`split-lan-relay` reports active slot count to systemd via `STATUS=active (N/4 slots)` and logs a warning if `SO_LOCK_FILTER` fails. In testing on CachyOS, the Rust binary runs at 1.4 MiB RSS (3 MiB peak), down from 15.8 MiB peak (7.7 MiB swap) for the Python version, with a `systemd-analyze security` exposure score of `4.0 OK`.

</details>

## Optional packages

Most KDE Plasma users playing with controllers do not need these.

| Package | When it helps | Caveat |
| :--- | :--- | :--- |
| `passt` (`pasta`) | Testing rootless network isolation without `sudo` | Bypasses `br-split` and `split-lan-relay`, and UDP source-port conflicts can break LAN/online lobbies |
| `sunshine` + `krfb` | Streaming a slot to another device | Opens streaming ports and adds video encoding load; keep on LAN only |
| BepInEx archive | Overlay mods for Unity co-op games | Match architecture (`x64`/`x86`) and runtime (Mono vs IL2CPP, Windows vs Linux) per game |
| `gamescope-kbm` (`--evdev`) | Using two or more physical keyboards and mice | Place at `~/.local/bin/gamescope-kbm`; not needed for controllers |
| `hyprctl` / `niri` | Running Hyprland or niri | Not needed on KDE |

## Data paths and checks

All data paths stay compatible with `legacy-python`:

- `~/.local/share/split-screen/games/`: game JSON configs and overlay directories
- `~/.local/share/split-screen/profiles/`: per-player `windata/`, `linuxdata/`, `steam/`, and `gamesaves/`
- `~/.local/share/split-screen/prefixes/`: per-player Proton prefixes
- `~/.local/share/split-screen/handlers/`: local recipes and handlers
- `~/.local/share/split-screen/pad_order.json`: saved controller order
- `~/.config/split-gui/ui.json`: global GUI defaults, theme, and window state
- `$XDG_RUNTIME_DIR/split-run/`: active session files, tiling script, and logs

Run the same checks as CI (or run `./scripts/check.sh`, passing `--no-gui` without Qt 6):

```bash
cargo clippy --locked -p split-core -p split-cli -p split-backdrop -p split-tui -p split-net -p split-scan -p split-net-shim -p split-padfwd -p split-rtc --all-targets -- -D warnings
cargo test --locked -p split-core --lib
cargo test --locked -p split-net -p split-scan -p split-net-shim -p split-padfwd -p split-rtc -p split-backdrop -p split-tui
cargo audit --deny unsound
```

CI runs on `ubuntu-26.04` with SHA-pinned actions and four jobs: `check-and-test` (the 9 non-GUI crates above), `shellcheck` on `system/sbin/`, `install.sh`, and `scripts/*.sh`, `gui` (`cargo clippy --locked -p split-gui --all-targets -- -D warnings`, Qt 6 build without Kirigami, `cargo test --locked -p split-gui`, `qmllint` on all 26 QML files, and `QT_QPA_PLATFORM=offscreen ./target/debug/split-gui --smoke`), and `audit` (`cargo audit --deny unsound`). Tagged releases also attach Sigstore/SLSA build provenance attestations (`gh attestation verify`).

## Troubleshooting

If KDE panels stay hidden after a crash, run `split-tile --restore-panels` or click Restore Panels under System and Maintenance.

If overlay mounts or background processes remain after exit, run `split-stop` (or `split-stop <slug>`). Add `SPLIT_DEBUG=1` for verbose logs.

If the wrong controller is assigned to Player 1, run `split-wrap --swap-order` or use Press to Assign P1–P4 in Controllers and Profiles.

If multiple keyboards and mice are ignored, standard `gamescope` lacks `--evdev`. Place an `--evdev`-capable build at `~/.local/bin/gamescope-kbm` (`split-deps --check` reports `gamescope_evdev`).

If players cannot see each other on virtual LAN, verify `split-net.service` and `split-lan-relay.service` are active, `netns: true` is set on the game, and `net_backend` is not `pasta`.

## How this project is built

SplitGames is written entirely with AI coding assistants. I decide the architecture and features, run every change on my CachyOS machine with real games and controllers, review the diffs and test output, and feed bugs back until they pass. Automated checks run `clippy -D warnings`, unit and property tests, `shellcheck`, `qmllint`, `cargo audit`, and an offscreen `split-gui --smoke` check on every push. If you open an issue or pull request, fixes go through the same loop.

## Security, compatibility, and contributing

Read [SECURITY.md](SECURITY.md) for the privilege model and vulnerability reporting instructions. See [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md) for tested games, networking modes, and known quirks, and [CONTRIBUTING.md](CONTRIBUTING.md) before opening a pull request. Use the forms in `.github/ISSUE_TEMPLATE/` for bug and game compatibility reports, and never attach copyrighted game files, save profiles, personal paths, or usernames.

## Credits

SplitGames borrows ideas from [Nucleus Co-op](https://github.com/SplitScreen-Me/splitscreenme-nucleus) (originally created by Lucas Assis at [lucasassislar/nucleuscoop](https://github.com/lucasassislar/nucleuscoop)) and [PartyDeck](https://github.com/partydeck/partydeck). Their work on game handlers and controller isolation shaped how this project handles local co-op on Linux.

The rest of SplitGames runs on these projects:

- [bubblewrap](https://github.com/containers/bubblewrap) isolates each player's filesystem, input devices, and runtime sockets.
- [gamescope](https://github.com/ValveSoftware/gamescope) gives each instance its own resolution inside a nested compositor window.
- [fuse-overlayfs](https://github.com/containers/fuse-overlayfs) layers per-player writes over a shared game directory.
- [Lutris](https://github.com/lutris/lutris) supplies runner paths and game library metadata.
- [umu-launcher](https://github.com/Open-Wine-Components/umu-launcher) launches non-Steam Windows games through Proton inside the Steam Linux Runtime.
- [gbe_fork](https://github.com/Detanup01/gbe_fork) by Detanup01 handles local Steam LAN emulation.
- [CXX-Qt](https://github.com/KDAB/cxx-qt) and [Qt 6](https://www.qt.io/) (`QtQuick.Controls.Basic` and `QtQuick.Templates`) form the desktop UI.

## License

Active development is licensed under the GNU General Public License v3.0 or later (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for the full text.

Unmodified assets and recipes from the v3.x baseline (up through v3.4.15) remain under the [MIT License](LICENSES/MIT.txt). File-level license assignments are tracked in [REUSE.toml](REUSE.toml), and external runtime dependencies are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
