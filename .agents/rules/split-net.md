---
trigger: glob
globs: "**/crates/split-net/**, **/system/**"
description: "Root privilege boundary, cBPF filter, and systemd hardening rules for split-net and system scripts."
---

# split-net & system/ Rules

## `split-netexec`
- Validate slot strictly as `1|2|3|4`; require `SUDO_USER` + `SUDO_UID >= 1000` (refuse `root`).
- Cross-check caller via direct `libc::getpwnam_r` / `libc::getpwuid_r` (`nix#2885`). Do not switch back to `nix::unistd::User`.
- Open `/run/netns/split-p<slot>` with `O_RDONLY | O_CLOEXEC | O_NOFOLLOW`, verify regular file owned by `uid 0`, call `setns(CLONE_NEWNET)` while root.
- Drop privileges in strict order: `initgroups` -> `setgid` -> `setuid`, then assert real/effective/saved IDs via `getresgid`/`getresuid`.
- Only after dropping privileges: open `env_fp` with `O_NOFOLLOW | O_NONBLOCK`, enforce owner == caller and `<= 1 MiB`, parse, immediately unlink.
- Clear inherited env (`env_clear()`), close extra FDs (`close_range` + `CLOSE_RANGE_CLOEXEC` fallback), keep `pre_exec` strictly async-signal-safe.

## `split-lan-relay`
- Open `/proc/self/ns/net` without `O_NOFOLLOW` (kernel magic link); open `/run/netns/split-p*` with `O_NOFOLLOW` and verify regular file owned by `uid 0`.
- Preserve the 17-instruction classic BPF filter (`SO_ATTACH_FILTER` + `SO_LOCK_FILTER` warning on failure) and keep its parity test green.
- Drop IPv4 fragments (`0x3fff`), source echoes from `127.0.0.11..14`, and destination `NOISE_PORTS` (`53,67,68,123,137,138,1900,5353,5355`).
- Status socket (`/run/split-lan-relay/status.sock`): `RuntimeDirectory=split-lan-relay`, refuse non-socket/symlink, `fchmod 0660` after `fchown` to the `splitgames` group when it exists, otherwise root-only `0600` (runs under `UMask=0077`).
- Preserve `Type=notify` (`READY=1`, `STATUS=active (N/4 slots)`, `STOPPING=1`).

## System scripts & hardening
- `system/sbin/split-net-setup` toggles host-global `net.bridge.bridge-nf-call-iptables=0` and restores on teardown; preserve the Docker (`--icc=false`) warning.
- Keep `hardening.conf` strict and `system/etc/sudoers.d/split-net.example` pinned (`split-net-diag ""`).
- Verify with `cargo test --locked -p split-net` and `shellcheck -S warning system/sbin/split-net-setup system/sbin/split-net-diag`.
