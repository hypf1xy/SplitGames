// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! 6-layer VFS manager, backend selector, and rollback-safe mount sessions.
//!
//! Layers (Section 3 #2 of Handler Rework spec):
//! - Layer 0 (`ro`): Original game install (`$GAMEDIR` — strictly immutable, never writable).
//! - Layer 1 (`ro`): Content-addressed runtime/emulator cache (`recipe.lock`).
//! - Layer 2 (`ro`): Modpack and handler assets.
//! - Layer 3 (`ro`): Per-launch generated config layer from `plan.lock`.
//! - Layer 4 (`rw`): Persistent player save layer.
//! - Layer 5 (`tmpfs`): Ephemeral scratch, shader cache, logs, and session sockets.
//!
//! Backend priority:
//! 1. Unprivileged kernel `overlayfs` (non-FUSE upperdir, hardened mount options).
//! 2. CoW reflink (`Btrfs` / `ZFS`, or `XFS` only on patched kernel `>= 7.1.4` / verified backport
//!    due to `CVE-2026-64600` RefluXFS; `7.1.0..=7.1.3` is still vulnerable).
//! 3. External `fuse-overlayfs >= 1.18.0` (`CVE-2026-52791`, `CVE-2026-77478`).
//!
//! `fuse-overlayfs` is invoked strictly as an external process (`std::process::Command`),
//! never linked or embedded.

use crate::error::SandboxError;
use rustix::fs::{Mode, OFlags, statfs};
use rustix::mount::{UnmountFlags, unmount};
use rustix::system::uname;
use serde::{Deserialize, Serialize};
use split_handler_spec::VfsStrategy;
use std::fs;
use std::io::Read;
use std::mem::DropGuard;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::Duration;

/// Minimum patched `fuse-overlayfs` version (`CVE-2026-52791`, `CVE-2026-77478`).
pub const MIN_SAFE_FUSE_OVERLAYFS: (u32, u32, u32) = (1, 18, 0);

/// Minimum kernel version with XFS reflink fix for `CVE-2026-64600` (RefluXFS).
/// `7.1.0..=7.1.3` is still vulnerable; only `>= 7.1.4` (or a verified
/// distro backport, see `is_xfs_reflink_safe`) is safe.
pub const MIN_SAFE_XFS_REFLINK_KERNEL: (u32, u32, u32) = (7, 1, 4);

/// Hardened kernel `overlayfs` options (`CVE-2026-143050`).
pub const KERNEL_OVERLAYFS_SAFE_OPTS: &str = "userxattr,index=off,metacopy=off,nfs_export=off";

const FUSE_SUPER_MAGIC: i64 = 0x6573_5546;
const BTRFS_SUPER_MAGIC: i64 = 0x9123_683e;
const ZFS_SUPER_MAGIC: i64 = 0x2fc1_2fc1;
const XFS_SUPER_MAGIC: i64 = 0x5846_5342;
const EXT4_SUPER_MAGIC: i64 = 0xef53;
const OVERLAYFS_SUPER_MAGIC: i64 = 0x794c_7630;
const TMPFS_SUPER_MAGIC: i64 = 0x0102_1994;
const MSDOS_SUPER_MAGIC: i64 = 0x4d44;
const EXFAT_SUPER_MAGIC: i64 = 0x2011_bab0;

/// Parsed kernel version triplet (`major.minor.patch`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KernelVersion {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl KernelVersion {
    #[must_use]
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }
}

/// Detected filesystem type from `statfs(2)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HostFsType {
    OverlayFs,
    Btrfs,
    Zfs,
    Xfs,
    Ext4,
    Tmpfs,
    Fuse,
    Fat,
    ExFat,
    Other(i64),
}

impl HostFsType {
    #[must_use]
    pub const fn from_magic(magic: i64) -> Self {
        match magic {
            OVERLAYFS_SUPER_MAGIC => Self::OverlayFs,
            BTRFS_SUPER_MAGIC => Self::Btrfs,
            ZFS_SUPER_MAGIC => Self::Zfs,
            XFS_SUPER_MAGIC => Self::Xfs,
            EXT4_SUPER_MAGIC => Self::Ext4,
            TMPFS_SUPER_MAGIC => Self::Tmpfs,
            FUSE_SUPER_MAGIC => Self::Fuse,
            MSDOS_SUPER_MAGIC => Self::Fat,
            EXFAT_SUPER_MAGIC => Self::ExFat,
            other => Self::Other(other),
        }
    }
}

/// Concrete backend chosen for mounting the 6-layer VFS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VfsBackend {
    KernelOverlayfs,
    Reflink,
    FuseOverlayfs,
}

/// Input probe data for deterministic backend selection.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendProbe {
    pub unprivileged_overlayfs_ok: bool,
    pub upper_fs: HostFsType,
    pub reflink_supported: bool,
    pub kernel_version: Option<KernelVersion>,
    pub xfs_reflink_backport_verified: bool,
    pub fuse_overlayfs_available: bool,
    pub fuse_overlayfs_version: Option<String>,
}

/// Selected VFS backend and any non-fatal fallback/security warnings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackendSelection {
    pub backend: VfsBackend,
    pub warnings: Vec<String>,
}

/// Access mode for each VFS layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VfsLayerMode {
    ReadOnly,
    ReadWrite,
    Tmpfs,
}

/// Canonical 6-layer VFS identifiers (Handler Rework Section 3 #2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum VfsLayerId {
    Layer0GameRo = 0,
    Layer1RuntimeCacheRo = 1,
    Layer2ModAssetsRo = 2,
    Layer3GeneratedConfigRo = 3,
    Layer4PersistentSavesRw = 4,
    Layer5ScratchTmpfs = 5,
}

impl VfsLayerId {
    #[must_use]
    pub const fn mode(self) -> VfsLayerMode {
        match self {
            Self::Layer0GameRo
            | Self::Layer1RuntimeCacheRo
            | Self::Layer2ModAssetsRo
            | Self::Layer3GeneratedConfigRo => VfsLayerMode::ReadOnly,
            Self::Layer4PersistentSavesRw => VfsLayerMode::ReadWrite,
            Self::Layer5ScratchTmpfs => VfsLayerMode::Tmpfs,
        }
    }
}

/// Complete 6-layer VFS specification for a single player slot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VfsSpec6Layer {
    /// Layer 0 (`ro`): Original game directory (`$GAMEDIR`). Never writable.
    pub game_dir_ro: PathBuf,
    /// Layer 1 (`ro`): Content-addressed runtime/emulator cache directories.
    pub runtime_cache_ro: Vec<PathBuf>,
    /// Layer 2 (`ro`): Modpack and handler asset directories.
    pub mod_assets_ro: Vec<PathBuf>,
    /// Layer 3 (`ro`): Per-launch generated config directory from `plan.lock`.
    pub generated_config_ro: PathBuf,
    /// Layer 4 (`rw`): Persistent player saves directory.
    pub persistent_saves_rw: PathBuf,
    /// Layer 5 (`tmpfs`): Ephemeral scratch/shader cache/log directory.
    pub scratch_tmpfs: PathBuf,
    /// OverlayFS work directory (must reside on the same FS as Layer 4, never inside Layer 0).
    pub work_dir: PathBuf,
}

impl VfsSpec6Layer {
    /// Validates all paths and strictly enforces `$GAMEDIR` immutability.
    pub fn validate(&self) -> Result<(), SandboxError> {
        validate_abs_clean_path(&self.game_dir_ro, "layer0.game_dir_ro")?;
        for (i, p) in self.runtime_cache_ro.iter().enumerate() {
            validate_abs_clean_path(p, &format!("layer1.runtime_cache_ro[{i}]"))?;
        }
        for (i, p) in self.mod_assets_ro.iter().enumerate() {
            validate_abs_clean_path(p, &format!("layer2.mod_assets_ro[{i}]"))?;
        }
        validate_abs_clean_path(&self.generated_config_ro, "layer3.generated_config_ro")?;
        validate_abs_clean_path(&self.persistent_saves_rw, "layer4.persistent_saves_rw")?;
        validate_abs_clean_path(&self.scratch_tmpfs, "layer5.scratch_tmpfs")?;
        validate_abs_clean_path(&self.work_dir, "work_dir")?;

        ensure_not_overlapping_gamedir(
            &self.game_dir_ro,
            &self.persistent_saves_rw,
            "layer4.persistent_saves_rw",
        )?;
        ensure_not_overlapping_gamedir(
            &self.game_dir_ro,
            &self.scratch_tmpfs,
            "layer5.scratch_tmpfs",
        )?;
        ensure_not_overlapping_gamedir(&self.game_dir_ro, &self.work_dir, "work_dir")?;
        ensure_not_overlapping_gamedir(
            &self.game_dir_ro,
            &self.generated_config_ro,
            "layer3.generated_config_ro",
        )?;

        Ok(())
    }

    /// Returns ordered read-only lower directories from highest precedence (Layer 3)
    /// down to lowest precedence (Layer 0 `$GAMEDIR`).
    pub fn ordered_lower_dirs(&self) -> Result<Vec<PathBuf>, SandboxError> {
        self.validate()?;
        let mut lowers = Vec::with_capacity(2 + self.mod_assets_ro.len() + self.runtime_cache_ro.len());
        lowers.push(self.generated_config_ro.clone());
        lowers.extend(self.mod_assets_ro.iter().cloned());
        lowers.extend(self.runtime_cache_ro.iter().cloned());
        lowers.push(self.game_dir_ro.clone());
        Ok(lowers)
    }

    /// Returns the 6 canonical layer descriptors with explicit access modes.
    #[must_use]
    pub fn layer_modes(&self) -> [(VfsLayerId, VfsLayerMode); 6] {
        [
            (VfsLayerId::Layer0GameRo, VfsLayerMode::ReadOnly),
            (VfsLayerId::Layer1RuntimeCacheRo, VfsLayerMode::ReadOnly),
            (VfsLayerId::Layer2ModAssetsRo, VfsLayerMode::ReadOnly),
            (VfsLayerId::Layer3GeneratedConfigRo, VfsLayerMode::ReadOnly),
            (VfsLayerId::Layer4PersistentSavesRw, VfsLayerMode::ReadWrite),
            (VfsLayerId::Layer5ScratchTmpfs, VfsLayerMode::Tmpfs),
        ]
    }
}

/// Parses a semver-like version triplet (e.g. `"1.18"`, `"1.18.0"`, `"fuse-overlayfs: version 1.18"`).
#[must_use]
pub fn parse_semver_triplet(raw: &str) -> Option<(u32, u32, u32)> {
    let token = raw
        .split(|c: char| !c.is_ascii_digit() && c != '.')
        .find(|s| {
            let parts: Vec<&str> = s.split('.').collect();
            (parts.len() == 2 || parts.len() == 3)
                && parts.iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        })?;
    let mut parts = token.split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts.next()?.parse::<u32>().ok()?;
    let patch = parts
        .next()
        .and_then(|p| p.parse::<u32>().ok())
        .unwrap_or(0);
    Some((major, minor, patch))
}

/// Parses a Linux kernel release string (e.g. `"7.4.0-6-cachyos"` or `"6.18.5"`).
#[must_use]
pub fn parse_kernel_version(raw: &str) -> Option<KernelVersion> {
    let (major, minor, patch) = parse_semver_triplet(raw)?;
    Some(KernelVersion::new(major, minor, patch))
}

/// Reads the running kernel version via `uname(2)`.
#[must_use]
pub fn current_kernel_version() -> Option<KernelVersion> {
    let info = uname();
    let release = info.release().to_string_lossy();
    parse_kernel_version(&release)
}

/// Detects the filesystem type backing `path` via `statfs(2)`.
pub fn detect_fs_type(path: &Path) -> Result<HostFsType, SandboxError> {
    let st = statfs(path).map_err(|e| {
        SandboxError::Vfs(format!("statfs({}) failed: {e}", path.display()))
    })?;
    Ok(HostFsType::from_magic(st.f_type))
}

/// Returns `true` when XFS reflink is safe against `CVE-2026-64600` (RefluXFS).
///
/// Requires kernel `>= 7.1.4` (`7.1.0..=7.1.3` is still vulnerable) or an
/// explicitly verified distro backport (backport logic preserved).
#[must_use]
pub const fn is_xfs_reflink_safe(
    kernel: Option<KernelVersion>,
    backport_verified: bool,
) -> bool {
    if backport_verified {
        return true;
    }
    match kernel {
        Some(k) => {
            k.major > MIN_SAFE_XFS_REFLINK_KERNEL.0
                || (k.major == MIN_SAFE_XFS_REFLINK_KERNEL.0
                    && (k.minor > MIN_SAFE_XFS_REFLINK_KERNEL.1
                        || (k.minor == MIN_SAFE_XFS_REFLINK_KERNEL.1
                            && k.patch >= MIN_SAFE_XFS_REFLINK_KERNEL.2)))
        }
        None => false,
    }
}

/// Verifies `fuse-overlayfs >= 1.18.0` (`CVE-2026-52791`, `CVE-2026-77478`).
pub fn validate_fuse_overlayfs_version(version: Option<&str>) -> Result<(u32, u32, u32), SandboxError> {
    let raw = version.ok_or_else(|| {
        SandboxError::Vfs(
            "fuse-overlayfs version could not be determined; refusing unverified binary (< 1.18.0 risks CVE-2026-52791/CVE-2026-77478)"
                .to_owned(),
        )
    })?;
    let parsed = parse_semver_triplet(raw).ok_or_else(|| {
        SandboxError::Vfs(format!(
            "could not parse fuse-overlayfs version `{raw}`; requires >= 1.18.0 (CVE-2026-52791, CVE-2026-77478)"
        ))
    })?;
    if parsed < MIN_SAFE_FUSE_OVERLAYFS {
        return Err(SandboxError::Vfs(format!(
            "fuse-overlayfs {}.{}.{} < 1.18.0 is vulnerable to CVE-2026-52791 and CVE-2026-77478; upgrade to >= 1.18.0",
            parsed.0, parsed.1, parsed.2
        )));
    }
    Ok(parsed)
}

/// Probes an external `fuse-overlayfs` binary via `--version` (never embeds it).
#[must_use]
pub fn probe_fuse_overlayfs_version(bin: &Path) -> Option<String> {
    if !bin.is_absolute() {
        return None;
    }
    let canon = fs::canonicalize(bin).ok()?;
    if !matches!(
        canon.parent().and_then(|p| p.to_str()),
        Some("/usr/bin") | Some("/usr/local/bin") | Some("/bin") | Some("/sbin")
    ) {
        return None;
    }
    let out = Command::new(&canon)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    // Parse stdout only: stderr may contain dates/noise that would shadow the version.
    let (maj, min, pat) = parse_semver_triplet(&String::from_utf8_lossy(&out.stdout))?;
    Some(format!("{maj}.{min}.{pat}"))
}

/// Selects the safest supported VFS backend according to priority and CVE gates:
/// `unprivileged kernel overlayfs` -> `Btrfs/ZFS(/patched XFS) reflink` -> `fuse-overlayfs >= 1.18`.
pub fn select_vfs_backend(
    requested: VfsStrategy,
    probe: &BackendProbe,
) -> Result<BackendSelection, SandboxError> {
    let mut warnings = Vec::new();
    let kernel_ok = probe.unprivileged_overlayfs_ok && probe.upper_fs != HostFsType::Fuse;
    let reflink_fs_ok = match probe.upper_fs {
        HostFsType::Btrfs | HostFsType::Zfs => probe.reflink_supported,
        HostFsType::Xfs => {
            if !probe.reflink_supported {
                false
            } else if is_xfs_reflink_safe(probe.kernel_version, probe.xfs_reflink_backport_verified)
            {
                true
            } else {
                warnings.push(
                    "XFS reflink disabled due to CVE-2026-64600 (RefluXFS): kernel < 7.1.4 and no verified backport."
                        .to_owned(),
                );
                false
            }
        }
        _ => false,
    };

    match requested {
        VfsStrategy::KernelOverlayfs => {
            if !probe.unprivileged_overlayfs_ok {
                return Err(SandboxError::Vfs(
                    "kernel_overlayfs requested, but unprivileged overlayfs probe failed".to_owned(),
                ));
            }
            if probe.upper_fs == HostFsType::Fuse {
                return Err(SandboxError::Vfs(
                    "kernel_overlayfs forbids FUSE upperdir (CVE-2026-143050)".to_owned(),
                ));
            }
            Ok(BackendSelection {
                backend: VfsBackend::KernelOverlayfs,
                warnings,
            })
        }
        VfsStrategy::Reflink => {
            if probe.upper_fs == HostFsType::Xfs
                && !is_xfs_reflink_safe(probe.kernel_version, probe.xfs_reflink_backport_verified)
            {
                return Err(SandboxError::Vfs(
                    "XFS reflink refused: kernel < 7.1.4 without verified CVE-2026-64600 (RefluXFS) backport"
                        .to_owned(),
                ));
            }
            if !reflink_fs_ok {
                return Err(SandboxError::Vfs(format!(
                    "reflink requested, but filesystem {:?} does not support safe CoW reflink",
                    probe.upper_fs
                )));
            }
            Ok(BackendSelection {
                backend: VfsBackend::Reflink,
                warnings,
            })
        }
        VfsStrategy::FuseOverlayfs => {
            if !probe.fuse_overlayfs_available {
                return Err(SandboxError::DependencyMissing(
                    "fuse-overlayfs binary not found (requires >= 1.18.0)".to_owned(),
                ));
            }
            validate_fuse_overlayfs_version(probe.fuse_overlayfs_version.as_deref())?;
            Ok(BackendSelection {
                backend: VfsBackend::FuseOverlayfs,
                warnings,
            })
        }
        VfsStrategy::Auto => {
            if kernel_ok {
                return Ok(BackendSelection {
                    backend: VfsBackend::KernelOverlayfs,
                    warnings,
                });
            }
            if probe.upper_fs == HostFsType::Fuse && probe.unprivileged_overlayfs_ok {
                warnings.push(
                    "Skipping kernel overlayfs because upperdir is on FUSE (CVE-2026-143050)."
                        .to_owned(),
                );
            }
            if reflink_fs_ok {
                return Ok(BackendSelection {
                    backend: VfsBackend::Reflink,
                    warnings,
                });
            }
            if !probe.fuse_overlayfs_available {
                return Err(SandboxError::DependencyMissing(
                    "No safe VFS backend available: kernel overlayfs/reflink unavailable and fuse-overlayfs (>= 1.18.0) missing"
                        .to_owned(),
                ));
            }
            validate_fuse_overlayfs_version(probe.fuse_overlayfs_version.as_deref())?;
            warnings.push("Falling back to external fuse-overlayfs >= 1.18.0.".to_owned());
            Ok(BackendSelection {
                backend: VfsBackend::FuseOverlayfs,
                warnings,
            })
        }
    }
}

/// Active staged/mounted VFS session with deterministic LIFO rollback on drop.
pub struct VfsMountSession {
    pub backend: VfsBackend,
    pub slot_dir: PathBuf,
    pub merged_dir: PathBuf,
    fuse_child: Option<Child>,
    mounted_paths: Vec<PathBuf>,
    keep_slot_dir: bool,
}

/// Reads child stderr on a helper thread with a 4 KiB cap and 200 ms wait,
/// so a grandchild holding the pipe open cannot block teardown indefinitely.
fn read_stderr_bounded(se: std::process::ChildStderr) -> String {
    use std::sync::mpsc;
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = se.take(4096).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    String::from_utf8_lossy(&rx.recv_timeout(Duration::from_millis(200)).unwrap_or_default()).into_owned()
}

impl VfsMountSession {
    /// Creates an isolated 0700 staging workspace guarded by `std::mem::DropGuard`.
    ///
    /// On error or drop before `commit_dir_retention()`, the staging directory is removed.
    pub fn prepare_staged_workspace(
        stage_root: &Path,
        backend: VfsBackend,
    ) -> Result<Self, SandboxError> {
        ensure_0700_dir(stage_root)?;
        let slot_tmp = tempfile::Builder::new()
            .prefix("sg-vfs-")
            .tempdir_in(stage_root)
            .map_err(|e| SandboxError::io(format!("tempdir_in({})", stage_root.display()), e))?;
        let slot_dir = slot_tmp.keep();
        let slot_guard = DropGuard::new(slot_dir.clone(), |p| {
            let _ = fs::remove_dir_all(&p);
        });

        let _ = fs::set_permissions(&slot_dir, fs::Permissions::from_mode(0o700));
        let merged_dir = slot_dir.join("merged");
        let links_dir = slot_dir.join("links");
        ensure_0700_dir(&merged_dir)?;
        ensure_0700_dir(&links_dir)?;

        let slot_dir = DropGuard::dismiss(slot_guard);
        Ok(Self {
            backend,
            slot_dir,
            merged_dir,
            fuse_child: None,
            mounted_paths: Vec::new(),
            keep_slot_dir: false,
        })
    }

    /// Mounts the 6-layer VFS using an external `fuse-overlayfs >= 1.18.0` process.
    ///
    /// All intermediate dirs, child process, and mount points are guarded with `DropGuard`
    /// so partial setup failures roll back cleanly.
    pub fn mount_fuse_overlayfs(
        fuse_bin: &Path,
        spec: &VfsSpec6Layer,
        stage_root: &Path,
    ) -> Result<Self, SandboxError> {
        let fuse_canon = fs::canonicalize(fuse_bin)
            .map_err(|e| SandboxError::Vfs(format!("canonicalize fuse-overlayfs: {e}")))?;
        let ver = probe_fuse_overlayfs_version(&fuse_canon);
        validate_fuse_overlayfs_version(ver.as_deref())?;
        let lowers = spec.ordered_lower_dirs()?;

        ensure_0700_dir(stage_root)?;
        let slot_tmp = tempfile::Builder::new()
            .prefix("sg-fuse-")
            .tempdir_in(stage_root)
            .map_err(|e| SandboxError::io(format!("tempdir_in({})", stage_root.display()), e))?;
        let slot_dir = slot_tmp.keep();
        let _ = fs::set_permissions(&slot_dir, fs::Permissions::from_mode(0o700));
        let slot_guard = DropGuard::new(slot_dir.clone(), |p| {
            let _ = fs::remove_dir_all(&p);
        });

        let merged_dir = slot_dir.join("merged");
        let links_dir = slot_dir.join("links");
        ensure_0700_dir(&merged_dir)?;
        ensure_0700_dir(&links_dir)?;

        let mut lower_args = Vec::with_capacity(lowers.len());
        for (idx, lower) in lowers.iter().enumerate() {
            lower_args.push(safe_overlay_arg(lower, &links_dir, &format!("L{idx}"))?);
        }
        let up_arg = safe_overlay_arg(&spec.persistent_saves_rw, &links_dir, "U")?;
        let wk_arg = safe_overlay_arg(&spec.work_dir, &links_dir, "W")?;

        let before_dev = fs::metadata(&merged_dir).ok().map(|m| m.dev());
        let child = Command::new(&fuse_canon)
            .args([
                "-f",
                "-o",
                &format!("lowerdir={}", lower_args.join(":")),
                "-o",
                &format!("upperdir={up_arg}"),
                "-o",
                &format!("workdir={wk_arg}"),
                "-o",
                "nosuid,nodev",
            ])
            .arg(&merged_dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| SandboxError::Vfs(format!("failed to spawn fuse-overlayfs: {e}")))?;

        let mut child_guard = DropGuard::new(child, |mut c| {
            let _ = c.kill();
            let _ = c.wait();
        });

        let mut mounted = false;
        for _ in 0..40 {
            if let Ok(Some(status)) = child_guard.try_wait() {
                let stderr_txt = match child_guard.stderr.take() {
                    Some(se) => read_stderr_bounded(se),
                    None => String::new(),
                };
                return Err(SandboxError::Vfs(format!(
                    "fuse-overlayfs exited early ({status}): {}",
                    stderr_txt.trim()
                )));
            }
            if let Ok(meta) = fs::metadata(&merged_dir)
                && Some(meta.dev()) != before_dev
                && let Ok(sfs) = statfs(&merged_dir)
                && sfs.f_type == FUSE_SUPER_MAGIC
            {
                mounted = true;
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        if !mounted {
            let stderr_txt = match child_guard.stderr.take() {
                Some(se) => read_stderr_bounded(se),
                None => String::new(),
            };
            return Err(SandboxError::Vfs(format!(
                "fuse-overlayfs did not mount onto {} in time: {}",
                merged_dir.display(),
                stderr_txt.trim()
            )));
        }

        let fuse_child = DropGuard::dismiss(child_guard);
        let slot_dir = DropGuard::dismiss(slot_guard);
        Ok(Self {
            backend: VfsBackend::FuseOverlayfs,
            slot_dir,
            merged_dir,
            fuse_child: Some(fuse_child),
            mounted_paths: Vec::new(),
            keep_slot_dir: false,
        })
    }

    /// Registers an additional mount path for LIFO detachment on teardown.
    pub fn register_mount(&mut self, path: PathBuf) {
        self.mounted_paths.push(path);
    }

    /// Preserves the staging directory across drop (for caller-managed inspection/commit).
    pub fn keep_staging_dir(&mut self) {
        self.keep_slot_dir = true;
    }

    /// Performs deterministic LIFO teardown of mounts, child process, and staging dir.
    pub fn teardown(mut self) {
        self.cleanup_inner();
    }

    fn cleanup_inner(&mut self) {
        let mut all_unmounted = true;
        while let Some(mp) = self.mounted_paths.pop() {
            if unmount(&mp, UnmountFlags::DETACH | UnmountFlags::FORCE).is_err() {
                all_unmounted = false;
            }
        }
        if let Some(mut child) = self.fuse_child.take() {
            if unmount(&self.merged_dir, UnmountFlags::DETACH | UnmountFlags::FORCE).is_err() {
                all_unmounted = false;
            }
            let _ = child.kill();
            let _ = child.wait();
        }
        // Only remove the staging dir once mounts are confirmed detached;
        // deleting a live mount would destroy live files.
        if !self.keep_slot_dir && all_unmounted {
            let _ = fs::remove_dir_all(&self.slot_dir);
        }
    }
}

impl Drop for VfsMountSession {
    fn drop(&mut self) {
        self.cleanup_inner();
    }
}

/// Builds hardened kernel `overlayfs` mount options (`CVE-2026-143050`).
pub fn build_kernel_overlayfs_opts(
    lowers: &[String],
    upper: &str,
    work: &str,
) -> Result<String, SandboxError> {
    if lowers.is_empty() {
        return Err(SandboxError::Vfs("at least one lowerdir is required".to_owned()));
    }
    if upper.is_empty() || work.is_empty() {
        return Err(SandboxError::Vfs("upperdir and workdir must be non-empty".to_owned()));
    }
    for item in lowers.iter().map(String::as_str).chain([upper, work]) {
        if item.contains(',') || item.contains('\0') {
            return Err(SandboxError::InvalidConfig(format!(
                "overlayfs option path contains forbidden character: {item}"
            )));
        }
    }
    Ok(format!(
        "lowerdir={},upperdir={},workdir={},{}",
        lowers.join(":"),
        upper,
        work,
        KERNEL_OVERLAYFS_SAFE_OPTS
    ))
}

/// Rewrites paths containing `:` via a validated symlink inside `link_dir`.
pub fn safe_overlay_arg(path: &Path, link_dir: &Path, tag: &str) -> Result<String, SandboxError> {
    let raw = validate_abs_clean_path(path, "overlay_arg")?;
    if tag.is_empty()
        || tag.contains('/')
        || tag.contains('\\')
        || tag.contains('\0')
        || tag.contains("..")
    {
        return Err(SandboxError::InvalidConfig(format!(
            "invalid overlay symlink tag `{tag}`"
        )));
    }
    if !raw.contains(':') {
        return Ok(raw);
    }
    ensure_0700_dir(link_dir)?;
    let link_path = link_dir.join(tag);
    let _ = fs::remove_file(&link_path);
    symlink(path, &link_path).map_err(|e| {
        SandboxError::io(
            format!("symlink {} -> {}", link_path.display(), path.display()),
            e,
        )
    })?;
    let link_s = link_path
        .to_str()
        .ok_or_else(|| SandboxError::InvalidConfig("non-UTF-8 overlay symlink path".to_owned()))?;
    if link_s.contains(':')
        || link_s.contains(',')
        || link_s.contains('\\')
        || link_s.contains('\0')
        || link_s.contains('\n')
        || link_s.contains('\r')
    {
        return Err(SandboxError::Vfs(format!(
            "overlay link_dir must not contain mount-option separators: {link_s}"
        )));
    }
    Ok(link_s.to_owned())
}

fn validate_abs_clean_path(path: &Path, field: &str) -> Result<String, SandboxError> {
    let s = path.to_str().ok_or_else(|| {
        SandboxError::InvalidConfig(format!("{field} contains non-UTF-8 bytes"))
    })?;
    // `,` / `\` / newlines would inject mount options into `-o` strings.
    if s.is_empty()
        || s.contains('\0')
        || s.contains(',')
        || s.contains('\\')
        || s.contains('\n')
        || s.contains('\r')
        || !path.is_absolute()
    {
        return Err(SandboxError::InvalidConfig(format!(
            "{field} must be a non-empty absolute path without NUL, comma, backslash or newline: `{s}`"
        )));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(SandboxError::InvalidConfig(format!(
            "{field} must not contain parent-dir traversal (`..`): `{s}`"
        )));
    }
    Ok(s.to_owned())
}

/// Resolve `path` via its longest existing ancestor: canonicalize the
/// ancestor (resolving symlinks in the existing prefix) and append the
/// still-missing tail. A pure lexical fallback would miss a symlinked
/// ancestor pointing into `$GAMEDIR` (SG-04).
pub(crate) fn normalize_for_overlap_check(path: &Path) -> PathBuf {
    let mut ancestor: Option<&Path> = None;
    let mut cur = Some(path);
    while let Some(p) = cur {
        if fs::canonicalize(p).is_ok() {
            ancestor = Some(p);
            break;
        }
        cur = p.parent();
    }
    let Some(existing) = ancestor else {
        // Absolute paths always have a root ancestor; lexical fallback only
        // for non-absolute inputs (already rejected by callers).
        let mut out = PathBuf::new();
        for c in path.components() {
            match c {
                Component::CurDir => {}
                other => out.push(other.as_os_str()),
            }
        }
        return out;
    };
    let mut out = fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
    // Append only the components beyond the existing ancestor.
    let skip = existing
        .components()
        .filter(|c| matches!(c, Component::Normal(_)))
        .count();
    let mut seen = 0usize;
    for c in path.components() {
        if let Component::Normal(part) = c {
            seen += 1;
            if seen > skip {
                out.push(part);
            }
        }
    }
    out
}

fn ensure_not_overlapping_gamedir(
    game_dir: &Path,
    candidate: &Path,
    field: &str,
) -> Result<(), SandboxError> {
    let g = normalize_for_overlap_check(game_dir);
    let c = normalize_for_overlap_check(candidate);
    if c == g || c.starts_with(&g) || g.starts_with(&c) {
        return Err(SandboxError::CapabilityDenied(format!(
            "$GAMEDIR ({}) must remain strictly immutable; `{field}` ({}) overlaps it",
            game_dir.display(),
            candidate.display()
        )));
    }
    Ok(())
}

fn ensure_0700_dir(path: &Path) -> Result<(), SandboxError> {
    if fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(SandboxError::Vfs(format!(
            "refusing symlink staging directory: {}",
            path.display()
        )));
    }
    fs::create_dir_all(path)
        .map_err(|e| SandboxError::io(format!("create_dir_all({})", path.display()), e))?;
    let fd = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|e| SandboxError::Vfs(format!("open({}) failed: {e}", path.display())))?;
    let st = rustix::fs::fstat(&fd)
        .map_err(|e| SandboxError::Vfs(format!("fstat({}) failed: {e}", path.display())))?;
    let uid = unsafe { libc::getuid() };
    if (st.st_mode & libc::S_IFMT) != libc::S_IFDIR || st.st_uid != uid {
        return Err(SandboxError::Vfs(format!(
            "refusing non-owned or non-directory staging path: {}",
            path.display()
        )));
    }
    rustix::fs::fchmod(&fd, Mode::from_raw_mode(0o700))
        .map_err(|e| SandboxError::Vfs(format!("fchmod 0700({}) failed: {e}", path.display())))?;
    let _ = path.as_os_str().as_bytes();
    Ok(())
}
