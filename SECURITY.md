# Security policy

## Reporting a vulnerability

Do not open a public issue for security bugs involving `split-netexec`, `split-lan-relay`, sudoers rules, archive extraction, XML handling, or path validation. Use GitHub Private Vulnerability Reporting under the repository's Security tab (Report a vulnerability).

## Privilege boundaries

The desktop app (`split-gui-rs`), terminal UI (`split-tui`), and `split-cli` never invoke `sudo`. Elevated privileges are limited to the two systemd services (`split-net.service` and `split-lan-relay.service`) and the two commands listed in `system/etc/sudoers.d/split-net.example`:

```text
<YOUR_USER> ALL=(root) NOPASSWD: /usr/local/sbin/split-netexec
<YOUR_USER> ALL=(root) NOPASSWD: /usr/local/sbin/split-net-diag
```

Never grant passwordless `sudo` to scripts or binaries writable by unprivileged users. Install `/usr/local/sbin/` files owned by `root:root` with mode `0755`.

### `split-netexec`

`split-netexec` validates the slot argument (`1` to `4`), requires `SUDO_USER` and `SUDO_UID` (`>= 1000`, refusing `root`), and cross-checks both directly via `libc::getpwnam_r` and `libc::getpwuid_r` (avoiding `nix#2885`). While still root, it opens `/run/netns/split-p<slot>` with `O_RDONLY | O_CLOEXEC | O_NOFOLLOW`, verifies the descriptor is a regular file owned by root, and calls `setns(CLONE_NEWNET)`.

It then drops privileges in the order `initgroups`, `setgid`, `setuid`, and confirms real, effective, and saved IDs with `getresgid` and `getresuid`. Only after dropping privileges does it open the env JSON file with `O_RDONLY | O_CLOEXEC | O_NOFOLLOW | O_NONBLOCK`, verify it is a regular file owned by the caller within a 1 MiB cap, and parse it with `serde_json` (`>= 1.0.157`).

The inherited environment is cleared before executing the target command (`env_clear()`). When `SPLIT_WATCH_PID` is set, `split-netexec` opens the watched PID with `pidfd_open` before spawning, isolates the child in its own session (`setsid`), monitors both PIDs and a `signalfd`, sends `killpg(SIGTERM)` on shutdown, waits up to 6 seconds, and follows with `killpg(SIGKILL)` if processes remain.

### `split-lan-relay`

`split-lan-relay` runs under systemd `Type=notify` with `system/etc/systemd/system/split-lan-relay.service.d/hardening.conf`, which sets `NoNewPrivileges=yes`, `CapabilityBoundingSet=CAP_NET_RAW CAP_SYS_ADMIN`, `ProtectSystem=strict`, `ProtectHome=yes`, `PrivateTmp=yes`, `PrivateDevices=yes`, `ProtectKernelModules=yes`, `ProtectKernelTunables=yes`, `ProtectKernelLogs=yes`, `ProtectControlGroups=yes`, `ProtectClock=yes`, `ProtectHostname=yes`, `LockPersonality=yes`, `MemoryDenyWriteExecute=yes`, `RestrictRealtime=yes`, `RestrictSUIDSGID=yes`, `RestrictAddressFamilies=AF_UNIX AF_INET AF_PACKET`, `RestrictNamespaces=net`, `SystemCallArchitectures=native`, and `UMask=0077`. This yields a `systemd-analyze security` exposure score of `4.0 OK`.

It opens `/proc/self/ns/net` without `O_NOFOLLOW` (because it is a procfs magic link), checks each `/run/netns/split-p1..p4` with `O_NOFOLLOW` and `fstat` (regular file owned by root), attaches a 17-instruction classic BPF filter (`SO_ATTACH_FILTER`) to each `lo` `AF_PACKET` socket, and locks the filter with `SO_LOCK_FILTER`. It drops IPv4 fragments (`0x3fff`), source echoes from `127.0.0.11..14`, and destination noise ports (`53, 67, 68, 123, 137, 138, 1900, 5353, 5355`).

## Input and archive safety

Game slugs are restricted to `[A-Za-z0-9._-]+`, rejecting `..` and leading `.` or `-`. ZIP and tar extraction reject path traversal, symlinks, and SUID/SGID entries (`zip >= 9.9` addresses RUSTSEC-2026-0367, RUSTSEC-2026-0368, and RUSTSEC-2026-0547; `tar >= 0.4.46` addresses CVE-2026-33055 and CVE-2026-33056). XML patching rejects `DOCTYPE` and `ENTITY` declarations (`quick-xml >= 0.42` addresses RUSTSEC-2026-0194 and RUSTSEC-2026-0195).

Config writes use atomic temp file creation and rename. Remote dependency downloads use HTTPS only (`reqwest 0.13`) and support SHA256 verification. Imported recipes strip shell hooks unless `--keep-hooks` is passed explicitly. The `split-remote` MJPEG preview binds to loopback by default and checks tokens with `subtle::ConstantTimeEq`.

## Host bridge netfiltering (`split-net-setup`)

`split-net-setup` temporarily sets `net.bridge.bridge-nf-call-iptables=0` globally while managing the virtual LAN bridge and attempts to restore the previous value during teardown. While active, host bridge netfiltering is bypassed, which affects Docker features such as `--icc=false` and `--userland-proxy=false`.

## Dependency audits

As of December 26, 2026, `cargo audit 0.23.0` reports zero vulnerabilities across 467 crate dependencies (1691 advisories checked), including `serde_json 1.0.157` (RUSTSEC-2026-0650), `serde-saphyr 3.1.0`, `zbus 6.8.0`, `quick-xml 0.43.0`, `zip 9.10.1`, and `rustix 1.1.7`.

GitHub Actions workflows pin third-party actions to full commit SHAs (updated weekly by Dependabot) and attach Sigstore/SLSA build provenance attestations (`actions/attest-build-provenance`) to tagged releases.

`.cargo/audit.toml` temporarily ignores three `unmaintained` advisories: `RUSTSEC-2026-0370` (`zvariant`), `RUSTSEC-2026-0371` (`zbus_names`), and `RUSTSEC-2026-0372` (`zvariant_derive`). Those crates were merged into `zbus 6.0` and are pulled in only by `ksni 0.3.9` (which still uses `zbus 5`). None of the three describe an exploitable vulnerability; remove `.cargo/audit.toml` once `ksni` updates to `zbus 6`.

## Repository hygiene

Do not commit game files, save directories, `.dll`/`.so` binaries, local IP logs, personal home directory paths, or generated files such as `.qmlls.ini`.

## Handler v2 threat model

The Handler v2 architecture (`docs/specs/SplitGames-Handler-Rework.md`, constrained by `docs/specs/DECISIONS.md`) enforces defense-in-depth across declarative recipes, package verification, overlay mounts, and optional Wasm plugins:

- **Wasm runtime isolation (`CVE-2026-147383`, `CVE-2026-156164`, `CVE-2026-156168`):** Any Wasm hook (`split-wasm-host`) must require `wasmtime >= 52.0.1` (fixing GC root and bounds vulnerabilities) and run in a dedicated child process confined with `bwrap`, `landlock >= 0.4`, and `seccompiler >= 0.5`. Standard `wasi:filesystem`, `wasi:sockets`, and `wasi:http` imports are denied by default; linear memory is capped at `64 MiB` with CPU fuel/epoch interrupts, `rel-path` traversal outside declared alias roots is rejected with `host-error::policy-denied`, and unsigned `.wasm` plugins are blocked by default. Static import (`split-import`) uses `oxc_parser` AST inspection only and never executes JavaScript.
- **Package & signature verification (`RUSTSEC-2026-0620`, `GHSA-2j42-fv92-333f`):** `.sgh` (`tar.zst`) bundles cap decompressed size (`64 MiB`), reject path traversal, symlink escapes, and executable binaries (`.dll`, `.exe`, `.so`, `.bat`, `.sh`, `.ps1`). Author/hub Ed25519 signatures must use `ed25519-dalek >= 3.0.0` with `verify_strict()` (rejecting small-order keys) alongside `curve25519-dalek >= 5.1.0` (`RUSTSEC-2026-0620` AVX-512 arithmetic fix). Phase 5 Sigstore Bundle v0.3 verification must use `sigstore-verify >= 0.17.0` or offline `trustbase-sigstore` (`tinysig`) with caller-supplied `not_after` and explicit `trust-policy.json` (`oidc_issuer` + `san_regex`); vulnerable `0.8.x` releases (`GHSA-2j42-fv92-333f` / October 2026 Trail of Bits audit) are prohibited.
- **External emulator & mod supply chain (`Detanup01/gbe_fork#654`):** Recipes and `.sgh` archives must never embed third-party binaries or proprietary DLLs (e.g., `Lossless.dll`, `steam_api*.dll`). Open-source emulators and mods are resolved exclusively via `recipe.lock` over HTTPS with mandatory `sha256`, `size_bytes`, and `extract_only` allow-lists into read-only Layer 1 cache, leaving the original game directory (`Layer 0`) unmodified.
- **OverlayFS & VFS boundaries (`CVE-2026-52791`, `CVE-2026-77478`):** When kernel unprivileged `overlayfs` or CoW reflink is unavailable, `split-doctor` requires `fuse-overlayfs >= 1.18`. Generated configs (`Layer 3`) are separated from persistent player saves (`Layer 4`) and merged via owned-key 3-way updates so updates cannot shadow or corrupt user saves.
- **MCP server & dependency hygiene (`RUSTSEC-2026-0543`):** `split-mcp` must enable `rmcp` with `default-features = false` so unmaintained `chrono` (`RUSTSEC-2026-0543`) is excluded in favor of `jiff`/`time`, bind strictly to local `stdio` with a `1 MiB` message cap, and disable remote `$ref` network resolution (SSRF protection).
