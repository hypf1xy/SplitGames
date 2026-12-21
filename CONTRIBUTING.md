# Contributing to SplitGames

Thank you for helping improve SplitGames!

## Branches

- **`main`** is the default active branch (Rust Edition 2024, Cargo resolver 3, CXX-Qt 0.10 with `QtQuick.Controls.Basic`).
- **`legacy-python`** holds the archived v2.0.1 Python/PySide6 release. Do not delete or rewrite `legacy-python` or tags `v1.0.0..v2.0.1`.

## Local Setup and Verification

Run these checks before opening a pull request:

```bash
cargo clippy -p split-core -p split-cli -p split-backdrop -p split-tui -p split-net --all-targets -- -D warnings
cargo test -p split-core --lib
cargo test -p split-net
cargo audit
shellcheck -S warning system/sbin/split-net-setup system/sbin/split-net-diag
