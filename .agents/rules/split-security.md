---
trigger: glob
globs: "**/crates/split-trust/**, **/crates/split-sandbox/**, **/crates/split-handler-spec/**, **/crates/split-orchestrator/**, **/crates/split-wasm-host/**"
description: "Fail-closed trust, sandbox, handler-spec, orchestrator, and wasm-host security rules."
---

# split-security Rules

## split-trust
- `trust-policy.json` / `index.json` are fail-closed: `deny_unknown_fields`,
  HTTPS-only, SHA-256 digest pins, GitHub OIDC issuer pinned exactly.
- `san_regex` matching must be full-string: `\A(?:…)\z` plus exact
  `(0, san.len())` range. Reject `^.*$`-style patterns that match the empty
  string; add negative tests for alternation (`^foo|bar$`) and `(?m)`
  line-boundary bypasses.
- Sigstore verification is offline (`sigstore-verify` `default-features =
  false`, `aws-lc-rs` only, no `tuf`), full only: transparency log, SCT,
  and certificate chain always required; never use `skip_*_unsafe` escapes.

## split-sandbox
- XFS reflink only on kernel `>= 7.1.4` (`CVE-2026-64600` RefluXFS;
  `7.1.0..=7.1.3` still vulnerable) or an explicitly verified backport.
- `fuse-overlayfs >= 1.18.0` (`CVE-2026-52791`, `CVE-2026-77478`);
  `bwrap >= 0.12.0`, non-setuid (`CVE-2026-87766`). Kernel `overlayfs`
  options stay `userxattr,index=off,metacopy=off,nfs_export=off`.
- Landlock/seccomp profiles stay fail-closed; `$GAMEDIR` is strictly
  immutable and must not be overlapped by saves, scratch, work, or
  generated-config layers.

## split-handler-spec
- Spec types use `#[serde(deny_unknown_fields)]` and JSON Schema
  `additionalProperties: false`; preserve the public API and error codes.
- Recipe/plan validation must not weaken slug, path, or digest checks.

## split-orchestrator
- Session/IPC handling stays bounded (`MAX_LINE_BYTES`, `MAX_SEATS`);
  teardown rollback is idempotent and `DropGuard`-backed; do not add
  unbounded sleeps or unvalidated seat/session identifiers.

## split-wasm-host
- Hook execution is signed-only by default (`--allow-unsigned` is test-only),
  with memory/fuel/epoch budgets and alias-root path validation
  (`..`, absolute, and symlink rejection). Keep `wasm-hooks`
  feature-gated and fail-closed without it.
