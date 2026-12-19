<div align="center">

# SplitGames

Lightweight local split-screen game launcher and PySide6 manager for Linux.
Play 1–4 player co-op on one PC without duplicating game installs.

[![CI](https://github.com/hypf1xy/SplitGames/actions/workflows/ci.yml/badge.svg)](https://github.com/hypf1xy/SplitGames/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/hypf1xy/SplitGames)](https://github.com/hypf1xy/SplitGames/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
![Platform](https://img.shields.io/badge/Platform-Linux%20%7C%20KDE%20Plasma%206-informational)

</div>

> **Notice:** SplitGames contains only open-source launcher scripts and a desktop GUI. No games, save files, copyrighted assets, or third-party emulator binaries are included. Bring your own legally obtained games.

<p align="center">
  <img src="docs/split-gui.png" alt="SplitGames PySide6 desktop manager showing the game library, screen layout preview, and launch controls" width="900">
</p>

---

## What It Does

SplitGames launches multiple isolated instances of a game side by side using standard Linux building blocks:

| Layer | Tool | Purpose |
| :--- | :--- | :--- |
| **Game files** | `fuse-overlayfs` | Shares one game install across players with zero file duplication |
| **Controllers & homes** | `bubblewrap` | Gives each player only their own gamepad (`event*`, `js*`, `hidraw*`) and profile |
| **Windows & Proton** | `gamescope` + `umu-launcher` | Renders each instance at its target resolution with `--reflink=auto` prefixes |
| **Tiling** | KDE KWin 6 scripting | Automatically places and manages 1P–4P windows (`split-tile`) |
| **Virtual LAN (optional)** | Linux `netns` + `split-lan-relay` | Isolates players on `10.200.1.1..4/24` and relays local LAN broadcasts |
| **Desktop UI** | PySide6 (`split-gui`) | Manage games, layouts, controller order, settings, and live logs |

---

## Screen Layouts

Example geometries on a 1920×1080 display:

| Mode | Layout |
| :--- | :--- |
| **1P** | Single fullscreen window (1920×1080) |
| **2P (dual monitor)** | One full monitor per player (pass `--split` to force single monitor) |
| **2P (`--vertical`, default)** | Side by side — P1 left (960×1080), P2 right (960×1080) |
| **2P (`--horizontal`)** | Top / bottom — P1 top (1920×540), P2 bottom (1920×540) |
| **3P** | P1 bottom-left (960×540), P2 bottom-right (960×540), P3 top wide (1920×540) |
| **4P** | 2×2 grid (960×540 per player) |

---

## Requirements

Tested on **CachyOS (Arch-based) with KDE Plasma 6 Wayland**.

```bash
sudo pacman -S gamescope bubblewrap fuse-overlayfs umu-launcher lutris python-pyside6 python-evdev iproute2 iptables
```

Optional tools: `python-yaml` (faster Lutris YAML parsing), `ruff`, `ty`, `shellcheck`, `python-pytest`.

---

## Installation

```bash
git clone https://github.com/hypf1xy/SplitGames.git
cd SplitGames
mkdir -p ~/.local/bin ~/.local/share/split-screen/gui ~/.local/share/applications
install -m 755 bin/* ~/.local/bin/
install -m 644 gui/*.py ~/.local/share/split-screen/gui/
install -m 644 desktop/split-gui.desktop ~/.local/share/applications/
```

Make sure `~/.local/bin` is in your `PATH`.

---

## Quick Start

### GUI

```bash
split-gui
```

### CLI

```bash
split-wrap --list                          # list detected controllers
split-add <lutris-slug-or-exe>             # add a Windows or native Linux game
split-run <game-slug> --players 2          # launch 2-player split-screen
split-tile swap                            # swap active player window positions
split-stop <game-slug>                     # stop game and cleanly unmount overlays
split-update                               # run syntax, static checks, and health summary
```

### Handy Commands

| Command | Purpose |
| :--- | :--- |
| `split-run <slug> --players 3 --horizontal` | Launch with player count / layout override |
| `split-run <slug> --swap-pads` / `--pads 1,0` | Override controller assignment for one launch |
| `split-wrap --swap-order` / `--reset-order` | Permanently reorder or reset controllers |
| `split-run <slug> --netns` / `--no-netns` | Toggle virtual LAN isolation |
| `split-remove <slug> --keep-saves` | Remove entry and prefix while keeping overlay saves |
| `split-upgrade <slug>` / `--all` | Refresh configs, prefixes, and optional overlays |

---

## Optional: Virtual LAN Service (`netns`)

Some LAN co-op games need isolated per-player IP addresses (`10.200.1.1..4/24`) and relayed loopback/broadcast traffic (UDP ports `47584–47599` and `127.255.255.255`).

> **Review every file inside `system/` before installing as root.**

```bash
sudo install -m 755 system/sbin/* /usr/local/sbin/
sudo install -m 644 system/etc/systemd/system/*.service /etc/systemd/system/
sudo mkdir -p /etc/systemd/system/split-lan-relay.service.d
sudo install -m 644 system/etc/systemd/system/split-lan-relay.service.d/hardening.conf /etc/systemd/system/split-lan-relay.service.d/
sudo systemctl daemon-reload && sudo systemctl enable --now split-net.service split-lan-relay.service
```

Then configure minimal `sudo` access so `split-netexec` can enter player namespaces without password prompts:

```bash
sudo visudo -f /etc/sudoers.d/split-net
```

Paste the lines from `system/etc/sudoers.d/split-net.example` and replace `<YOUR_USER>` with your Linux username (UID >= 1000). If `ufw` is active, `split-net-setup` automatically adds a forwarding rule for `br-split`.

---

## File Locations

| Path | Contents |
| :--- | :--- |
| `~/.local/share/split-screen/games/` | Per-game JSON configs and optional overlays |
| `~/.local/share/split-screen/profiles/<Name>/` | Isolated player saves (`gamesaves/`, `windata/`, `linuxdata/`) |
| `~/.local/share/split-screen/prefixes/<slug>/` | Per-player Proton prefixes (`p1..p4`) |
| `~/.local/share/split-screen/pad_order.json` | Saved controller order |
| `~/.local/share/split-screen/goldberg/` | Optional user-supplied LAN emulator directory (`SPLIT_GOLDBERG_DIR`) |
| `~/.config/split-gui/ui.json` | GUI preferences |
| `$XDG_RUNTIME_DIR/split-run/` | Session state and player logs (`<slug>.p1..p4.log`) |

---

## FAQ

<details>
<summary>Does it duplicate my game files on disk?</summary>

No. Each player mounts the original game folder through `fuse-overlayfs`, so changes stay inside that player's `gamesaves/` folder. Only Proton prefixes are cloned separately (using `--reflink=auto` when your filesystem supports copy-on-write, such as Btrfs).

</details>

<details>
<summary>Does it work on GNOME, Hyprland, Sway, or non-Arch distros?</summary>

Everything except automatic window tiling (`split-tile`) uses distro-agnostic Linux tools (`gamescope`, `bubblewrap`, `fuse-overlayfs`, `umu-launcher`, PySide6, `iproute2`). Automatic tiling currently relies on KDE KWin 6 (`qdbus6` or `gdbus`); on other compositors, launch with `split-run` and arrange the gamescope windows with your compositor's rules or shortcuts.

</details>

<details>
<summary>Why do I get command not found when running split-gui or split-run?</summary>

Check that `~/.local/bin` is in your `PATH` (run `echo $PATH`). Add it in your shell config (`~/.bashrc`, `~/.zshrc`, or `fish_add_path ~/.local/bin` in fish) and open a new terminal.

</details>

<details>
<summary>My identical controllers got swapped or one controller controls both windows</summary>

Open the **Controllers & Profiles** tab in `split-gui`, turn on **Press to Identify**, and press a button on each pad to see which `/dev/input/event*` belongs to which controller. Use **Swap P1 ↔ P2** (saved to `pad_order.json`), or pass `--swap-pads` / `--pads 1,0` for a single launch. Note that SplitGames masks other controllers' `event*`, `js*`, and `hidraw*` nodes inside each player's sandbox.

</details>

<details>
<summary>Do I have to install the split-net / sudo service?</summary>

No. It is completely optional. Games with built-in local multiplayer or standard LAN support can run without `netns`. You only need `split-net.service` and `split-lan-relay.service` when launching games with `netns: true` that require separate loopback/LAN identities per player.

</details>

<details>
<summary>How does split-netexec use sudo safely?</summary>

`split-netexec` validates `SUDO_USER` and `SUDO_UID` (refusing root and system accounts with UID &lt; 1000), enters the target `split-p1..p4` network namespace, drops privileges back to your user before reading the environment JSON (with `O_NOFOLLOW`), and then executes the sandboxed game. See `SECURITY.md` for details.

</details>

<details>
<summary>Are emulator DLLs or DLC unlockers included?</summary>

No. No third-party emulator binaries are shipped in this repository. Optional LAN emulator configs generated by `split-add` default to safe settings (`unlock_all=0`, `UnlockDlcs: false`). If you use an external LAN emulator, place it yourself in `~/.local/share/split-screen/goldberg/` or set `SPLIT_GOLDBERG_DIR`.

</details>

<details>
<summary>Does SplitGames work with online games or anti-cheat?</summary>

No. SplitGames is strictly for offline, local, and LAN co-op games you own. Do not use it with online multiplayer games protected by anti-cheat.

</details>

<details>
<summary>Will split-remove delete my saves?</summary>

Not by default. `split-remove <slug>` keeps overlay saves (`gamesaves/`) unless you explicitly pass `--delete-saves` (with confirmation). Windows profile saves under `windata/AppData/` are never deleted by `split-remove`.

</details>

<details>
<summary>A game does not start or closes immediately — where are the logs?</summary>

Open the **Log Drawer** at the bottom of `split-gui`, or inspect `$XDG_RUNTIME_DIR/split-run/<slug>.p1.log` (and `.p2.log` / `.reaper.log`). Run `split-update` to verify services, binaries, and detected controllers. For virtual LAN relay counters, run:

```bash
sudo systemctl kill -s SIGUSR1 split-lan-relay.service && journalctl -u split-lan-relay.service -n 5 --no-pager
```

</details>

<details>
<summary>How do I update or uninstall SplitGames?</summary>

To update, pull the repository and re-run the `install` commands from Installation, then run `split-upgrade --all` if you want to refresh existing game entries. To uninstall cleanly:

```bash
split-stop
rm -f ~/.local/bin/split-{add,gui,register,remove,run,stop,tile,update,upgrade,wrap}
rm -rf ~/.local/share/split-screen/gui ~/.config/split-gui ~/.local/share/applications/split-gui.desktop
# Optional virtual LAN service:
sudo systemctl disable --now split-lan-relay.service split-net.service
sudo rm -f /usr/local/sbin/split-{lan-relay,net-diag,net-setup,netexec}
sudo rm -rf /etc/systemd/system/split-net.service /etc/systemd/system/split-lan-relay.service /etc/systemd/system/split-lan-relay.service.d /etc/sudoers.d/split-net
sudo systemctl daemon-reload
```

Your saves under `~/.local/share/split-screen/profiles/` remain intact unless you delete that folder yourself.

</details>

---

## Tests & Checks

```bash
pytest -v tests/test_smoke.py
ruff check --select E9,F,B bin/* gui/*.py system/sbin/split-netexec system/sbin/split-lan-relay tests/test_smoke.py
ty check bin/* gui/*.py system/sbin/split-netexec system/sbin/split-lan-relay tests/test_smoke.py
shellcheck -S warning system/sbin/split-net-setup system/sbin/split-net-diag
```

---

## Security

Please report security issues privately using GitHub Private Vulnerability Reporting — see `SECURITY.md`.

## License

MIT — see `LICENSE`.

## Acknowledgments

- Core split-screen isolation concepts (`gamescope`, `bubblewrap`, `fuse-overlayfs`, and KWin scripting) were inspired by [PartyDeck](https://github.com/partydeck/partydeck) (MIT) and Nucleus Coop.
- Implemented independently in Python and PySide6, adding custom `netns` virtual LAN bridging (`split-net` / `split-lan-relay`), automated overlay management, and a Qt desktop manager.
