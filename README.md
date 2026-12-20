<div align="center">

# SplitGames

Play **1–4 player local split-screen co-op** on one Linux PC — without duplicating game files.

[![CI](https://github.com/hypf1xy/SplitGames/actions/workflows/ci.yml/badge.svg)](https://github.com/hypf1xy/SplitGames/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/hypf1xy/SplitGames)](https://github.com/hypf1xy/SplitGames/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Platform](https://img.shields.io/badge/Platform-Linux%20%7C%20KWin%20%C2%B7%20Hyprland%20%C2%B7%20niri-informational)

[Quick Start](#quick-start) · [Features](#features) · [Layouts](#screen-layouts) · [CLI Reference](#cli-reference) · [Virtual LAN](#optional-virtual-lan-netns) · [Troubleshooting](#troubleshooting)

</div>

> [!NOTE]
> SplitGames ships only open-source launcher scripts and a PySide6 desktop GUI. No games, save files, copyrighted artwork, or third-party emulator binaries are included. Use your own legally obtained games.

<p align="center">
  <img src="docs/split-gui.png" alt="SplitGames desktop manager showing the game library, screen layout preview, and launch controls" width="900">
</p>

---

## How It Works

Each player runs inside a lightweight sandbox sharing one game folder. No extra copies, no controller conflicts, and automatic cleanup on exit.

```mermaid
flowchart LR
    UI["split-gui / split-tui / CLI"] --> RUN["split-run"]
    RUN --> OVL["fuse-overlayfs<br/>(1 shared install + separate saves)"]
    RUN --> WRAP["split-wrap<br/>(gamescope + bubblewrap)"]
    WRAP --> P1["Player 1<br/>own pad · home · profile"]
    WRAP --> P2["Players 2–4<br/>own pad · home · profile"]
    RUN --> TILE["split-tile<br/>(KWin 6 · Hyprland · niri)"]
    WRAP -. optional .-> NET["br-split + split-lan-relay<br/>(10.200.1.1..4/24)"]
```

| Layer | Tool | What It Does |
| :--- | :--- | :--- |
| **Game files** | `fuse-overlayfs` | Shares one install across all players with zero duplication |
| **Isolation** | `bubblewrap` | Gives each player only their own controller (`event*`, `js*`, `hidraw*`) and save profile |
| **Windows & Proton** | `gamescope` + `umu-launcher` | Launches per-slot prefixes (`--reflink=auto`) at exact split resolutions |
| **Window tiling** | `split-tile` | Auto-detects **KDE KWin 6**, **Hyprland**, or **niri** and tiles/swaps windows |
| **Audio** | `split-audio` | Optional per-player PipeWire/PulseAudio sinks (`null`, `left`, `right`, or hardware) |
| **Virtual LAN** | Linux `netns` + `split-lan-relay` | Optional isolated `10.200.1.1..4/24` bridge and broadcast relay |
| **Interface** | `split-gui` (PySide6) & `split-tui` | Full desktop app plus SSH-friendly terminal launcher |

---

## Quick Start

### 1. Install Dependencies

Tested on **CachyOS (Arch-based)** with **KDE Plasma 6 Wayland**:

```bash
sudo pacman -S gamescope bubblewrap fuse-overlayfs umu-launcher lutris python-pyside6 python-evdev iproute2 iptables
```

Optional: `python-yaml` (faster Lutris YAML parsing), `ruff`, `ty`, `bandit`, `zizmor`, `shellcheck`, `python-pytest`.

### 2. Install SplitGames

```bash
git clone https://github.com/hypf1xy/SplitGames.git
cd SplitGames
mkdir -p ~/.local/bin ~/.local/share/split-screen/gui ~/.local/share/applications
install -m 755 bin/* ~/.local/bin/
install -m 644 gui/*.py ~/.local/share/split-screen/gui/
install -m 644 desktop/split-gui.desktop ~/.local/share/applications/
```

Make sure `~/.local/bin` is in your `PATH`.

### 3. Launch

**Desktop GUI:**

```bash
split-gui
```

**Terminal (quick flow):**

```bash
split-wrap --list              # check detected controllers
split-add <lutris-slug|file>   # add a Windows or native Linux game
split-run <slug> --players 2   # start 2-player split-screen
split-tile swap                # swap player window positions live
split-stop <slug>              # stop and unmount cleanly
```

**SSH / Headless TUI:**

```bash
split-tui
```

---

## Features

### Desktop Manager (`split-gui`)

- **Library:** Cover grid (Lutris art + local Steam `librarycache` fallback), search, live layout preview, click-to-swap player pads, and per-launch overrides (`D-Bus`, `Wayland`, `/dev`, `WM`, `Monitor`, `SPLIT_DEBUG=1`).
- **Game Settings:** Full editor across 7 tabs — **Display & Perf**, **Runner & Emu**, **Isolation & Paths**, **Input (KBM)**, **Identity & DLC** (EOS / Galaxy / Goldberg per-slot IDs, DLC unlock, language, port), **Env**, and **Raw JSON**.
- **Add & Remove:** All `split-add` flags, multi-game `split-upgrade`, AppImage & Goldberg updater, backup pruner, **Recipes & Modpacks** (portable JSON/ZIP recipes + overlay BepInEx plugin manager), **Steam shortcuts**, **Remote Play**, and SHA256-verified **Dependency Installer**.
- **Controllers & Profiles:** Persistent pad order (`Up` / `Down` / `Swap` / `Reset`), **Press to Identify**, **Press to Assign P1→P4**, and per-profile SteamID64 editor.
- **System & Maintenance:** Live service/RAM/component cards, relay counters, panel restore, KWin script unload, audio sink cleanup, and health checks.
- **Global Settings:** New-game defaults, 3 built-in themes (`midnight`, `graphite`, `emerald`), custom emergency stop shortcut (`split-stop.desktop`), and global env vars.

### Keyboard & Gamepad Shortcuts

| Input | Action |
| :--- | :--- |
| `Ctrl+L` | Launch selected game |
| `Ctrl+K` | Stop selected game |
| `Ctrl+T` | Swap active split-screen positions |
| `Ctrl+R` | Refresh library, monitors, and controllers |
| **Hold Start + Select** (default 2s) | Exit running split-screen session (`split-chord`) |
| **Gamepad UI Nav** (optional) | D-pad Left/Right game · Up/Down players · `X` layout · `Y` swap pads · `A` launch *(auto-pauses in game)* |

---

## Screen Layouts

Example sizes on a **1920×1080** display:

| Mode | Result |
| :--- | :--- |
| **1P** | Fullscreen (`1920×1080`) |
| **2P (dual monitor)** | One full monitor per player (use `--split` to force one monitor) |
| **2P (`--vertical`, default)** | Side by side — `960×1080` left / `960×1080` right |
| **2P (`--horizontal`)** | Top / bottom — `1920×540` top / `1920×540` bottom |
| **3P (`auto`)** | P1 bottom-left (`960×540`), P2 bottom-right (`960×540`), P3 top wide (`1920×540`) |
| **3P (`3x1` / `1x3`)** | Three equal vertical columns or horizontal rows |
| **4P** | 2×2 grid (`960×540` each) |

Optional extras: custom `divider_px` + `border_color` (`#RRGGBB`) via `split-backdrop`, `player_monitors` mapping, `--monitor IDX`, and `hide_panels` (KDE auto-hide during play).

---

## CLI Reference

### Everyday Commands

| Command | Purpose |
| :--- | :--- |
| `split-run <slug> --players 3 --horizontal` | Override player count and layout for one launch |
| `split-run <slug> --swap-pads` / `--pads 1,0` | Swap or pick controller indices for one launch |
| `split-run <slug> --netns` / `--no-netns` | Toggle virtual LAN isolation |
| `split-run <slug> --wm kwin\|hyprland\|niri` | Force window manager tiling backend |
| `split-wrap --swap-order` / `--reset-order` | Change or reset persistent controller order |
| `split-tile swap` / `--restore-panels` | Swap active windows or restore hidden KDE panels |
| `split-remove <slug> --keep-saves` | Remove game config and prefix while keeping overlay saves |
| `split-upgrade <slug>` / `--all` | Refresh configs, overlays, and shortcuts |
| `split-update` / `--no-context` | Run syntax, `ruff`, `ty`, `shellcheck`, and system health checks |

<details>
<summary><b>Full CLI Reference (all 22 tools)</b></summary>

#### Core Launcher & Management

- `split-gui` — Launch the PySide6 desktop manager.
- `split-tui [--smoke]` — Minimal curses launcher for SSH/headless sessions.
- `split-add <lutris-slug|file> [--slug name] [--players 1..4] [--appid ID] [--runner wine|linux] [--proton name|path] [--steam-runtime auto|none|scout|soldier|sniper|4] [--goldberg dll|steamclient|none] [--gb-variant regular|experimental] [--eos auto|dll|none] [--eos-appid ID] [--galaxy auto|dll|none] [--galaxy-appid ID] [--600p] [--vertical|--horizontal] [--overlay|--no-overlay] [--netns|--no-netns] [--isolate-dbus|--no-isolate-dbus] [--expose-wayland|--no-expose-wayland] [--reset-ids] [--register|--no-register]` — Configure a Lutris game or direct file (`.exe`, `.AppImage`, `.sh`, `.yml`).
- `split-run <slug> [--players 1..4] [--vertical|--horizontal] [--split|--no-split] [--no-gamescope] [--swap-pads] [--pads 0,1] [--netns|--no-netns] [--isolate-dbus|--no-isolate-dbus] [--expose-wayland|--no-expose-wayland] [--isolate-dev|--no-isolate-dev] [--monitor IDX] [--wm auto|kwin|hyprland|niri] [--border-color #RRGGBB] [--wait] [--stop]` — Launch isolated player instances and start the auto-cleanup reaper.
- `split-stop [slug]` — Stop one or all sessions, restore panels/audio, and unmount overlays.
- `split-tile [--players N] [--vertical|--horizontal] [--split] [--layout-mode auto|3x1|1x3] [--divider PX] [--player-monitors 0,1] [--monitor IDX] [--wm auto|kwin|hyprland|niri] [--hide-panels] [--pids P1,P2] [--match NAME] | swap | --unload | --restore-panels` — Tile/swap windows across KWin 6, Hyprland, or niri.
- `split-wrap --list | --swap-order | --set-order 1,0 | --reset-order` — Manage persistent controller order (also used internally as the per-slot sandbox wrapper).
- `split-register <slug> [--no-desktop]` — Create or refresh Lutris and desktop shortcuts.
- `split-remove <slug> [--delete-saves [--yes]] [--keep-saves] | --list` — Remove game entry and prefix (keeps overlay saves unless `--delete-saves` is passed).
- `split-upgrade [slug | --all] [--force] [--net] [--goldberg <dir|archive>] [--appimage <file>] [--prune-backups [N]] [--no-context]` — Refresh overlays, prefixes, AppImage installs, Goldberg packages, and backups.
- `split-update [slug] [--sync] [--sudo] [--no-context] [--quiet] [--full]` — Run syntax/static analysis, service checks, and optionally regenerate `~/SplitScreen-Context.md`.

#### Audio, Input, Overlays & Integrations

- `split-audio --list | --create <slug> <slot> [null|left|right|<sink>] [master] | --cleanup [slug]` — Create and clean up per-player PipeWire/PulseAudio sinks.
- `split-backdrop <slug> <sid> [--divider PX] [--color #RRGGBB] [--players N] [--horizontal|--vertical] [--layout-mode auto|3x1|1x3]` — Render a solid black backdrop and optional colored divider bars.
- `split-chord <slug> <sid> <hold_sec> <event_path...>` — Non-grabbing Start+Select exit chord listener.
- `split-handler.py <handler.json> <base_root> <ctx.json> <pre|post> [--allow-hooks] | --import-zip <archive.zip> <slug>` — Safe declarative INI/text/XML overlay patcher with Zip-Slip and DTD/ENTITY protection.
- `split-emu-cfg --show <slug> | --set-eos <slug> | --set-eos-slot <slug> <1-4> | --set-galaxy <slug> | --set-galaxy-slot <slug> <1-4> | --set-goldberg <slug>` — Read and update per-slot IDs, DLC flags, language, and ports with automatic backups.
- `split-deps --check | --install-archive --url https://... --dest goldberg|bepinex_x64|bepinex_x86|tools [--sha256 HEX] | --install-file <path> --dest <kind> [--sha256 HEX] | --build-input-compositor --repo https://...` — Check dependencies and safely install SHA256-verified HTTPS archives.
- `split-modpack --list <slug> | --enable-bepinex <slug> [--archive zip] | --install-plugin <slug> <zip|dll> | --toggle-plugin <slug> <name> <on|off> | --remove-plugin <slug> <name> | --set-eoslan-env <slug> <on|off>` — Manage overlay-only BepInEx plugins without modifying original game files.
- `split-recipe --list | --import <json|zip> <slug> [--keep-hooks] | --export <slug> <out.zip> | --fetch-index <https://...> | --install-remote <https://...> <slug> [--sha256 HEX]` — Import/export portable recipes (hooks stripped by default on import).
- `split-steam-shortcut <slug> [--force] [--vdf <path>]` — Add or update a Non-Steam shortcut in Steam's binary `shortcuts.vdf`.
- `split-stream --check | --prepare <slug> <slot> | --sunshine-app <slug> <slot> | --cleanup <slug>` — Prepare isolated audio sinks and Sunshine/Apollo app entries.
- `split-remote --check | --export-sunshine <slug> <slot> | --install-sunshine <slug> <slot> [--apps-json path] | --mjpeg-preview [--bind 127.0.0.1] [--port 8765] [--fps 20] [--allow-lan] | --cleanup <slug>` — Probe remote-play support, write Sunshine/Apollo `apps.json` entries, or run a token-protected X11 MJPEG preview.

</details>

---

## Optional: Virtual LAN (`netns`)

Some LAN co-op games require separate IP addresses per player (`10.200.1.1..4/24`) and relayed loopback/broadcast traffic (UDP `47584–47599` and `127.255.255.255`).

> [!WARNING]
> Review every file under `system/` before installing as `root`. The GUI never invokes `sudo` silently.

<details>
<summary><b>Setup steps (systemd services + minimal sudoers)</b></summary>

```bash
sudo install -m 755 system/sbin/* /usr/local/sbin/
sudo install -m 644 system/etc/systemd/system/*.service /etc/systemd/system/
sudo mkdir -p /etc/systemd/system/split-lan-relay.service.d
sudo install -m 644 system/etc/systemd/system/split-lan-relay.service.d/hardening.conf /etc/systemd/system/split-lan-relay.service.d/
sudo systemctl daemon-reload
sudo systemctl enable --now split-net.service split-lan-relay.service
```

Allow only the two helper binaries in `/etc/sudoers.d/split-screen` (replace `<user>` with your username):

```text
<user> ALL=(root) NOPASSWD: /usr/local/sbin/split-netexec
<user> ALL=(root) NOPASSWD: /usr/local/sbin/split-net-diag
```

Check live service health and bridge status:

```bash
split-update --sudo
```

</details>

---

## Optional Packages

Everything below is **optional**. Most users on KDE Plasma with gamepads do not need any of them.

<details>
<summary><b>When to install optional packages</b></summary>

| Package | Useful When | Note |
| :--- | :--- | :--- |
| `passt` (`pasta`) | Testing rootless network isolation without `sudo` | Bypasses `br-split` / `split-lan-relay`; players will **not** see each other on virtual LAN |
| `sunshine` + `krfb` | Streaming a player slot to a phone/tablet/remote PC | Adds network streaming ports and video encoding overhead — keep it on LAN only |
| `BepInEx` archive | Adding overlay mods to Unity co-op games | Match architecture (`x64`/`x86`) and runtime (Mono vs IL2CPP, Windows vs Linux) per game |
| `gamescope-kbm` (`--evdev`) | Using **2+ physical keyboards & mice** on one PC | Place the binary at `~/.local/bin/gamescope-kbm`; unnecessary if everyone uses controllers |
| `hyprctl` / `niri` | Running Hyprland or niri instead of KDE Plasma | Not needed on KDE |

</details>

---

## Files & Development

<details>
<summary><b>Data paths & CI verification commands</b></summary>

**Local paths:**

- `~/.local/share/split-screen/games/` — Game JSON configs and overlay directories
- `~/.local/share/split-screen/profiles/` — Isolated per-player `windata/`, `linuxdata/`, `steam/`, and `gamesaves/`
- `~/.local/share/split-screen/prefixes/` — Per-player Proton prefixes
- `~/.local/share/split-screen/handlers/` — Local declarative recipes/handlers
- `~/.local/share/split-screen/pad_order.json` — Saved persistent controller order
- `~/.config/split-gui/ui.json` — Global GUI defaults, theme, and window state
- `$XDG_RUNTIME_DIR/split-run/` — Live session files, tiling script, and logs

**Run the same checks as CI:**

```bash
ruff check --select E9,F,B,S103 bin/* gui/*.py system/sbin/split-netexec system/sbin/split-lan-relay tests/*.py tools/*.py
ty check bin/* gui/*.py system/sbin/split-netexec system/sbin/split-lan-relay tests/*.py tools/*.py
bandit -q -ll -s B108 bin/* gui/*.py system/sbin/split-netexec system/sbin/split-lan-relay tools/*.py
shellcheck -S warning system/sbin/split-net-setup system/sbin/split-net-diag
QT_QPA_PLATFORM=offscreen pytest -v tests/
```

</details>

---

## Troubleshooting

<details>
<summary><b>Common fixes</b></summary>

- **KDE panels stayed hidden after a crash:** Run `split-tile --restore-panels` (or click **Restore Panels** in **System & Maintenance**).
- **Stale overlay mounts or stuck background process:** Run `split-stop` (or `split-stop <slug>`). Add `SPLIT_DEBUG=1` for extra output.
- **Wrong controller assigned to Player 1:** Reorder permanently with `split-wrap --swap-order` or use **Press to Assign P1→P4** in **Controllers & Profiles**.
- **Multi-KBM devices ignored:** Standard `gamescope` lacks `--evdev`. Place an `--evdev`-capable build at `~/.local/bin/gamescope-kbm` (`split-deps --check` shows `gamescope_evdev`).
- **Virtual LAN players cannot see each other:** Verify `split-net.service` and `split-lan-relay.service` are `active`, `netns: true` is enabled, and `net_backend` is not set to `pasta`.

</details>

---

## Security & License

- **Security:** See [SECURITY.md](SECURITY.md) for the privilege model and vulnerability reporting.
- **Contributing:** Keep changes small, pass the CI checks above, and open a pull request against `main`.
- **License:** [MIT](LICENSE)
