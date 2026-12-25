---
name: verify
description: Verify SplitGames changes (clippy, tests, QML lint, shellcheck). Use after editing Rust, QML or shell files and before reporting a task as done.
---

1. Run `git status --short` to see which areas changed.
2. While iterating, check only edited crates:
   `cargo clippy --locked -p <crate> --all-targets --message-format=short -- -D warnings`
   `cargo test --locked -q -p <crate>` (add `--lib` only for `split-core`).
3. Before handing off, run `scripts/check.sh` (`--no-gui` if Qt 6 is missing).
4. Dependency changes: also run `cargo audit --deny unsound`.
5. For `/usr/local/sbin` drift checks, optionally run `scripts/split-update`.
6. Report each command and its real result. List skipped checks explicitly.

Offscreen smoke tests do not prove window tiling, gamepad isolation or game launch.
For those, give the user a short manual test on a real Wayland session.
