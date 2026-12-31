# zbus / ksni advisory cleanup — done

Date: 2026-12-31. Status: **completed after explicit approval**. The
migration below was executed and verified: `ksni 0.4.0` (`blocking` +
`tokio`), `zbus 6.11.1` only (no `zbus 5` / `zvariant` in `Cargo.lock`),
`activate` / menu `activate` closures updated for the `xdg_token`
parameter, `RUSTSEC-2026-0370/0371/0372` ignores removed, `.cargo/audit.toml`
deleted. Gates: `cargo clippy -p split-gui` and `cargo test -p split-gui`
pass; `cargo deny` / `cargo audit` pass. Tray behavior on real hardware
(KWin / Hyprland) still needs manual confirmation.

## Current state (verified locally)

| Crate | Locked | Source |
|---|---|---|
| `zbus` (direct) | 6.8.0 | workspace `Cargo.toml:46` (`6.8`, `default-rt`/`proxy`) |
| `zbus` (via ksni) | 5.19.0 | `ksni 0.3.9` (`Cargo.lock`) |
| `zvariant` | 5.15.1 | via `zbus 5.19.0` |
| `ksni` | 0.3.9 | workspace `Cargo.toml:68` (`blocking`, `async-io`) |

Ignored (documented upstream blocker only):

- `deny.toml` / `.cargo/audit.toml`: `RUSTSEC-2026-0370/0371/0372`
  (ksni 0.3.9 → zbus 5 unmaintained notice, not a vulnerability).
- NOT ignored, currently failing `cargo deny check advisories`:
  `RUSTSEC-2026-0724` (zbus header-flag cut-off), `RUSTSEC-2026-0740`
  (DoS: 1 MiB message → up to 3 GiB memory; invalid message cuts bus
  connection; panic on structure conversion), `RUSTSEC-2026-0741`
  (`zvariant 5.15.1` panic on `Structure` conversion).

## Upstream findings (verified 2026-12-31)

- `zbus >= 6.9.0` exists (published 2026-12-26), but **6.9.0 is itself
  vulnerable** to `RUSTSEC-2026-0740`. Fixed versions are `^5.19.2` and
  `>=6.10.0` (advisory patched list; fix PRs z-galaxy/zbus#2272/#2273).
  Bumping to 6.9.0 alone does **not** clear the advisory.
- `ksni 0.4.0` was published 2026-12-24 and **is** the zbus 6 port
  (`iovxw/ksni#48`, merged on `master` for the v0.4 milestone). Its
  normal dep is `zbus ^6` (`proxy`/`service`); `async-io` feature was
  **removed** — replaced by `zruntime` (runtime-agnostic) and `tokio`
  (default). `blocking` still exists.
- `ksni 0.4.0` has `rust_version = 1.89` (workspace edition 2024 is fine).
- `global-min-publish-age = "3 days"` is already set in `.cargo/config.toml`;
  `zbus 6.10.0` / `ksni 0.4.0` must satisfy it before a lock update
  (6.10.0 not yet published at research time — verify publish date).

## Migration plan (awaiting approval)

1. Bump workspace `zbus` to `>= 6.10.0` (verify 6.10.0 exists and is
   >= 3 days old under `global-min-publish-age`).
2. Bump `ksni` to `0.4.0`; replace `async-io` feature with `zruntime`
   (or `tokio` if the tray path prefers a concrete runtime — decide from
   `crates/split-gui/src/tray.rs` / `bridge.rs` usage).
3. Re-lock; confirm `zbus 5` / `zvariant 5` disappear from `Cargo.lock`.
4. Re-run: `cargo clippy -p split-gui --all-targets -D warnings`,
   `cargo test -p split-gui`, `cargo deny check advisories`,
   `cargo audit`. Only then delete the `0370/0371/0372` ignores in
   `deny.toml` and `.cargo/audit.toml` (per their own comment).
5. Re-verify tray behavior on real hardware (KWin / Hyprland) — ksni API
   changed (`blocking::Handle`, menu model); offscreen smoke does not
   prove it.

## Do not

- Do not bump `zbus` to 6.9.0 (still vulnerable).
- Do not add `RUSTSEC-2026-0724/0740/0741` to ignore lists — no upstream
  blocker justifies it; they are real DoS/panic advisories.
- Do not weaken any security bound to make the migration compile.
