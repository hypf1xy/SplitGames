---
trigger: glob
globs: "**/crates/split-core/src/ns/**, **/crates/split-core/src/sandbox.rs, **/crates/split-core/src/wrap.rs"
description: "Native Linux user/mount namespace, OverlayFS, pidfd, Landlock, and bwrap sandbox invariants."
---

# split-core::ns, sandbox.rs & wrap.rs Rules

- Never run allocator/stdio-heavy Rust code after `fork()` in a multithreaded process: spawn `splitgames __ns-helper <rpc_fd> <cfg_fd>` cleanly via `exec` (`outer.rs` -> `inner.rs`).
- Use `fs_safe.rs` (`openat2` with `RESOLVE_IN_ROOT | RESOLVE_NO_MAGICLINKS`, `O_PATH` handles, `O_NOFOLLOW` fallback) for every container path (`CVE-2026-87766`, `0711` home dir safety).
- Kernel `overlayfs` (`mount.rs`) MUST keep `userxattr,index=off,metacopy=off,nfs_export=off` (`OVERLAYFS_SAFE_OPTS`, `CVE-2026-143050`), reject FUSE upperdirs, probe `user.splitgames_probe`, and keep `fsopen` -> `fsconfig` -> `fsmount` -> `move_mount` inside the same userns (`CVE-2026-74619`), falling back to `fuse-overlayfs`.
- `pidfd.rs`: verify `info.mask & PIDFD_INFO_EXIT != 0` on `PIDFD_GET_INFO` and fall back to nonblocking `waitid(P_PIDFD, ..., WEXITED | WNOHANG | WNOWAIT)` (`CVE-2026-99839`).
- `landlock.rs`: keep `SPLIT_LANDLOCK` **opt-in** (default disabled). `LANDLOCK_SCOPE_ABSTRACT_UNIX_SOCKET` breaks abstract X11 sockets created outside the container by `gamescope`.
- `inner.rs`: capture caller `cwd` before `pivot_root`, clear ambient/inheritable caps before game `exec`, preserve `XDG_RUNTIME_DIR` when `isolate_dbus=false`, and register every mount/temp resource in LIFO `ReverseDropVec`.
- `proto.rs`: keep bounded framing (`64 KiB`, `16` SCM FDs, `2000ms` socket timeout) and duplicate-key rejection.
- `wrap.rs`: keep `env -- LD_PRELOAD=...` ordering (`--` before `NAME=VALUE`). `run/mod.rs` still mounts `fuse-overlayfs` directly; `wrap.rs` uses `RemoteNamespace` only when `SPLIT_SANDBOX_BACKEND` resolves to `Native` and `netns=false && net_backend!=pasta`.
