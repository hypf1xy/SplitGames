// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Allow-list seccomp-bpf filter builder using `seccompiler = "0.5.0"`.
//!
//! Mismatched syscalls return `EPERM` (`SeccompAction::Errno(libc::EPERM as u32)`) so
//! unauthorized operations fail closed deterministically with `EPERM`.

use crate::error::SandboxError;
use seccompiler::{
    BpfProgram, SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter,
    SeccompRule, TargetArch,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Predefined allow-list profiles for SplitGames processes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SeccompProfileKind {
    /// Minimal allow-list for helper / Wasm-host / verification child processes.
    StrictWorker,
    /// Broader allow-list for game launcher slots (blocks admin/escape syscalls such as
    /// `ptrace`, `mount`, `bpf`, `kexec_load`, `init_module`, `setns`, `unshare`, `pivot_root`).
    GameLauncher,
}

/// Resolves the current compile/runtime target architecture for `seccompiler`.
pub fn current_target_arch() -> Result<TargetArch, SandboxError> {
    std::env::consts::ARCH
        .try_into()
        .map_err(|_| SandboxError::Seccomp(format!("unsupported seccomp arch: {}", std::env::consts::ARCH)))
}

/// Returns the default syscall allow-list for the given profile.
#[must_use]
pub fn default_allowlist(kind: SeccompProfileKind, arch: TargetArch) -> Vec<i64> {
    let mut syscalls = vec![
        // Basic memory, I/O, and lifecycle
        libc::SYS_read,
        libc::SYS_write,
        libc::SYS_close,
        libc::SYS_fstat,
        libc::SYS_newfstatat,
        libc::SYS_lseek,
        libc::SYS_pread64,
        libc::SYS_pwrite64,
        libc::SYS_readv,
        libc::SYS_writev,
        libc::SYS_mmap,
        libc::SYS_mprotect,
        libc::SYS_munmap,
        libc::SYS_brk,
        libc::SYS_mremap,
        libc::SYS_madvise,
        libc::SYS_rt_sigaction,
        libc::SYS_rt_sigprocmask,
        libc::SYS_rt_sigreturn,
        libc::SYS_sigaltstack,
        libc::SYS_ioctl,
        libc::SYS_fcntl,
        libc::SYS_flock,
        libc::SYS_fsync,
        libc::SYS_fdatasync,
        libc::SYS_dup,
        libc::SYS_dup3,
        libc::SYS_pipe2,
        libc::SYS_getdents64,
        libc::SYS_getcwd,
        libc::SYS_readlinkat,
        libc::SYS_openat,
        libc::SYS_openat2,
        libc::SYS_statx,
        libc::SYS_faccessat,
        libc::SYS_faccessat2,
        libc::SYS_ftruncate,
        libc::SYS_mkdirat,
        libc::SYS_unlinkat,
        libc::SYS_renameat2,
        libc::SYS_clock_gettime,
        libc::SYS_clock_getres,
        libc::SYS_clock_nanosleep,
        libc::SYS_nanosleep,
        libc::SYS_getpid,
        libc::SYS_gettid,
        libc::SYS_getppid,
        libc::SYS_getuid,
        libc::SYS_geteuid,
        libc::SYS_getgid,
        libc::SYS_getegid,
        libc::SYS_getrandom,
        libc::SYS_futex,
        libc::SYS_set_robust_list,
        libc::SYS_get_robust_list,
        libc::SYS_rseq,
        libc::SYS_sched_yield,
        libc::SYS_sched_getaffinity,
        libc::SYS_prlimit64,
        libc::SYS_exit,
        libc::SYS_exit_group,
        libc::SYS_restart_syscall,
        // Event/polling
        libc::SYS_ppoll,
        libc::SYS_pselect6,
        libc::SYS_epoll_create1,
        libc::SYS_epoll_ctl,
        libc::SYS_epoll_pwait,
        libc::SYS_eventfd2,
        libc::SYS_timerfd_create,
        libc::SYS_timerfd_settime,
        libc::SYS_timerfd_gettime,
        // Basic networking (Landlock handles port rules)
        libc::SYS_socket,
        libc::SYS_connect,
        libc::SYS_bind,
        libc::SYS_listen,
        libc::SYS_accept4,
        libc::SYS_sendto,
        libc::SYS_recvfrom,
        libc::SYS_sendmsg,
        libc::SYS_recvmsg,
        libc::SYS_shutdown,
        libc::SYS_getsockname,
        libc::SYS_getpeername,
        libc::SYS_getsockopt,
        libc::SYS_setsockopt,
        libc::SYS_socketpair,
    ];

    if matches!(kind, SeccompProfileKind::GameLauncher) {
        // `clone` is restricted by argument rules in `build_seccomp_filter`
        // (namespace-creation flags denied); `clone3` is omitted entirely so
        // its uninspectable flags struct cannot create namespaces.
        syscalls.extend_from_slice(&[
            libc::SYS_clone,
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_wait4,
            libc::SYS_waitid,
            libc::SYS_set_tid_address,
            libc::SYS_tgkill,
            libc::SYS_kill,
            libc::SYS_futex_waitv,
            libc::SYS_memfd_create,
            libc::SYS_fchmod,
            libc::SYS_fchmodat,
            libc::SYS_symlinkat,
            libc::SYS_linkat,
            libc::SYS_utimensat,
            libc::SYS_fstatfs,
            libc::SYS_statfs,
            libc::SYS_sched_setscheduler,
            libc::SYS_sched_getscheduler,
            libc::SYS_sched_getparam,
            libc::SYS_sched_setaffinity,
            libc::SYS_sysinfo,
            libc::SYS_uname,
            libc::SYS_umask,
            libc::SYS_chdir,
            libc::SYS_fchdir,
            libc::SYS_prctl,
            libc::SYS_getrusage,
            libc::SYS_sync_file_range,
            libc::SYS_fallocate,
            libc::SYS_sendfile,
            libc::SYS_copy_file_range,
            libc::SYS_splice,
            libc::SYS_getxattr,
            libc::SYS_lgetxattr,
            libc::SYS_fgetxattr,
            libc::SYS_setxattr,
            libc::SYS_fsetxattr,
            libc::SYS_listxattr,
            libc::SYS_flistxattr,
            libc::SYS_epoll_pwait2,
            libc::SYS_signalfd4,
            libc::SYS_pidfd_open,
            libc::SYS_pidfd_send_signal,
            libc::SYS_getpriority,
            libc::SYS_setpriority,
            libc::SYS_personality,
        ]);
    }

    // Runtime arch, not compile-time cfg: legacy syscall numbers below are
    // x86_64-only and must not leak into aarch64/riscv64 filters.
    if arch == TargetArch::x86_64 {
        syscalls.extend_from_slice(&[
            libc::SYS_open,
            libc::SYS_stat,
            libc::SYS_lstat,
            libc::SYS_access,
            libc::SYS_poll,
            libc::SYS_select,
            libc::SYS_readlink,
            libc::SYS_pipe,
            libc::SYS_dup2,
            libc::SYS_arch_prctl,
            libc::SYS_epoll_wait,
        ]);
    }

    let uniq: BTreeSet<i64> = syscalls.into_iter().collect();
    uniq.into_iter().collect()
}

fn single_rule(
    arg_index: u8,
    len: SeccompCmpArgLen,
    op: SeccompCmpOp,
    value: u64,
) -> Result<SeccompRule, SandboxError> {
    let cond = SeccompCondition::new(arg_index, len, op, value)
        .map_err(|e| SandboxError::Seccomp(format!("seccomp condition: {e}")))?;
    SeccompRule::new(vec![cond])
        .map_err(|e| SandboxError::Seccomp(format!("seccomp rule: {e}")))
}

/// Compiles an allow-list BPF program whose default mismatch action returns `EPERM`.
pub fn build_seccomp_filter(
    kind: SeccompProfileKind,
    arch: TargetArch,
    extra_allowed_syscalls: &[i64],
) -> Result<BpfProgram, SandboxError> {
    let mut rules: BTreeMap<i64, Vec<seccompiler::SeccompRule>> = BTreeMap::new();
    for nr in default_allowlist(kind, arch) {
        rules.insert(nr, Vec::new());
    }
    // Escape syscalls are never allowlistable via `extra_allowed_syscalls`.
    const DANGEROUS_EXTRA: &[i64] = &[
        libc::SYS_ptrace,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_bpf,
        libc::SYS_setns,
        libc::SYS_unshare,
        libc::SYS_pivot_root,
        libc::SYS_kexec_load,
        libc::SYS_kexec_file_load,
        libc::SYS_init_module,
        libc::SYS_finit_module,
        libc::SYS_perf_event_open,
        libc::SYS_open_by_handle_at,
        libc::SYS_io_uring_setup,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_clone3,
    ];
    for &nr in extra_allowed_syscalls {
        if nr < 0 || DANGEROUS_EXTRA.contains(&nr) {
            return Err(SandboxError::InvalidConfig(format!(
                "dangerous or invalid extra syscall number: {nr}"
            )));
        }
        rules.entry(nr).or_default();
    }
    if matches!(kind, SeccompProfileKind::GameLauncher) {
        // clone: deny namespace-creation flags (NEWNS/NEWUTS/NEWIPC/NEWUSER/
        // NEWPID/NEWNET/NEWCGROUP). MaskedEq(mask, 0) == flags & mask == 0.
        let new_mask: u64 = 0x1F02_0000;
        rules.insert(
            libc::SYS_clone,
            vec![single_rule(0, SeccompCmpArgLen::Qword, SeccompCmpOp::MaskedEq(new_mask), 0)?],
        );
        // prctl: only thread-name / no-new-privs operations.
        let mut prctl_rules = Vec::new();
        for v in [15_i64, 16, 38, 39] {
            prctl_rules.push(single_rule(
                0,
                SeccompCmpArgLen::Dword,
                SeccompCmpOp::Eq,
                u64::try_from(v).unwrap_or(0),
            )?);
        }
        rules.insert(libc::SYS_prctl, prctl_rules);
        // personality: deny ADDR_NO_RANDOMIZE (0x00400000).
        rules.insert(
            libc::SYS_personality,
            vec![single_rule(0, SeccompCmpArgLen::Dword, SeccompCmpOp::MaskedEq(0x0040_0000), 0)?],
        );
    }

    let filter = SeccompFilter::new(
        rules,
        SeccompAction::Errno(libc::EPERM as u32),
        SeccompAction::Allow,
        arch,
    )
    .map_err(|e| SandboxError::Seccomp(format!("filter build failed: {e}")))?;

    filter
        .try_into()
        .map_err(|e: seccompiler::BackendError| SandboxError::Seccomp(format!("BPF compile failed: {e}")))
}

/// Installs a compiled seccomp-bpf program onto the calling thread.
pub fn apply_seccomp_filter(program: &BpfProgram) -> Result<(), SandboxError> {
    seccompiler::apply_filter(program)
        .map_err(|e| SandboxError::Seccomp(format!("apply_filter failed: {e}")))
}

/// Installs a compiled seccomp-bpf program across all threads via `TSYNC`.
pub fn apply_seccomp_filter_all_threads(program: &BpfProgram) -> Result<(), SandboxError> {
    seccompiler::apply_filter_all_threads(program)
        .map_err(|e| SandboxError::Seccomp(format!("apply_filter_all_threads failed: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone3_is_dangerous_extra() {
        let arch = current_target_arch().expect("arch");
        assert!(build_seccomp_filter(
            SeccompProfileKind::GameLauncher,
            arch,
            &[libc::SYS_clone3],
        )
        .is_err());
    }
}
