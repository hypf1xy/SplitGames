//! Race-free `bwrap` (`--unshare-user --unshare-net --block-fd --info-fd`) + `pasta` helpers.
//!
//! Note: `passt(1)` forbids `--no-pidns` together with `--netns` or a target PID.

use serde_json::Value;
use std::fmt;
use std::net::IpAddr;
use std::path::{Component, Path, PathBuf};

pub const DEFAULT_PASTA_DNS_FORWARD: &str = "169.254.1.1";

/// Operational warning surfaced in configs/UI: keep `pasta` disabled by default.
pub const PASTA_DEFAULT_DISABLED_WARNING: &str = "Rootless pasta networking is opt-in and disabled by default because UDP source-port \
     conflicts can break LAN/online multiplayer lobbies.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastaAttachConfig {
    pub child_pid: u32,
    pub dns_forward: String,
    pub pasta_pid_file: PathBuf,
    pub no_map_gw: bool,
    pub no_pidns: bool,
}

impl PastaAttachConfig {
    #[must_use]
    pub fn new(child_pid: u32, pasta_pid_file: PathBuf) -> Self {
        Self {
            child_pid,
            dns_forward: DEFAULT_PASTA_DNS_FORWARD.to_owned(),
            pasta_pid_file,
            no_map_gw: true,
            no_pidns: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PastaSyncError {
    InvalidJson(String),
    MissingChildPid,
    InvalidChildPid(String),
    InvalidDnsForward(String),
    InvalidPidFile(String),
    IncompatibleNoPidns,
}

impl fmt::Display for PastaSyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(e) => write!(f, "bwrap --info-fd JSON ayristirilamadi: {e}"),
            Self::MissingChildPid => f.write_str("bwrap JSON icinde child-pid alani eksik"),
            Self::InvalidChildPid(v) => write!(f, "gecersiz child-pid degeri: {v}"),
            Self::InvalidDnsForward(v) => write!(f, "gecersiz --dns-forward IP adresi: {v}"),
            Self::InvalidPidFile(v) => write!(f, "gecersiz --pid dosya yolu: {v}"),
            Self::IncompatibleNoPidns => f.write_str("--no-pidns --netns veya hedef PID ile birlikte kullanilamaz"),
        }
    }
}

impl std::error::Error for PastaSyncError {}

/// Parses `{"child-pid": <pid>}` emitted by `bwrap --info-fd`.
pub fn parse_bwrap_info_pid(json_str: &str) -> Result<u32, PastaSyncError> {
    let val: Value =
        serde_json::from_str(json_str).map_err(|e| PastaSyncError::InvalidJson(e.to_string()))?;
    let obj = val
        .as_object()
        .ok_or_else(|| PastaSyncError::InvalidJson("kok deger JSON nesnesi degil".to_owned()))?;
    let pid_val = obj
        .get("child-pid")
        .ok_or(PastaSyncError::MissingChildPid)?;
    let raw_pid = pid_val
        .as_u64()
        .ok_or_else(|| PastaSyncError::InvalidChildPid(pid_val.to_string()))?;
    if raw_pid < 2 || raw_pid > i64::from(i32::MAX) as u64 {
        return Err(PastaSyncError::InvalidChildPid(raw_pid.to_string()));
    }
    Ok(raw_pid as u32)
}

/// Builds arguments to attach `pasta` to a blocked `bwrap` child user/net namespace.
pub fn build_pasta_attach_args(cfg: &PastaAttachConfig) -> Result<Vec<String>, PastaSyncError> {
    if cfg.child_pid < 2 || cfg.child_pid > i32::MAX as u32 {
        return Err(PastaSyncError::InvalidChildPid(cfg.child_pid.to_string()));
    }
    match cfg.dns_forward.parse::<IpAddr>() {
        Ok(ip) if ip.is_unspecified() => {
            return Err(PastaSyncError::InvalidDnsForward(cfg.dns_forward.clone()));
        }
        Ok(_) => {}
        Err(_) => return Err(PastaSyncError::InvalidDnsForward(cfg.dns_forward.clone())),
    }
    let pid_file_s = cfg
        .pasta_pid_file
        .to_str()
        .ok_or_else(|| PastaSyncError::InvalidPidFile(cfg.pasta_pid_file.display().to_string()))?;
    if pid_file_s.is_empty()
        || pid_file_s.contains('\0')
        || !Path::new(pid_file_s).is_absolute()
        || cfg
            .pasta_pid_file
            .components()
            .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(PastaSyncError::InvalidPidFile(pid_file_s.to_owned()));
    }

    let mut args = vec![
        "--config-net".to_owned(),
        "--dns-forward".to_owned(),
        cfg.dns_forward.clone(),
    ];
    if cfg.no_map_gw {
        args.push("--no-map-gw".to_owned());
    }
    if cfg.no_pidns {
        return Err(PastaSyncError::IncompatibleNoPidns);
    }
    args.extend([
        "--pid".to_owned(),
        pid_file_s.to_owned(),
        "--userns".to_owned(),
        format!("/proc/{}/ns/user", cfg.child_pid),
        "--netns".to_owned(),
        format!("/proc/{}/ns/net", cfg.child_pid),
    ]);
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_bwrap_info_pid_and_rejects_bad_inputs() {
        assert_eq!(parse_bwrap_info_pid(r#"{"child-pid": 4242}"#), Ok(4242));
        assert!(matches!(
            parse_bwrap_info_pid("not json"),
            Err(PastaSyncError::InvalidJson(_))
        ));
        assert!(matches!(
            parse_bwrap_info_pid(r#"{"other": 12}"#),
            Err(PastaSyncError::MissingChildPid)
        ));
        for bad in [
            r#"{"child-pid": 0}"#,
            r#"{"child-pid": 1}"#,
            r#"{"child-pid": -5}"#,
            r#"{"child-pid": "42"}"#,
        ] {
            assert!(matches!(
                parse_bwrap_info_pid(bad),
                Err(PastaSyncError::InvalidChildPid(_))
            ));
        }
    }

    #[test]
    fn builds_expected_pasta_attach_args() {
        let cfg = PastaAttachConfig::new(12345, PathBuf::from("/run/user/1000/pasta-1.pid"));
        let args = build_pasta_attach_args(&cfg).expect("args");
        assert_eq!(
            args,
            vec![
                "--config-net",
                "--dns-forward",
                "169.254.1.1",
                "--no-map-gw",
                "--pid",
                "/run/user/1000/pasta-1.pid",
                "--userns",
                "/proc/12345/ns/user",
                "--netns",
                "/proc/12345/ns/net",
            ]
        );
    }

    #[test]
    fn validates_pid_dns_and_pid_file_path() {
        let mut cfg = PastaAttachConfig::new(1, PathBuf::from("/run/user/1000/p.pid"));
        assert!(matches!(
            build_pasta_attach_args(&cfg),
            Err(PastaSyncError::InvalidChildPid(_))
        ));

        cfg.child_pid = 999;
        cfg.dns_forward = "not-an-ip".to_owned();
        assert!(matches!(
            build_pasta_attach_args(&cfg),
            Err(PastaSyncError::InvalidDnsForward(_))
        ));

        cfg.dns_forward = DEFAULT_PASTA_DNS_FORWARD.to_owned();
        cfg.pasta_pid_file = PathBuf::from("relative/pasta.pid");
        assert!(matches!(
            build_pasta_attach_args(&cfg),
            Err(PastaSyncError::InvalidPidFile(_))
        ));

        cfg.pasta_pid_file = PathBuf::from("/run/../etc/pasta.pid");
        assert!(matches!(
            build_pasta_attach_args(&cfg),
            Err(PastaSyncError::InvalidPidFile(_))
        ));

        cfg.pasta_pid_file = PathBuf::from("/run/user/1000/p.pid");
        cfg.no_pidns = true;
        assert!(matches!(
            build_pasta_attach_args(&cfg),
            Err(PastaSyncError::IncompatibleNoPidns)
        ));
    }

    #[test]
    fn documents_udp_conflict_warning() {
        assert!(PASTA_DEFAULT_DISABLED_WARNING.contains("UDP"));
        assert!(PASTA_DEFAULT_DISABLED_WARNING.contains("disabled by default"));
    }
}
