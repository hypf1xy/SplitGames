// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Hardened `bubblewrap` (`bwrap >= 0.12.0`, non-setuid) command builder.
//!
//! Enforces `CVE-2026-87766` (minimum `bwrap 0.12.0`, setuid rejected), `hide_unassigned_hidraw`,
//! `/dev/input` tmpfs whitelist, D-Bus/systemd socket masking, and hiding of `~/.ssh` and other
//! sensitive `$HOME` paths. `bwrap` is always invoked as an external `std::process::Command`.

use crate::error::SandboxError;
use crate::vfs::{normalize_for_overlap_check, parse_semver_triplet};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

/// Minimum patched `bubblewrap` version (`CVE-2026-87766`, CVSS 8.8).
pub const MIN_SAFE_BWRAP_VERSION: (u32, u32, u32) = (0, 12, 0);

pub const SYSTEM_DBUS_SOCKET: &str = "/run/dbus/system_bus_socket";
pub const SYSTEMD_PRIVATE_SOCKET: &str = "/run/systemd/private";
pub const UINPUT_DEV: &str = "/dev/uinput";

/// Blocked runtime entries, keyed on the first path component as a *string*
/// prefix (Path::starts_with only matches whole components, so
/// `gpg-agent.ssh` / `wayland-0` would slip past a component check).
pub fn is_blocked_runtime_entry(rel: &Path) -> bool {
    let Some(first) = rel.components().next().and_then(|c| c.as_os_str().to_str()) else {
        return true;
    };
    matches!(first, "bus" | "systemd" | "at-spi" | "gnupg" | "keyring" | "p11-kit" | "gcr")
        || first.starts_with("gpg-agent")
        || first.starts_with("ssh-agent")
        || first.starts_with("wayland")
        || first.starts_with("hyprland")
        || first.starts_with("niri")
        || first.starts_with("sway")
}

/// Sensitive paths under `$HOME` masked inside the sandbox by default.
pub const SENSITIVE_HOME_REL_PATHS: &[(&str, bool)] = &[
    (".ssh", true),
    (".gnupg", true),
    (".aws", true),
    (".kube", true),
    (".config/gcloud", true),
    (".config/gh", true),
    (".config/1Password", true),
    (".config/Bitwarden", true),
    (".local/share/keyrings", true),
    (".local/share/kwalletd", true),
    (".password-store", true),
    (".docker", true),
    (".mozilla", true),
    (".config/google-chrome", true),
    (".config/chromium", true),
    (".config/BraveSoftware", true),
    (".netrc", false),
    (".npmrc", false),
    (".cargo/credentials.toml", false),
];

/// Controls whether sensitive `$HOME` masking emits all declared paths or only existing host paths.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SensitiveHomeMode {
    /// Emit masking args for every entry in `SENSITIVE_HOME_REL_PATHS` (deterministic pure plans).
    #[default]
    Declared,
    /// Emit masking args only for paths that currently exist on the host filesystem.
    ExistingOnly,
}

/// Result of probing an external `bwrap` binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BwrapProbe {
    pub path: PathBuf,
    pub version: Option<String>,
    pub is_setuid: Option<bool>,
}

/// Optional `bwrap` native overlay spec (`--overlay-src` + `--overlay` / `--tmp-overlay`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BwrapOverlaySpec {
    pub lowers: Vec<PathBuf>,
    pub upper_rw: Option<PathBuf>,
    pub work_dir: Option<PathBuf>,
    pub dest: PathBuf,
}

/// Configuration for building a hardened `bwrap` invocation.
#[derive(Debug, Clone)]
pub struct BwrapConfig {
    pub slot_id: u8,
    pub home_dir: PathBuf,
    pub runtime_dir: PathBuf,
    pub game_dir_ro: Option<PathBuf>,
    pub extra_ro_binds: Vec<PathBuf>,
    pub rw_binds: Vec<PathBuf>,
    pub hide_unassigned_hidraw: bool,
    pub assigned_hidraw_nodes: Vec<PathBuf>,
    pub all_hidraw_nodes: Vec<PathBuf>,
    pub assigned_input_nodes: Vec<PathBuf>,
    pub allowed_runtime_sockets: Vec<PathBuf>,
    pub x11_socket_num: Option<u32>,
    pub unshare_net: bool,
    pub unshare_pid: bool,
    pub unshare_ipc: bool,
    pub mask_system_sockets: bool,
    pub mask_uinput: bool,
    pub hide_sensitive_home: bool,
    pub sensitive_home_mode: SensitiveHomeMode,
    pub extra_hidden_home_paths: Vec<PathBuf>,
    pub overlay: Option<BwrapOverlaySpec>,
    pub chdir: Option<PathBuf>,
    pub env: BTreeMap<String, String>,
    pub unset_env: Vec<String>,
    pub sync_fd: Option<i32>,
    pub info_fd: Option<i32>,
    pub command: Vec<String>,
}

impl BwrapConfig {
    #[must_use]
    pub fn new(slot_id: u8, home_dir: PathBuf, runtime_dir: PathBuf) -> Self {
        Self {
            slot_id,
            home_dir,
            runtime_dir,
            game_dir_ro: None,
            extra_ro_binds: Vec::new(),
            rw_binds: Vec::new(),
            hide_unassigned_hidraw: true,
            assigned_hidraw_nodes: Vec::new(),
            all_hidraw_nodes: Vec::new(),
            assigned_input_nodes: Vec::new(),
            allowed_runtime_sockets: Vec::new(),
            x11_socket_num: None,
            unshare_net: false,
            unshare_pid: true,
            unshare_ipc: false,
            mask_system_sockets: true,
            mask_uinput: true,
            hide_sensitive_home: true,
            sensitive_home_mode: SensitiveHomeMode::Declared,
            extra_hidden_home_paths: Vec::new(),
            overlay: None,
            chdir: None,
            env: BTreeMap::new(),
            unset_env: Vec::new(),
            sync_fd: None,
            info_fd: None,
            command: Vec::new(),
        }
    }
}

/// Pure, side-effect-free `bwrap` execution plan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BwrapPlan {
    pub args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub unset_env: Vec<String>,
    pub masked_hidraw: Vec<String>,
    pub hidden_home_paths: Vec<String>,
}

/// Probes an external `bwrap` executable's version and setuid bit.
#[must_use]
pub fn probe_bwrap(bin: &Path) -> Option<BwrapProbe> {
    // Canonicalize first and only trust system-owned locations; the
    // canonical path (not the caller's spelling) is probed and returned.
    if !bin.is_absolute() {
        return None;
    }
    let canon = fs::canonicalize(bin).ok()?;
    let parent = canon.parent()?;
    if !matches!(
        parent.as_os_str().to_str(),
        Some("/usr/bin") | Some("/usr/local/bin") | Some("/bin") | Some("/sbin")
    ) {
        return None;
    }
    let meta = fs::metadata(&canon).ok()?;
    if !meta.is_file() {
        return None;
    }
    // Parent must be root-owned and not group/world-writable, so a
    // non-root attacker cannot swap the probed binary before use.
    {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        // Linux O_NOFOLLOW|O_DIRECTORY|O_CLOEXEC (no nix dep in this crate).
        let Ok(dir_file) = fs::OpenOptions::new()
            .read(true)
            .custom_flags(0x200000 | 0x100000 | 0x800000)
            .open(parent)
        else {
            return None;
        };
        let dmeta = dir_file.metadata().ok()?;
        if dmeta.uid() != 0 || (dmeta.mode() & 0o022) != 0 || !dmeta.is_dir() {
            return None;
        }
    }
    let is_setuid = Some((meta.permissions().mode() & 0o4000) != 0);
    let out = Command::new(&canon)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    let version = if out.status.success() {
        let txt = String::from_utf8_lossy(&out.stdout);
        parse_semver_triplet(&txt).map(|(a, b, c)| format!("{a}.{b}.{c}"))
    } else {
        None
    };
    Some(BwrapProbe {
        path: canon,
        version,
        is_setuid,
    })
}

/// Enforces `bwrap >= 0.12.0` (`CVE-2026-87766`) and rejects setuid-root `bwrap`.
pub fn validate_bwrap_binary(probe: &BwrapProbe) -> Result<(u32, u32, u32), SandboxError> {
    if probe.is_setuid == Some(true) {
        return Err(SandboxError::CapabilityDenied(format!(
            "refusing setuid-root bwrap at {} (requires unprivileged userns without setuid bit)",
            probe.path.display()
        )));
    }
    let raw = probe.version.as_deref().ok_or_else(|| {
        SandboxError::DependencyMissing(format!(
            "bwrap version could not be determined at {} (requires >= 0.12.0 for CVE-2026-87766)",
            probe.path.display()
        ))
    })?;
    let parsed = parse_semver_triplet(raw).ok_or_else(|| {
        SandboxError::InvalidConfig(format!(
            "invalid bwrap version string `{raw}` (requires >= 0.12.0 for CVE-2026-87766)"
        ))
    })?;
    if parsed < MIN_SAFE_BWRAP_VERSION {
        return Err(SandboxError::CapabilityDenied(format!(
            "bwrap {}.{}.{} < 0.12.0 is vulnerable to CVE-2026-87766 (CVSS 8.8); upgrade to >= 0.12.0",
            parsed.0, parsed.1, parsed.2
        )));
    }
    Ok(parsed)
}

/// Builds a deterministic, validated `bwrap` plan without performing OS mounts.
pub fn build_bwrap_plan(cfg: &BwrapConfig) -> Result<BwrapPlan, SandboxError> {
    if !(1..=16).contains(&cfg.slot_id) {
        return Err(SandboxError::InvalidConfig(format!(
            "invalid slot_id {}; expected 1..=16",
            cfg.slot_id
        )));
    }
    let home_s = validate_abs_path(&cfg.home_dir, "home_dir")?;
    let rt_s = validate_abs_path(&cfg.runtime_dir, "runtime_dir")?;

    // Always bind the host root read-only and create a minimal /dev
    // tmpfs; only explicitly assigned input/hidraw nodes are then
    // re-bound with --dev-bind below. A writable `--dev-bind / /` would
    // expose the whole host /dev tree (hotplug /dev/hidraw*, /dev/dri)
    // to every slot.
    let mut args = vec![
        "--die-with-parent".to_owned(),
        "--new-session".to_owned(),
        "--ro-bind".to_owned(),
        "/".to_owned(),
        "/".to_owned(),
        "--dev".to_owned(),
        "/dev".to_owned(),
    ];

    if let Some(fd) = cfg.sync_fd {
        if fd < 3 {
            return Err(SandboxError::InvalidConfig(format!("invalid sync_fd {fd}")));
        }
        args.extend(["--sync-fd".to_owned(), fd.to_string()]);
    }
    if let Some(fd) = cfg.info_fd {
        if fd < 3 || cfg.sync_fd == Some(fd) {
            return Err(SandboxError::InvalidConfig(format!("invalid info_fd {fd}")));
        }
        args.extend(["--info-fd".to_owned(), fd.to_string()]);
    }

    if cfg.unshare_pid {
        args.push("--unshare-pid".to_owned());
    }
    if cfg.unshare_net {
        args.push("--unshare-net".to_owned());
    }
    if cfg.unshare_ipc {
        args.push("--unshare-ipc".to_owned());
    }

    if let Some(ref game_ro) = cfg.game_dir_ro {
        let g = validate_abs_path(game_ro, "game_dir_ro")?;
        args.extend(["--ro-bind".to_owned(), g.clone(), g]);
    }
    for (i, ro) in cfg.extra_ro_binds.iter().enumerate() {
        let p = validate_abs_path(ro, &format!("extra_ro_binds[{i}]"))?;
        args.extend(["--ro-bind".to_owned(), p.clone(), p]);
    }
    for (i, rw) in cfg.rw_binds.iter().enumerate() {
        let p = validate_abs_path(rw, &format!("rw_binds[{i}]"))?;
        if let Some(ref game_ro) = cfg.game_dir_ro
            && {
                let g = normalize_for_overlap_check(game_ro);
                let c = normalize_for_overlap_check(rw);
                c == g || c.starts_with(&g) || g.starts_with(&c)
            }
        {
            return Err(SandboxError::CapabilityDenied(format!(
                "refusing writable bind `{p}` overlapping read-only $GAMEDIR ({})",
                game_ro.display()
            )));
        }
        args.extend(["--bind".to_owned(), p.clone(), p]);
    }

    if let Some(ref ovl) = cfg.overlay {
        if ovl.lowers.is_empty() {
            return Err(SandboxError::InvalidConfig(
                "overlay.lowers must contain at least one directory".to_owned(),
            ));
        }
        for lower in &ovl.lowers {
            let ls = validate_abs_path(lower, "overlay.lowers")?;
            args.extend(["--overlay-src".to_owned(), ls]);
        }
        let dest_s = validate_abs_path(&ovl.dest, "overlay.dest")?;
        match (&ovl.upper_rw, &ovl.work_dir) {
            (Some(up), Some(wk)) => {
                let up_s = validate_abs_path(up, "overlay.upper_rw")?;
                let wk_s = validate_abs_path(wk, "overlay.work_dir")?;
                if let Some(ref game_ro) = cfg.game_dir_ro
                    && {
                        let g = normalize_for_overlap_check(game_ro);
                        let up_n = normalize_for_overlap_check(up);
                        let wk_n = normalize_for_overlap_check(wk);
                        up_n.starts_with(&g) || g.starts_with(&up_n)
                            || wk_n.starts_with(&g) || g.starts_with(&wk_n)
                    }
                {
                    return Err(SandboxError::CapabilityDenied(
                        "overlay upper/work must never reside inside $GAMEDIR".to_owned(),
                    ));
                }
                args.extend(["--overlay".to_owned(), up_s, wk_s, dest_s]);
            }
            (None, None) => {
                args.extend(["--tmp-overlay".to_owned(), dest_s]);
            }
            _ => {
                return Err(SandboxError::InvalidConfig(
                    "overlay.upper_rw and overlay.work_dir must be specified together".to_owned(),
                ));
            }
        }
    }

    // Isolate /tmp while optionally preserving only the assigned gamescope X11 socket.
    args.extend(["--tmpfs".to_owned(), "/tmp".to_owned()]);
    if let Some(dnum) = cfg.x11_socket_num {
        let xsock = format!("/tmp/.X11-unix/X{dnum}");
        args.extend([
            "--dir".to_owned(),
            "/tmp/.X11-unix".to_owned(),
            "--ro-bind".to_owned(),
            xsock.clone(),
            xsock,
        ]);
    }

    // Isolate XDG_RUNTIME_DIR and only re-bind explicitly allowed sockets.
    args.extend(["--tmpfs".to_owned(), rt_s.clone()]);
    let mut seen_socks = BTreeSet::new();
    for sock in &cfg.allowed_runtime_sockets {
        let sock_s = validate_abs_path(sock, "allowed_runtime_sockets")?;
        let rel = sock.strip_prefix(&cfg.runtime_dir).map_err(|_| {
            SandboxError::CapabilityDenied(format!("runtime socket outside runtime_dir: {sock_s}"))
        })?;
        if rel.as_os_str().is_empty() || is_blocked_runtime_entry(rel) {
            return Err(SandboxError::CapabilityDenied(format!(
                "forbidden host runtime socket requested: {sock_s}"
            )));
        }
        if seen_socks.insert(sock_s.clone()) {
            args.extend(["--bind".to_owned(), sock_s.clone(), sock_s]);
        }
    }

    if cfg.mask_system_sockets {
        for sys in [SYSTEM_DBUS_SOCKET, SYSTEMD_PRIVATE_SOCKET] {
            args.extend(["--ro-bind".to_owned(), "/dev/null".to_owned(), sys.to_owned()]);
        }
    }

    // Mask sensitive $HOME paths (`~/.ssh`, keyrings, cloud creds, browser profiles).
    let mut hidden_home_paths = Vec::new();
    if cfg.hide_sensitive_home {
        for &(rel, is_dir) in SENSITIVE_HOME_REL_PATHS {
            let full = cfg.home_dir.join(rel);
            let exists = fs::symlink_metadata(&full).is_ok();
            if cfg.sensitive_home_mode == SensitiveHomeMode::ExistingOnly && !exists {
                continue;
            }
            let full_s = validate_abs_path(&full, "sensitive_home")?;
            // Follow symlinks: a symlinked ~/.ssh dir must get --tmpfs,
            // not a /dev/null bind over the link itself.
            let actual_is_dir = if exists {
                fs::metadata(&full).map(|m| m.is_dir()).unwrap_or(is_dir)
            } else {
                is_dir
            };
            if actual_is_dir {
                args.extend(["--tmpfs".to_owned(), full_s.clone()]);
            } else {
                args.extend(["--ro-bind".to_owned(), "/dev/null".to_owned(), full_s.clone()]);
            }
            hidden_home_paths.push(full_s);
        }
    }
    for extra in &cfg.extra_hidden_home_paths {
        let extra_s = validate_abs_path(extra, "extra_hidden_home_paths")?;
        if !extra.starts_with(&cfg.home_dir) {
            return Err(SandboxError::InvalidConfig(format!(
                "extra_hidden_home_paths entry `{extra_s}` must lie inside home_dir `{home_s}`"
            )));
        }
        let is_dir = fs::metadata(extra).map(|m| m.is_dir()).unwrap_or(true);
        if is_dir {
            args.extend(["--tmpfs".to_owned(), extra_s.clone()]);
        } else {
            args.extend(["--ro-bind".to_owned(), "/dev/null".to_owned(), extra_s.clone()]);
        }
        hidden_home_paths.push(extra_s);
    }

    // Replace /dev/input with an explicit tmpfs whitelist.
    args.extend(["--tmpfs".to_owned(), "/dev/input".to_owned()]);
    let mut seen_inputs = BTreeSet::new();
    for node in &cfg.assigned_input_nodes {
        let s = validate_abs_path(node, "assigned_input_nodes")?;
        if s == UINPUT_DEV || !node.starts_with("/dev/input") {
            return Err(SandboxError::CapabilityDenied(format!(
                "forbidden input device requested: {s}"
            )));
        }
        let fname = node.file_name().and_then(|f| f.to_str()).unwrap_or("");
        if !(fname.starts_with("event") || fname.starts_with("js")) {
            return Err(SandboxError::InvalidConfig(format!(
                "unsupported /dev/input node: {s}"
            )));
        }
        if seen_inputs.insert(s.clone()) {
            args.extend(["--dev-bind".to_owned(), s.clone(), s]);
        }
    }

    if cfg.mask_uinput {
        args.extend([
            "--ro-bind".to_owned(),
            "/dev/null".to_owned(),
            UINPUT_DEV.to_owned(),
        ]);
    }

    // Hidraw masking (`hide_unassigned_hidraw`).
    let mut allowed_hidraw = BTreeSet::new();
    for h in &cfg.assigned_hidraw_nodes {
        let s = validate_abs_path(h, "assigned_hidraw_nodes")?;
        if !is_valid_hidraw_path(&s) {
            return Err(SandboxError::CapabilityDenied(format!(
                "invalid hidraw device path: {s}"
            )));
        }
        allowed_hidraw.insert(s.clone());
        args.extend(["--dev-bind".to_owned(), s.clone(), s]);
    }

    let mut masked_hidraw = Vec::new();
    if cfg.hide_unassigned_hidraw {
        let mut enumerated: Vec<PathBuf> = cfg.all_hidraw_nodes.clone();
        enumerated.extend(discover_host_hidraw_nodes());
        for h in &enumerated {
            let s = validate_abs_path(h, "all_hidraw_nodes")?;
            if !is_valid_hidraw_path(&s) {
                return Err(SandboxError::CapabilityDenied(format!(
                    "invalid hidraw device path: {s}"
                )));
            }
            if !allowed_hidraw.contains(&s) && !masked_hidraw.contains(&s) {
                args.extend(["--ro-bind".to_owned(), "/dev/null".to_owned(), s.clone()]);
                masked_hidraw.push(s);
            }
        }
    }

    if let Some(ref chdir) = cfg.chdir {
        let c = validate_abs_path(chdir, "chdir")?;
        args.extend(["--chdir".to_owned(), c]);
    }

    let mut env = cfg.env.clone();
    env.entry("XDG_RUNTIME_DIR".to_owned()).or_insert(rt_s);
    for (k, v) in &env {
        if k.is_empty() || k.contains('\0') || k.contains('=') || v.contains('\0') {
            return Err(SandboxError::InvalidConfig(format!("invalid env entry `{k}`")));
        }
        args.extend(["--setenv".to_owned(), k.clone(), v.clone()]);
    }

    let mut unset_env = vec![
        "DBUS_SESSION_BUS_ADDRESS".to_owned(),
        "DBUS_SESSION_BUS_PID".to_owned(),
        "SYSTEMD_EXEC_PID".to_owned(),
        "INVOCATION_ID".to_owned(),
        "MANAGERPID".to_owned(),
    ];
    for extra in &cfg.unset_env {
        if !unset_env.contains(extra) {
            unset_env.push(extra.clone());
        }
    }
    for key in &unset_env {
        if key.is_empty() || key.contains('\0') || key.contains('=') {
            return Err(SandboxError::InvalidConfig(format!(
                "invalid unset_env key `{key}`"
            )));
        }
        args.extend(["--unsetenv".to_owned(), key.clone()]);
    }

    if !cfg.command.is_empty() {
        args.push("--".to_owned());
        for part in &cfg.command {
            if part.contains('\0') {
                return Err(SandboxError::InvalidConfig(
                    "command argument contains NUL byte".to_owned(),
                ));
            }
            args.push(part.clone());
        }
    }

    if args.iter().any(String::is_empty) {
        return Err(SandboxError::InvalidConfig(
            "refusing empty bwrap argument".to_owned(),
        ));
    }

    Ok(BwrapPlan {
        args,
        env,
        unset_env,
        masked_hidraw,
        hidden_home_paths,
    })
}

/// Converts a validated `BwrapPlan` into an external `std::process::Command`.
pub fn build_bwrap_command(bwrap_bin: &Path, plan: &BwrapPlan) -> Result<Command, SandboxError> {
    let probe = probe_bwrap(bwrap_bin).ok_or_else(|| {
        SandboxError::DependencyMissing(format!(
            "bwrap binary not found or inaccessible at {}",
            bwrap_bin.display()
        ))
    })?;
    validate_bwrap_binary(&probe)?;
    let mut cmd = Command::new(&probe.path);
    cmd.args(&plan.args);
    Ok(cmd)
}

fn validate_abs_path(path: &Path, field: &str) -> Result<String, SandboxError> {
    let s = path
        .to_str()
        .ok_or_else(|| SandboxError::InvalidConfig(format!("{field} is not valid UTF-8")))?;
    if s.is_empty() || s.contains('\0') || !path.is_absolute() {
        return Err(SandboxError::InvalidConfig(format!(
            "{field} must be a non-empty absolute path: `{s}`"
        )));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(SandboxError::InvalidConfig(format!(
            "{field} must not contain `..` traversal: `{s}`"
        )));
    }
    Ok(s.to_owned())
}

fn is_valid_hidraw_path(s: &str) -> bool {
    s.strip_prefix("/dev/hidraw")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()))
}

/// Enumerates actual `/dev/hidraw*` nodes present on the host, so unassigned
/// ones are masked even when the caller did not list them.
fn discover_host_hidraw_nodes() -> Vec<PathBuf> {
    let mut nodes = Vec::new();
    let Ok(rd) = fs::read_dir("/dev") else {
        return nodes;
    };
    for entry in rd.flatten() {
        let name = entry.file_name();
        let s = name.to_string_lossy();
        if let Some(rest) = s.strip_prefix("hidraw")
            && !rest.is_empty()
            && rest.bytes().all(|b| b.is_ascii_digit())
        {
            nodes.push(Path::new("/dev").join(s.as_ref()));
        }
    }
    nodes.sort();
    nodes
}
