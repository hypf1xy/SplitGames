# SplitGames

A lightweight local split-screen game launcher and manager for Linux (tested on CachyOS + KDE Plasma 6 Wayland).
It isolates multiple players without duplicating game installs using `gamescope`, `bubblewrap`, `fuse-overlayfs`, per-player Linux network namespaces, and an optional PySide6 GUI.

> **Notice:** This repository contains only open-source orchestration scripts and a desktop GUI. No games, saves, copyrighted files, or third-party emulator binaries are included. Bring your own legally obtained games.

## Features
- **Zero-copy isolation:** Per-player `fuse-overlayfs` mounts + `--reflink=auto` Proton prefix cloning.
- **Strict controller isolation:** Masks other gamepads (`event*`, `js*`, `hidraw*`) inside `bubblewrap`.
- **Tiling & gamescope:** Automatic 1P–4P layouts via `gamescope` + KDE KWin 6 scripting (`split-tile`).
- **Virtual LAN namespaces:** Isolated `br-split` bridge (`10.200.1.0/24`) + `split-p1..p4` namespaces with `split-lan-relay`.
- **Desktop GUI (`split-gui`):** PySide6 manager for launching, editing configs, controller ordering, and logs.
- **Optional external emulator support:** Compatible with user-supplied LAN emulators placed in `~/.local/share/split-screen/goldberg` (or `SPLIT_GOLDBERG_DIR`).

## Requirements (Arch / CachyOS)
```bash
sudo pacman -S gamescope bubblewrap fuse-overlayfs umu-launcher lutris python-pyside6 python-evdev iproute2 iptables
```

Optional checks: `ruff`, `ty`, `shellcheck`, `python-pytest`.

## Quick Start
```bash
install -m 755 bin/* ~/.local/bin/
mkdir -p ~/.local/share/split-screen/gui
install -m 644 gui/*.py ~/.local/share/split-screen/gui/
```
Run `split-gui` to launch the desktop manager, or use CLI tools directly:
```bash
split-wrap --list
split-add <lutris-slug-or-exe>
split-run <game-slug> --players 2 --vertical
split-stop <game-slug>
split-update
```

## Optional Virtual LAN Service (`netns`)
Review every file under `system/` before installing as root:
```bash
sudo install -m 755 system/sbin/* /usr/local/sbin/
sudo install -m 644 system/etc/systemd/system/*.service /etc/systemd/system/
sudo mkdir -p /etc/systemd/system/split-lan-relay.service.d
sudo install -m 644 system/etc/systemd/system/split-lan-relay.service.d/hardening.conf /etc/systemd/system/split-lan-relay.service.d/
sudo systemctl daemon-reload && sudo systemctl enable --now split-net.service split-lan-relay.service
```
Copy `system/etc/sudoers.d/split-net.example` via `sudo visudo -f /etc/sudoers.d/split-net` and replace `<YOUR_USER>` with your Linux username (UID >= 1000).

## Tests & Checks
```bash
pytest -v tests/test_smoke.py
ruff check --select E9,F,B bin/* gui/*.py system/sbin/split-netexec system/sbin/split-lan-relay tests/test_smoke.py
ty check bin/* gui/*.py system/sbin/split-netexec system/sbin/split-lan-relay tests/test_smoke.py
shellcheck -S warning system/sbin/split-net-setup system/sbin/split-net-diag
```

## License
MIT — see `LICENSE`.

## Acknowledgments
- Core split-screen isolation concepts (`gamescope`, `bubblewrap`, `fuse-overlayfs`, and KWin scripting) were inspired by [PartyDeck](https://github.com/partydeck/partydeck) (MIT) and Nucleus Coop.
- Implemented independently in Python and PySide6, adding custom `netns` virtual LAN bridging (`split-net` / `split-lan-relay`), automated overlay management, and a Qt desktop manager.
