---
name: release
description: Prepare a SplitGames release. Use only when the user explicitly asks for a release, version bump, or tag.
license: GPL-3.0-or-later
---

<!--
SPDX-FileCopyrightText: 2026 SplitGames Contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

1. Confirm the target version with the user. Require a clean git tree on `main`.
2. Bump `[workspace.package] version` in `Cargo.toml`; refresh `Cargo.lock` with `cargo check --workspace --all-features`.
3. Check `packaging/aur/PKGBUILD` and version mentions in `README.md` and `docs/`.
4. Verify **exact** multicall symlink parity across `crates/split-cli/src/main.rs`, `install.sh`, `scripts/build-appimage.sh`, and `packaging/aur/PKGBUILD` (count dynamically — do not assume a fixed number like 23; also confirm standalone binaries such as `split-wasm-host` and `split-mcp` are accounted for).
5. Run all release gates:
   - `./scripts/check.sh` (full, including GUI/`qmllint`/offscreen smoke)
   - `cargo test --workspace --locked --all-features --exclude split-gui`
   - `cargo clippy --workspace --all-targets --all-features -- -D warnings`
   - `cargo deny check --all-features licenses advisories bans sources`
   - `cargo audit --deny unsound`
   - `reuse lint`
6. Audit `.cargo/audit.toml` and `deny.toml` ignore lists directly: confirm every remaining ignore matches a documented upstream blocker (e.g., `ksni` / `zbus` advisories such as `RUSTSEC-2026-0724` and any previously tracked `RUSTSEC-2026-0370/0371/0372` entries) with no unreviewed waivers.
7. Confirm no forbidden binaries (`.dll`, `.exe`, `.so`, `Lossless.dll`), `chrono`, `rquickjs`, or `MIT` headers on new files were introduced.
8. Show the full diff and ask before committing.
9. Ask again before `git tag -a vX.Y.Z` and pushing. The tag must equal the Cargo version or `release.yml` fails.

Full notes: `docs/PUBLISHING.md`.
