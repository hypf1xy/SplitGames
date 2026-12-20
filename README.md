# SplitGames (v3 — Rust + CXX-Qt)

[![CI](https://github.com/hypf1xy/SplitGames/actions/workflows/ci.yml/badge.svg?branch=v3-rust)](https://github.com/hypf1xy/SplitGames/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/hypf1xy/SplitGames)](https://github.com/hypf1xy/SplitGames/releases)
[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)

Local split-screen game launcher for Linux (KDE Plasma 6 / Wayland), rewritten in **Rust (Edition 2024)** with a **CXX-Qt 0.10 + QML/Kirigami** GUI and hardened root network helpers.

> Looking for the previous Python / PySide6 release (v2.0.1)? See the [legacy-python](https://github.com/hypf1xy/SplitGames/tree/legacy-python) branch.

## Workspace Layout

| Crate | Purpose |
|---|---|
| crates/split-core | Pure Rust core library (no Qt dependency; config, layouts, handlers, archives, Lutris/Steam shortcuts, overlay & audio) |
| crates/split-cli | Single multicall binary (splitgames) symlinked as split-run, split-wrap, split-tile, split-stop, split-audio, split-add, split-upgrade, etc. |
| crates/split-gui | Desktop launcher (CXX-Qt 0.10 + QML/Kirigami + ksni tray icon, Wayland desktopFileName=split-gui) |
| crates/split-backdrop | Wayland zwlr_layer_shell_v1 black backdrop helper |
| crates/split-tui | Terminal UI (ratatui + crossterm) |
| crates/split-net | Hardened root helpers (split-netexec, split-lan-relay with cBPF SO_ATTACH_FILTER + SO_LOCK_FILTER, Type=notify) |

system/ retains the Bash network setup/diagnostic scripts (split-net-setup, split-net-diag), systemd units, hardening.conf, and example sudoers configuration.

## Build & Verify

```bash
# Lint & unit tests (no Qt required)
cargo clippy -p split-core -p split-cli -p split-backdrop -p split-tui -p split-net --all-targets -- -D warnings
cargo test -p split-core --lib
cargo test -p split-net

# Build release binaries
cargo build --release -p split-cli -p split-backdrop -p split-tui -p split-net
cargo build --release -p split-gui   # requires Qt 6 + Kirigami development packages

# Security audit
cargo audit
```

## Install Root Helpers (split-net)

```bash
sudo install -m 0755 -o root -g root target/release/split-netexec /usr/local/sbin/split-netexec
sudo install -m 0755 -o root -g root target/release/split-lan-relay /usr/local/sbin/split-lan-relay
sudo systemctl restart split-lan-relay.service
```

## Security

See [SECURITY.md](SECURITY.md). All data paths (~/.local/share/split-screen/, ~/.config/split-gui/, $XDG_RUNTIME_DIR/split-run/) remain 100% compatible with the legacy-python branch.

## License

[MIT](LICENSE)
