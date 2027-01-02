// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use split_handler_spec::{ErrorCode, PortRule, Protocol, VfsStrategy};
use split_sandbox::{
    BackendProbe, BwrapConfig, BwrapProbe, FsAccess, FsRule, HARD_REQUIREMENT_ABI,
    HIGHEST_SUPPORTED_ABI, HostFsType, KERNEL_OVERLAYFS_SAFE_OPTS, KernelVersion,
    LandlockEnforcement, LandlockProfile, LandlockStrategy, PortPermission, SeccompProfileKind,
    SensitiveHomeMode, VfsBackend, VfsLayerId, VfsLayerMode, VfsMountSession, VfsSpec6Layer,
    apply_landlock_profile, apply_seccomp_filter, build_bwrap_plan, build_kernel_overlayfs_opts,
    build_seccomp_filter, current_target_arch, is_xfs_reflink_safe, parse_kernel_version,
    MIN_SAFE_BWRAP_VERSION, MIN_SAFE_FUSE_OVERLAYFS, probe_bwrap,
    probe_fuse_overlayfs_version, query_host_landlock_abi, safe_overlay_arg,
    select_vfs_backend, validate_bwrap_binary, validate_fuse_overlayfs_version,
};
use std::fs;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, UdpSocket};
use std::path::{Path, PathBuf};
use std::thread;

fn has_seq(args: &[String], needle: &[&str]) -> bool {
    args.windows(needle.len())
        .any(|w| w.iter().zip(needle.iter()).all(|(a, b)| a.as_str() == *b))
}

fn is_eacces_or_eperm(err: &std::io::Error) -> bool {
    matches!(err.raw_os_error(), Some(libc::EACCES | libc::EPERM))
}

#[test]
fn vfs_backend_priority_and_cve_gates() {
    let base = BackendProbe {
        unprivileged_overlayfs_ok: true,
        upper_fs: HostFsType::Ext4,
        reflink_supported: false,
        kernel_version: Some(KernelVersion::new(7, 4, 0)),
        xfs_reflink_backport_verified: false,
        fuse_overlayfs_available: true,
        fuse_overlayfs_version: Some("1.18.0".to_owned()),
    };

    // Priority 1: unprivileged kernel overlayfs.
    let sel = select_vfs_backend(VfsStrategy::Auto, &base).expect("kernel overlayfs");
    assert_eq!(sel.backend, VfsBackend::KernelOverlayfs);

    // Priority 2: Btrfs reflink when kernel overlayfs unavailable.
    let btrfs = BackendProbe {
        unprivileged_overlayfs_ok: false,
        upper_fs: HostFsType::Btrfs,
        reflink_supported: true,
        ..base.clone()
    };
    let sel = select_vfs_backend(VfsStrategy::Auto, &btrfs).expect("btrfs reflink");
    assert_eq!(sel.backend, VfsBackend::Reflink);

    // Priority 2 (XFS CVE-2026-64600): unpatched kernel < 7.1.4 falls back to fuse-overlayfs >= 1.18.
    let xfs_old = BackendProbe {
        unprivileged_overlayfs_ok: false,
        upper_fs: HostFsType::Xfs,
        reflink_supported: true,
        kernel_version: Some(KernelVersion::new(6, 18, 5)),
        xfs_reflink_backport_verified: false,
        ..base.clone()
    };
    let sel = select_vfs_backend(VfsStrategy::Auto, &xfs_old).expect("fallback to fuse");
    assert_eq!(sel.backend, VfsBackend::FuseOverlayfs);
    assert!(sel.warnings.iter().any(|w| w.contains("CVE-2026-64600")));

    // Forced XFS reflink on unpatched kernel fails closed.
    let err = select_vfs_backend(VfsStrategy::Reflink, &xfs_old).unwrap_err();
    assert_eq!(err.code(), ErrorCode::VfsFailed);
    assert!(err.to_string().contains("CVE-2026-64600"));

    // XFS reflink allowed only on kernel >= 7.1.4 or verified backport.
    // 7.1.0..=7.1.3 is still vulnerable to CVE-2026-64600 (RefluXFS).
    assert!(!is_xfs_reflink_safe(Some(KernelVersion::new(7, 1, 0)), false));
    assert!(!is_xfs_reflink_safe(Some(KernelVersion::new(7, 1, 3)), false));
    assert!(is_xfs_reflink_safe(Some(KernelVersion::new(7, 1, 4)), false));
    assert!(is_xfs_reflink_safe(Some(KernelVersion::new(7, 2, 0)), false));
    assert!(is_xfs_reflink_safe(Some(KernelVersion::new(8, 0, 0)), false));
    assert!(is_xfs_reflink_safe(Some(KernelVersion::new(6, 12, 0)), true));
    // Verified backport still rescues a pre-7.1.4 kernel (LTS backport logic preserved).
    assert!(is_xfs_reflink_safe(Some(KernelVersion::new(7, 1, 3)), true));
    assert!(!is_xfs_reflink_safe(Some(KernelVersion::new(7, 0, 9)), false));
    assert!(!is_xfs_reflink_safe(None, false));

    let xfs_patched = BackendProbe {
        kernel_version: Some(KernelVersion::new(7, 1, 4)),
        ..xfs_old.clone()
    };
    let sel = select_vfs_backend(VfsStrategy::Auto, &xfs_patched).expect("xfs patched reflink");
    assert_eq!(sel.backend, VfsBackend::Reflink);

    // 7.1.3 (still vulnerable) must not select XFS reflink, forced or Auto.
    let xfs_713 = BackendProbe {
        kernel_version: Some(KernelVersion::new(7, 1, 3)),
        ..xfs_old.clone()
    };
    let err = select_vfs_backend(VfsStrategy::Reflink, &xfs_713).unwrap_err();
    assert!(err.to_string().contains("CVE-2026-64600"));
    let sel = select_vfs_backend(VfsStrategy::Auto, &xfs_713).expect("7.1.3 falls back to fuse");
    assert_eq!(sel.backend, VfsBackend::FuseOverlayfs);
    assert!(sel.warnings.iter().any(|w| w.contains("kernel < 7.1.4")));

    // FUSE upperdir rejected for kernel overlayfs.
    let fuse_upper = BackendProbe {
        unprivileged_overlayfs_ok: true,
        upper_fs: HostFsType::Fuse,
        ..base.clone()
    };
    let err = select_vfs_backend(VfsStrategy::KernelOverlayfs, &fuse_upper).unwrap_err();
    assert!(err.to_string().contains("FUSE"));

    // fuse-overlayfs < 1.18 rejected (CVE-2026-52791 / CVE-2026-77478).
    let old_fuse = BackendProbe {
        unprivileged_overlayfs_ok: false,
        reflink_supported: false,
        fuse_overlayfs_version: Some("1.17.0".to_owned()),
        ..base
    };
    let err = select_vfs_backend(VfsStrategy::Auto, &old_fuse).unwrap_err();
    assert_eq!(err.code(), ErrorCode::VfsFailed);
    assert!(err.to_string().contains("CVE-2026-52791"));
    assert!(err.to_string().contains("CVE-2026-77478"));

    assert!(validate_fuse_overlayfs_version(Some("1.18")).is_ok());
    assert!(validate_fuse_overlayfs_version(Some("1.18.1")).is_ok());
    assert!(validate_fuse_overlayfs_version(Some("1.17.9")).is_err());
    assert!(validate_fuse_overlayfs_version(None).is_err());
    assert_eq!(
        parse_kernel_version("7.4.0-6-cachyos"),
        Some(KernelVersion::new(7, 4, 0))
    );
}

#[test]
fn vfs_6layer_enforces_gamedir_immutability_and_drop_guard_rollback() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let game_dir = tmp.path().join("game");
    let runtime_dir = tmp.path().join("runtime");
    let mods_dir = tmp.path().join("mods");
    let gen_dir = tmp.path().join("gen");
    let saves_dir = tmp.path().join("saves");
    let scratch_dir = tmp.path().join("scratch");
    let work_dir = tmp.path().join("work");
    for d in [&game_dir, &runtime_dir, &mods_dir, &gen_dir, &saves_dir, &scratch_dir, &work_dir] {
        fs::create_dir_all(d).expect("mkdir");
    }

    let spec = VfsSpec6Layer {
        game_dir_ro: game_dir.clone(),
        runtime_cache_ro: vec![runtime_dir.clone()],
        mod_assets_ro: vec![mods_dir.clone()],
        generated_config_ro: gen_dir.clone(),
        persistent_saves_rw: saves_dir.clone(),
        scratch_tmpfs: scratch_dir.clone(),
        work_dir: work_dir.clone(),
    };

    let modes = spec.layer_modes();
    assert_eq!(modes[0], (VfsLayerId::Layer0GameRo, VfsLayerMode::ReadOnly));
    assert_eq!(modes[1], (VfsLayerId::Layer1RuntimeCacheRo, VfsLayerMode::ReadOnly));
    assert_eq!(modes[2], (VfsLayerId::Layer2ModAssetsRo, VfsLayerMode::ReadOnly));
    assert_eq!(modes[3], (VfsLayerId::Layer3GeneratedConfigRo, VfsLayerMode::ReadOnly));
    assert_eq!(modes[4], (VfsLayerId::Layer4PersistentSavesRw, VfsLayerMode::ReadWrite));
    assert_eq!(modes[5], (VfsLayerId::Layer5ScratchTmpfs, VfsLayerMode::Tmpfs));

    let lowers = spec.ordered_lower_dirs().expect("lowers");
    assert_eq!(lowers, vec![gen_dir, mods_dir, runtime_dir, game_dir.clone()]);

    // $GAMEDIR must never be writable or overlapped by saves/scratch/work/generated.
    for bad in [game_dir.clone(), game_dir.join("sub"), tmp.path().to_path_buf()] {
        let mut s = spec.clone();
        s.persistent_saves_rw = bad;
        let err = s.validate().unwrap_err();
        assert_eq!(err.code(), ErrorCode::CapabilityDenied);
        assert!(err.to_string().contains("$GAMEDIR"));
    }

    let mut bad_work = spec.clone();
    bad_work.work_dir = game_dir.join("work");
    assert_eq!(bad_work.validate().unwrap_err().code(), ErrorCode::CapabilityDenied);

    let opts = build_kernel_overlayfs_opts(&["/a".into(), "/b".into()], "/u", "/w").expect("opts");
    assert!(opts.contains(KERNEL_OVERLAYFS_SAFE_OPTS));

    // Comma / backslash / newline paths must not inject mount options.
    let comma_dir = tmp.path().join("dir,with,comma");
    assert!(safe_overlay_arg(&comma_dir, &tmp.path().join("links2"), "C").is_err());
    assert!(safe_overlay_arg(Path::new("/tmp/a\\b"), &tmp.path().join("links2"), "C").is_err());

    // Colon rewriting via symlink.
    let colon_dir = tmp.path().join("dir:with:colon");
    fs::create_dir_all(&colon_dir).expect("colon dir");
    let link_dir = tmp.path().join("links");
    let rewritten = safe_overlay_arg(&colon_dir, &link_dir, "L0").expect("rewrite");
    assert!(!rewritten.contains(':'));
    assert!(Path::new(&rewritten).is_symlink());

    // DropGuard removes staging dir automatically on drop.
    let stage_root = tmp.path().join("stage");
    let slot_dir = {
        let session = VfsMountSession::prepare_staged_workspace(&stage_root, VfsBackend::KernelOverlayfs)
            .expect("stage");
        assert!(session.slot_dir.exists());
        session.slot_dir.clone()
    };
    assert!(!slot_dir.exists(), "staging directory must be rolled back on drop");

    // Failed fuse-overlayfs invocation leaves no leftover staging dirs.
    let empty_stage = tmp.path().join("empty-stage");
    let _ = VfsMountSession::mount_fuse_overlayfs(
        Path::new("/nonexistent/fuse-overlayfs"),
        &spec,
        &empty_stage,
    );
    assert!(!empty_stage.exists());
}

#[test]
fn bwrap_rejects_old_or_setuid_and_masks_sensitive_home_and_hidraw() {
    let old = BwrapProbe {
        path: PathBuf::from("/usr/bin/bwrap"),
        version: Some("0.11.1".to_owned()),
        is_setuid: Some(false),
    };
    let err = validate_bwrap_binary(&old).unwrap_err();
    assert_eq!(err.code(), ErrorCode::CapabilityDenied);
    assert!(err.to_string().contains("CVE-2026-87766"));

    let setuid = BwrapProbe {
        path: PathBuf::from("/usr/bin/bwrap"),
        version: Some("0.13.1".to_owned()),
        is_setuid: Some(true),
    };
    assert_eq!(
        validate_bwrap_binary(&setuid).unwrap_err().code(),
        ErrorCode::CapabilityDenied
    );

    let ok = BwrapProbe {
        path: PathBuf::from("/usr/bin/bwrap"),
        version: Some("0.12.0".to_owned()),
        is_setuid: Some(false),
    };
    assert_eq!(validate_bwrap_binary(&ok).expect("ok"), (0, 12, 0));

    let mut cfg = BwrapConfig::new(
        1,
        PathBuf::from("/home/tester"),
        PathBuf::from("/run/user/1000"),
    );
    cfg.game_dir_ro = Some(PathBuf::from("/games/mygame"));
    cfg.hide_unassigned_hidraw = true;
    cfg.assigned_hidraw_nodes = vec![PathBuf::from("/dev/hidraw1")];
    cfg.all_hidraw_nodes = vec![
        PathBuf::from("/dev/hidraw0"),
        PathBuf::from("/dev/hidraw1"),
        PathBuf::from("/dev/hidraw2"),
    ];
    cfg.assigned_input_nodes = vec![PathBuf::from("/dev/input/event5")];
    cfg.sensitive_home_mode = SensitiveHomeMode::Declared;
    cfg.command = vec!["/games/mygame/launch".to_owned()];

    let plan = build_bwrap_plan(&cfg).expect("bwrap plan");
    assert!(has_seq(&plan.args, &["--ro-bind", "/", "/"]));
    assert!(has_seq(&plan.args, &["--dev", "/dev"]));
    assert!(!has_seq(&plan.args, &["--dev-bind", "/", "/"]));
    assert!(has_seq(&plan.args, &["--ro-bind", "/games/mygame", "/games/mygame"]));
    assert!(has_seq(&plan.args, &["--tmpfs", "/home/tester/.ssh"]));
    assert!(has_seq(&plan.args, &["--tmpfs", "/home/tester/.gnupg"]));
    assert!(has_seq(&plan.args, &["--tmpfs", "/home/tester/.aws"]));
    assert!(has_seq(&plan.args, &["--ro-bind", "/dev/null", "/home/tester/.netrc"]));
    assert!(has_seq(&plan.args, &["--dev-bind", "/dev/hidraw1", "/dev/hidraw1"]));
    assert!(has_seq(&plan.args, &["--ro-bind", "/dev/null", "/dev/hidraw0"]));
    assert!(has_seq(&plan.args, &["--ro-bind", "/dev/null", "/dev/hidraw2"]));
    assert!(has_seq(&plan.args, &["--ro-bind", "/dev/null", "/dev/uinput"]));
    assert!(!plan.args.iter().any(String::is_empty));

    // Writable bind overlapping $GAMEDIR must be denied.
    let mut bad_rw = cfg.clone();
    bad_rw.rw_binds = vec![PathBuf::from("/games/mygame/save")];
    assert_eq!(
        build_bwrap_plan(&bad_rw).unwrap_err().code(),
        ErrorCode::CapabilityDenied
    );
}

#[test]
fn bwrap_rw_bind_via_symlinked_ancestor_into_gamedir_denied() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let game = tmp.path().join("game");
    fs::create_dir_all(&game).expect("create game dir");
    let link = tmp.path().join("link");
    std::os::unix::fs::symlink(&game, &link).expect("symlink to game dir");
    let mut cfg = BwrapConfig::new(
        1,
        tmp.path().join("home"),
        tmp.path().join("run"),
    );
    cfg.game_dir_ro = Some(game.clone());
    cfg.rw_binds = vec![link.join("save")];
    assert_eq!(
        build_bwrap_plan(&cfg).unwrap_err().code(),
        ErrorCode::CapabilityDenied
    );
    // A sibling under the temp root (not inside game) is allowed.
    let mut ok = BwrapConfig::new(1, tmp.path().join("home"), tmp.path().join("run"));
    ok.game_dir_ro = Some(game.clone());
    ok.rw_binds = vec![tmp.path().join("saves")];
    assert!(build_bwrap_plan(&ok).is_ok());
}

#[test]
fn landlock_hard_v1_blocks_etc_and_ssh_with_eacces() {
    let Some(host_abi) = query_host_landlock_abi() else {
        eprintln!("SKIPPED: host kernel does not support Landlock");
        return;
    };
    assert!(host_abi >= 1);

    let tmp = tempfile::tempdir().expect("tempdir");
    let allowed_dir = tmp.path().join("allowed");
    let fake_ssh = tmp.path().join(".ssh");
    fs::create_dir_all(&allowed_dir).expect("allowed dir");
    fs::create_dir_all(&fake_ssh).expect("fake ssh dir");
    let ok_file = allowed_dir.join("ok.txt");
    let ssh_key = fake_ssh.join("id_ed25519");
    fs::write(&ok_file, b"ok").expect("write ok");
    fs::write(&ssh_key, b"secret").expect("write secret");

    let profile = LandlockProfile {
        strategy: LandlockStrategy::HardRequirement,
        fs_rules: vec![FsRule {
            path: allowed_dir.clone(),
            access: FsAccess::ReadOnly,
        }],
        restrict_network: false,
        port_rules: Vec::new(),
        scope_signal: false,
        scope_abstract_unix_socket: false,
    };
    assert_eq!(profile.strategy.target_abi(), HARD_REQUIREMENT_ABI);

    let handle = thread::spawn(move || {
        let report = apply_landlock_profile(&profile).expect("apply landlock v1");
        assert_eq!(report.requested_abi, 1);
        assert_eq!(report.compat_level, "hard_requirement");
        assert_eq!(report.enforcement, LandlockEnforcement::FullyEnforced);
        assert!(report.no_new_privs);

        // Allowed read succeeds.
        assert_eq!(fs::read(&ok_file).expect("allowed read"), b"ok");

        // Write inside read-only dir fails with EACCES/EPERM.
        let write_err = fs::write(allowed_dir.join("nope.txt"), b"x").unwrap_err();
        assert!(is_eacces_or_eperm(&write_err), "unexpected write err: {write_err:?}");

        // Unauthorized /etc/passwd fails with EACCES/EPERM.
        let etc_err = fs::read("/etc/passwd").unwrap_err();
        assert!(is_eacces_or_eperm(&etc_err), "unexpected /etc err: {etc_err:?}");

        // Unauthorized ~/.ssh-like key fails with EACCES/EPERM.
        let ssh_err = fs::read(&ssh_key).unwrap_err();
        assert!(is_eacces_or_eperm(&ssh_err), "unexpected ssh err: {ssh_err:?}");
    });

    handle.join().expect("landlock v1 thread panicked");
}

#[test]
fn landlock_best_effort_blocks_unauthorized_etc_ssh_and_ports() {
    let Some(host_abi) = query_host_landlock_abi() else {
        eprintln!("SKIPPED: host kernel does not support Landlock");
        return;
    };
    assert_eq!(LandlockStrategy::BestEffort.target_abi(), HIGHEST_SUPPORTED_ABI);

    let tmp = tempfile::tempdir().expect("tempdir");
    let allowed_dir = tmp.path().join("allowed");
    let fake_ssh = tmp.path().join(".ssh");
    fs::create_dir_all(&allowed_dir).expect("allowed dir");
    fs::create_dir_all(&fake_ssh).expect("fake ssh dir");
    let ssh_key = fake_ssh.join("id_test");
    fs::write(&ssh_key, b"secret").expect("write secret");

    // Reserve free loopback ports then release them for deterministic testing.
    let probe_tcp_allowed = TcpListener::bind(("127.0.0.1", 0)).expect("tcp allowed");
    let allowed_tcp_port = probe_tcp_allowed.local_addr().unwrap().port();
    drop(probe_tcp_allowed);

    let probe_tcp_denied = TcpListener::bind(("127.0.0.1", 0)).expect("tcp denied");
    let denied_tcp_port = probe_tcp_denied.local_addr().unwrap().port();
    drop(probe_tcp_denied);

    let probe_udp_denied = UdpSocket::bind(("127.0.0.1", 0)).expect("udp denied");
    let denied_udp_port = probe_udp_denied.local_addr().unwrap().port();
    drop(probe_udp_denied);

    let profile = LandlockProfile::for_slot(
        LandlockStrategy::BestEffort,
        vec![allowed_dir],
        Vec::new(),
        vec![PortRule {
            proto: Protocol::Tcp,
            port: allowed_tcp_port,
            allow_bind: true,
            allow_connect: true,
        }],
    );

    // Extra explicit check that PortPermission encodes UDP rules for ABI V10.
    let udp_perm = PortPermission::from_port_rule(PortRule {
        proto: Protocol::Udp,
        port: 47584,
        allow_bind: true,
        allow_connect: false,
    });
    assert!(udp_perm.allow_bind && !udp_perm.allow_connect);
    assert!(!udp_perm.to_access_net().is_empty());

    let handle = thread::spawn(move || {
        let report = apply_landlock_profile(&profile).expect("apply landlock best_effort");
        assert_eq!(report.requested_abi, 10);
        assert_eq!(report.compat_level, "best_effort");
        assert!(report.no_new_privs);
        assert!(report.tcp_rules_requested);
        assert_ne!(report.enforcement, LandlockEnforcement::NotEnforced);

        let etc_err = fs::read("/etc/passwd").unwrap_err();
        assert!(is_eacces_or_eperm(&etc_err), "unexpected /etc err: {etc_err:?}");

        let ssh_err = fs::read(&ssh_key).unwrap_err();
        assert!(is_eacces_or_eperm(&ssh_err), "unexpected ssh err: {ssh_err:?}");

        if host_abi >= 4 {
            // Allowed TCP port binds cleanly.
            let _ok_tcp = TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, allowed_tcp_port))
                .expect("allowed tcp port bind must succeed");

            // Unauthorized TCP port bind fails with EACCES/EPERM.
            let tcp_bind_err =
                TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, denied_tcp_port))
                    .unwrap_err();
            assert!(
                is_eacces_or_eperm(&tcp_bind_err),
                "unexpected denied tcp bind err: {tcp_bind_err:?}"
            );

            // Unauthorized TCP connect fails with EACCES/EPERM.
            let tcp_conn_err = std::net::TcpStream::connect(SocketAddrV4::new(
                Ipv4Addr::LOCALHOST,
                denied_tcp_port,
            ))
            .unwrap_err();
            assert!(
                is_eacces_or_eperm(&tcp_conn_err),
                "unexpected denied tcp connect err: {tcp_conn_err:?}"
            );
        }

        if host_abi >= 10 {
            let udp_bind_err =
                UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, denied_udp_port))
                    .unwrap_err();
            assert!(
                is_eacces_or_eperm(&udp_bind_err),
                "unexpected denied udp bind err: {udp_bind_err:?}"
            );
        }
    });

    handle.join().expect("landlock best_effort thread panicked");
}

#[test]
fn seccomp_extra_allowlist_rejects_escape_syscalls_and_arch_allowlist_is_runtime() {
    let arch = current_target_arch().expect("arch");
    for nr in [libc::SYS_mount, libc::SYS_ptrace, libc::SYS_bpf, libc::SYS_unshare] {
        assert!(
            build_seccomp_filter(SeccompProfileKind::StrictWorker, arch, &[nr]).is_err(),
            "extra syscall {nr} must be rejected"
        );
    }
    // GameLauncher filter compiles (clone/prctl/personality argument rules).
    build_seccomp_filter(SeccompProfileKind::GameLauncher, arch, &[]).expect("game filter");
    // Runtime arch: aarch64 allowlist must not contain x86_64 legacy numbers.
    let aarch = split_sandbox::default_allowlist(SeccompProfileKind::StrictWorker, seccompiler::TargetArch::aarch64);
    assert!(!aarch.contains(&libc::SYS_arch_prctl));
}

#[test]
fn seccomp_allowlist_denies_ptrace_mount_and_bpf_with_eperm() {
    let arch = current_target_arch().expect("arch");
    let program = build_seccomp_filter(SeccompProfileKind::StrictWorker, arch, &[])
        .expect("compile seccomp filter");

    let handle = thread::spawn(move || {
        apply_seccomp_filter(&program).expect("apply seccomp");

        // Allowed syscall succeeds.
        let pid = unsafe { libc::syscall(libc::SYS_getpid) };
        assert!(pid > 0);

        // Denied syscalls return -1 with EPERM (no process kill).
        for nr in [libc::SYS_ptrace, libc::SYS_mount, libc::SYS_bpf] {
            let rc = unsafe { libc::syscall(nr, 0usize, 0usize, 0usize, 0usize) };
            let errno = std::io::Error::last_os_error().raw_os_error();
            assert_eq!(rc, -1, "syscall {nr} must be denied");
            assert_eq!(errno, Some(libc::EPERM), "syscall {nr} must return EPERM");
        }
    });

    handle.join().expect("seccomp thread panicked");
}

fn parse_triplet(raw: &str) -> Option<(u32, u32, u32)> {
    let mut parts = raw.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

#[test]
fn host_bwrap_and_fuse_overlayfs_gates_match_installed_versions() {
    // Host binaries are environment-dependent: CI runners ship bwrap 0.11.1
    // (< 0.12.0, CVE-2026-87766). The runtime gate must *reject* a vulnerable
    // host, not require an upgrade for the unit test to pass. Assert the
    // gate's decision matches the installed version instead.
    let bwrap = Path::new("/usr/bin/bwrap");
    if bwrap.exists() {
        let probe = probe_bwrap(bwrap).expect("probe bwrap");
        let installed = probe.version.as_deref().and_then(parse_triplet);
        match validate_bwrap_binary(&probe) {
            Ok(version) => assert!(
                version >= MIN_SAFE_BWRAP_VERSION,
                "gate accepted bwrap {version:?} below CVE-2026-87766 minimum"
            ),
            Err(err) => {
                // Unknown version / setuid / below-minimum are all valid refusals.
                assert!(
                    installed.is_none()
                        || installed.is_some_and(|v| v < MIN_SAFE_BWRAP_VERSION)
                        || probe.is_setuid == Some(true),
                    "gate rejected bwrap {installed:?} without a CVE/setuid reason: {err}"
                );
                if installed.is_some() && probe.is_setuid != Some(true) {
                    assert!(
                        err.to_string().contains("CVE-2026-87766"),
                        "rejection must cite CVE-2026-87766: {err}"
                    );
                }
            }
        }
    }
    let fuse = Path::new("/usr/bin/fuse-overlayfs");
    if fuse.exists() {
        let ver = probe_fuse_overlayfs_version(fuse);
        let installed = ver.as_deref().and_then(parse_triplet);
        match validate_fuse_overlayfs_version(ver.as_deref()) {
            Ok(version) => assert!(
                version >= MIN_SAFE_FUSE_OVERLAYFS,
                "gate accepted fuse-overlayfs {version:?} below CVE minimum"
            ),
            Err(err) => {
                assert!(
                    installed.is_none() || installed.is_some_and(|v| v < MIN_SAFE_FUSE_OVERLAYFS),
                    "gate rejected fuse-overlayfs {installed:?} above CVE minimum: {err}"
                );
            }
        }
    }
}
