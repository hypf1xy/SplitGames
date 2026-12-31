# Contributing to SplitGames

Thank you for helping improve SplitGames!

## Branches

- **`main`** is the default active branch (Rust Edition 2024, Cargo resolver 3, CXX-Qt 0.10 with `QtQuick.Controls.Basic`).
- **`legacy-python`** holds the archived v2.0.1 Python/PySide6 release. Do not delete or rewrite `legacy-python` or tags `v1.0.0..v2.0.1`.

## License

New contributions are accepted under the `GPL-3.0-or-later` license (see `LICENSE` and `LICENSES/`).

## Local Setup and Verification

Run these checks before opening a pull request (or run `scripts/check.sh`, passing `--no-gui` without Qt 6):

```bash
cargo clippy --locked -p split-core -p split-cli -p split-backdrop -p split-tui -p split-net -p split-scan -p split-net-shim -p split-padfwd -p split-rtc --all-targets -- -D warnings
cargo clippy --locked -p split-gui --all-targets -- -D warnings
cargo test --locked -p split-core --lib
cargo test --locked -p split-net -p split-scan -p split-net-shim -p split-padfwd -p split-rtc -p split-backdrop -p split-tui -p split-gui
cargo audit --deny unsound
shellcheck -S warning system/sbin/split-net-setup system/sbin/split-net-diag install.sh scripts/build-appimage.sh scripts/split-update scripts/check.sh
```

For `split-gui` changes, CI also runs `qmllint` on all QML files under `crates/split-gui` and an offscreen `split-gui --smoke` check.
