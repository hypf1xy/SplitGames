//! Optional opt-in Landlock LSM confinement (`ABI v6+` scope rules).
//!
//! IMPORTANT: `LANDLOCK_SCOPE_ABSTRACT_UNIX_SOCKET` blocks connections to abstract
//! X11 sockets (`@/tmp/.X11-unix/X*`) created outside the container by `gamescope`
//! / Xwayland, breaking X11 clients (`gpui-fast-linux`, Wine/Proton, Electron, etc.).
//! Therefore Landlock scoping is **opt-in** via `SPLIT_LANDLOCK`:
//! - unset / `"0"`: disabled (default; preserves X11/gamescope/Wine compatibility)
//! - `"signal"`: applies `LANDLOCK_SCOPE_SIGNAL` only
//! - `"1"` / `"strict"`: applies `LANDLOCK_SCOPE_ABSTRACT_UNIX_SOCKET | LANDLOCK_SCOPE_SIGNAL`

use std::io;

const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
const LANDLOCK_SCOPE_ABSTRACT_UNIX_SOCKET: u64 = 1 << 0;
const LANDLOCK_SCOPE_SIGNAL: u64 = 1 << 1;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct LandlockRulesetAttr {
    pub handled_access_fs: u64,
    pub handled_access_net: u64,
    pub scoped: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandlockMode {
    Disabled,
    SignalOnly,
    Strict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandlockOutcome {
    DisabledByDefault,
    DisabledByEnv,
    UnsupportedAbi(Option<u32>),
    Applied { abi: u32, scoped: u64 },
    FailedNonFatal(i32),
}

#[must_use]
pub fn parse_landlock_mode(raw: Option<&str>) -> LandlockMode {
    match raw.map(str::trim) {
        None | Some("") | Some("0") => LandlockMode::Disabled,
        Some(v) if v.eq_ignore_ascii_case("signal") => LandlockMode::SignalOnly,
        Some(v) if v == "1" || v.eq_ignore_ascii_case("strict") || v.eq_ignore_ascii_case("all") => {
            LandlockMode::Strict
        }
        Some(other) => {
            eprintln!("[split-ns] WARN: unknown SPLIT_LANDLOCK={other:?}; disabling Landlock");
            LandlockMode::Disabled
        }
    }
}

#[must_use]
pub fn query_abi_version() -> Option<u32> {
    let ver = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            std::ptr::null::<libc::c_void>(),
            0usize,
            LANDLOCK_CREATE_RULESET_VERSION as libc::c_uint,
        )
    };
    if ver > 0 {
        u32::try_from(ver).ok()
    } else {
        None
    }
}

/// Applies ABI v6+ Landlock scopes when explicitly opted in via `SPLIT_LANDLOCK`.
pub fn apply_best_effort() -> LandlockOutcome {
    let env_val = std::env::var("SPLIT_LANDLOCK").ok();
    let mode = parse_landlock_mode(env_val.as_deref());
    let scoped = match mode {
        LandlockMode::Disabled => {
            return if env_val.is_some() {
                LandlockOutcome::DisabledByEnv
            } else {
                LandlockOutcome::DisabledByDefault
            };
        }
        LandlockMode::SignalOnly => LANDLOCK_SCOPE_SIGNAL,
        LandlockMode::Strict => LANDLOCK_SCOPE_ABSTRACT_UNIX_SOCKET | LANDLOCK_SCOPE_SIGNAL,
    };
    let Some(abi) = query_abi_version() else {
        return LandlockOutcome::UnsupportedAbi(None);
    };
    if abi < 6 {
        return LandlockOutcome::UnsupportedAbi(Some(abi));
    }

    let attr = LandlockRulesetAttr {
        handled_access_fs: 0,
        handled_access_net: 0,
        scoped,
    };
    let ruleset_fd = unsafe {
        libc::syscall(
            libc::SYS_landlock_create_ruleset,
            &attr,
            std::mem::size_of::<LandlockRulesetAttr>(),
            0 as libc::c_uint,
        )
    };
    if ruleset_fd < 0 {
        return LandlockOutcome::FailedNonFatal(
            io::Error::last_os_error().raw_os_error().unwrap_or(libc::EINVAL),
        );
    }
    let fd_raw = ruleset_fd as libc::c_int;
    // SAFETY: ruleset_fd was just returned by landlock_create_ruleset as a fresh owned fd.
    let _fd_guard = unsafe {
        use std::os::fd::FromRawFd;
        std::os::fd::OwnedFd::from_raw_fd(fd_raw)
    };

    let nnp_rc = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
    if nnp_rc != 0 {
        let code = io::Error::last_os_error().raw_os_error().unwrap_or(libc::EPERM);
        return LandlockOutcome::FailedNonFatal(code);
    }

    let res = unsafe { libc::syscall(libc::SYS_landlock_restrict_self, fd_raw, 0 as libc::c_uint) };
    let err_code = if res != 0 {
        Some(io::Error::last_os_error().raw_os_error().unwrap_or(libc::EPERM))
    } else {
        None
    };

    match err_code {
        None => LandlockOutcome::Applied { abi, scoped },
        Some(code) => LandlockOutcome::FailedNonFatal(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn landlock_ruleset_attr_matches_kernel_abi_v6_size() {
        assert_eq!(std::mem::size_of::<LandlockRulesetAttr>(), 24);
    }

    #[test]
    fn landlock_mode_defaults_disabled_for_x11_compatibility() {
        assert_eq!(parse_landlock_mode(None), LandlockMode::Disabled);
        assert_eq!(parse_landlock_mode(Some("")), LandlockMode::Disabled);
        assert_eq!(parse_landlock_mode(Some("0")), LandlockMode::Disabled);
        assert_eq!(parse_landlock_mode(Some("signal")), LandlockMode::SignalOnly);
        assert_eq!(parse_landlock_mode(Some("1")), LandlockMode::Strict);
        assert_eq!(parse_landlock_mode(Some("strict")), LandlockMode::Strict);
    }
}
