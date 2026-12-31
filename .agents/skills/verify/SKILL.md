---
name: verify
description: Verify SplitGames changes (clippy, tests, cargo-deny, cargo-audit, reuse lint, QML lint, shellcheck, and feature-gated crates). Use automatically after editing Rust, QML, schema, Cargo.toml, or shell files and before reporting any task as complete.
license: GPL-3.0-or-later
---

<!--
SPDX-FileCopyrightText: 2026 SplitGames Contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

1. Run `git status --short` to inspect all modified areas.
2. While iterating, check edited crates first (always test non-default features if touched):
   - `cargo clippy --locked -p <crate> --all-targets --message-format=short -- -D warnings`
   - `cargo test --locked -q -p <crate>` (add `--lib` only for `split-core`)
   - If `split-trust` changed: also run with `--features sigstore` (clippy + test).
   - If `split-wasm-host` changed: also run with `--features wasm-hooks` (clippy + test).
   - If `split-handler-spec` or `split-mcp` schema changed: confirm drift tests pass.
3. Before handing off, run **all** mandatory `DECISIONS.md` #8 gates:
   - `./scripts/check.sh` (flag explicitly if `--no-gui` had to be used because Qt 6 is absent)
   - `cargo clippy --workspace --all-targets --all-features --message-format=short -- -D warnings`
   - `cargo deny check --all-features licenses advisories bans sources`
   - `cargo audit --deny unsound`
   - `reuse lint`
   - If installed, also run `cargo hack check --workspace --each-feature --no-dev-deps --all-targets` and `cargo machete`.
4. For `/usr/local/sbin` drift checks (when `system/` changed), optionally run `scripts/split-update`.
5. Report **every** command with its exact exit code / summary. Never silently omit `advisories`, `reuse lint`, or GUI checks — list any skipped check explicitly with the reason.
- Never revert or downgrade `Cargo.lock` security bumps (e.g. `zbus`, `zvariant`) without explicit user approval. Whenever `Cargo.lock` changed, inspect `git diff --stat Cargo.lock` and verify exact patched versions (`zbus` `>= 5.19.2` / `>= 6.10.0`, `zvariant` `>= 5.15.2`).
- If `scripts/check-packaging-parity.sh` exists, run it whenever `crates/split-cli`, `install.sh`, `packaging/`, or `scripts/build-appimage.sh` changed.
- When `cargo deny` or `cargo audit` fails, NEVER commit or hand off as done unless the user explicitly approves.

Offscreen smoke tests do not prove window tiling, gamepad/`hidraw` isolation, audio isolation, or real game launch. For those, give the user a short manual Wayland test.
