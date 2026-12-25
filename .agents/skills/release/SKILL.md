---
name: release
description: Prepare a SplitGames release. Use only when the user explicitly asks for a release, version bump or tag.
---

1. Confirm the target version with the user. Require a clean tree on `main`.
2. Bump `[workspace.package] version` in `Cargo.toml`; refresh `Cargo.lock` with `cargo check`.
3. Check `packaging/aur/PKGBUILD` and version mentions in `README.md` and `docs/`.
4. Verify exact parity of the 23 multicall symlinks across `crates/split-cli/src/main.rs`, `install.sh`, `scripts/build-appimage.sh`, and `packaging/aur/PKGBUILD`.
5. Run `scripts/check.sh`, `cargo test --workspace --locked --exclude split-gui`, and `cargo audit --deny unsound`.
6. Confirm `.cargo/audit.toml` ignores remain limited to `ksni`'s `zbus 5` advisories (`RUSTSEC-2026-0370/0371/0372`).
7. Show the diff and ask before committing.
8. Ask again before `git tag -a vX.Y.Z` and pushing. The tag must equal the Cargo version, or `release.yml` fails.

Full notes: `docs/PUBLISHING.md`.
