use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_RELAY_PORT_START: u16 = 47584;
pub const DEFAULT_RELAY_PORT_END: u16 = 47599;

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ModeValidationError {
    #[error("Geçersiz köprü arayüz adı: {0}")]
    InvalidBridgeName(String),
    #[error("Geçersiz alt ağ öneki: {0}")]
    InvalidSubnetPrefix(String),
    #[error("relay_ports boş olamaz")]
    EmptyRelayPorts,
    #[error("relay_ports içinde 0 portu kullanılamaz")]
    ZeroRelayPort,
    #[error("Soket veya runtime yolu mutlak olmalıdır: {0}")]
    RelativePath(PathBuf),
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum NetworkMode {
    /// Root-assisted network namespace bridge (`br-split` + cBPF raw UDP relay).
    NetnsBridge {
        bridge_name: String,
        subnet_prefix: String,
        relay_ports: Vec<u16>,
    },
    /// Rootless Unix-socket broker for native Linux / plugin-layer LAN traffic.
    ///
    /// Note: Windows games running under Proton/Wine use `ws2_32` + `wineserver` rather
    /// than direct Linux `libc::sendto`; keep `NetnsBridge` or Goldberg/EOS LAN for Wine.
    UserspaceRelay {
        socket_path: PathBuf,
        relay_ports: Vec<u16>,
        rewrite_broadcast: bool,
    },
    /// Direct host networking without LAN redirection.
    Disabled,
}

fn is_valid_ifname(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 15
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn is_valid_ipv4_prefix(prefix: &str) -> bool {
    let parts: Vec<&str> = prefix.split('.').collect();
    if parts.len() != 3 {
        return false;
    }
    let mut octets = [0u8; 3];
    for (idx, part) in parts.iter().enumerate() {
        if part.is_empty()
            || !part.bytes().all(|b| b.is_ascii_digit())
            || (part.len() > 1 && part.starts_with('0'))
        {
            return false;
        }
        let Ok(val) = part.parse::<u8>() else {
            return false;
        };
        octets[idx] = val;
    }
    (1..=254).contains(&octets[0])
        && octets[0] != 127
        && !(224..=254).contains(&octets[0])
}

fn validate_ports(ports: &[u16]) -> Result<(), ModeValidationError> {
    if ports.is_empty() {
        return Err(ModeValidationError::EmptyRelayPorts);
    }
    if ports.contains(&0) {
        return Err(ModeValidationError::ZeroRelayPort);
    }
    Ok(())
}

impl NetworkMode {
    pub fn validate(&self) -> Result<(), ModeValidationError> {
        match self {
            Self::NetnsBridge {
                bridge_name,
                subnet_prefix,
                relay_ports,
            } => {
                if !is_valid_ifname(bridge_name) {
                    return Err(ModeValidationError::InvalidBridgeName(bridge_name.clone()));
                }
                if !is_valid_ipv4_prefix(subnet_prefix) {
                    return Err(ModeValidationError::InvalidSubnetPrefix(
                        subnet_prefix.clone(),
                    ));
                }
                validate_ports(relay_ports)
            }
            Self::UserspaceRelay {
                socket_path,
                relay_ports,
                ..
            } => {
                if socket_path.as_os_str().is_empty()
                    || !socket_path.is_absolute()
                    || socket_path.as_os_str().len() > crate::MAX_SUN_PATH
                    || socket_path
                        .components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
                {
                    return Err(ModeValidationError::RelativePath(socket_path.clone()));
                }
                validate_ports(relay_ports)
            }
            Self::Disabled => Ok(()),
        }
    }

    pub fn try_default_userspace_relay(runtime_dir: &Path) -> Result<Self, ModeValidationError> {
        if runtime_dir.as_os_str().is_empty() || !runtime_dir.is_absolute() {
            return Err(ModeValidationError::RelativePath(runtime_dir.to_path_buf()));
        }
        let mode = Self::UserspaceRelay {
            socket_path: runtime_dir.join("split-run/lan.sock"),
            relay_ports: (DEFAULT_RELAY_PORT_START..=DEFAULT_RELAY_PORT_END).collect(),
            rewrite_broadcast: true,
        };
        mode.validate()?;
        Ok(mode)
    }

    #[must_use]
    pub fn default_userspace_relay(runtime_dir: &Path) -> Self {
        Self::UserspaceRelay {
            socket_path: runtime_dir.join("split-run/lan.sock"),
            relay_ports: (DEFAULT_RELAY_PORT_START..=DEFAULT_RELAY_PORT_END).collect(),
            rewrite_broadcast: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_netns_and_userspace_modes() {
        let ok_netns = NetworkMode::NetnsBridge {
            bridge_name: "br-split".to_owned(),
            subnet_prefix: "10.200.1".to_owned(),
            relay_ports: vec![47584],
        };
        assert_eq!(ok_netns.validate(), Ok(()));

        let bad_br = NetworkMode::NetnsBridge {
            bridge_name: "way-too-long-bridge-name".to_owned(),
            subnet_prefix: "10.200.1".to_owned(),
            relay_ports: vec![47584],
        };
        assert!(matches!(
            bad_br.validate(),
            Err(ModeValidationError::InvalidBridgeName(_))
        ));

        let bad_prefix = NetworkMode::NetnsBridge {
            bridge_name: "br-split".to_owned(),
            subnet_prefix: "10.200.1.5".to_owned(),
            relay_ports: vec![47584],
        };
        assert!(matches!(
            bad_prefix.validate(),
            Err(ModeValidationError::InvalidSubnetPrefix(_))
        ));

        let bad_port = NetworkMode::NetnsBridge {
            bridge_name: "br-split".to_owned(),
            subnet_prefix: "10.200.1".to_owned(),
            relay_ports: vec![47584, 0],
        };
        assert_eq!(bad_port.validate(), Err(ModeValidationError::ZeroRelayPort));

        assert!(matches!(
            NetworkMode::try_default_userspace_relay(Path::new("rel/runtime")),
            Err(ModeValidationError::RelativePath(_))
        ));
        assert!(NetworkMode::try_default_userspace_relay(Path::new("/run/user/1000")).is_ok());
        for bad_prefix in ["127.0.0", "224.1.2", "254.0.0"] {
            let m = NetworkMode::NetnsBridge {
                bridge_name: "br-split".to_owned(),
                subnet_prefix: bad_prefix.to_owned(),
                relay_ports: vec![47584],
            };
            assert!(matches!(m.validate(), Err(ModeValidationError::InvalidSubnetPrefix(_))), "{bad_prefix}");
        }
        let traversal = NetworkMode::UserspaceRelay {
            socket_path: PathBuf::from("/run/../run/lan.sock"),
            relay_ports: vec![47584],
            rewrite_broadcast: false,
        };
        assert!(matches!(traversal.validate(), Err(ModeValidationError::RelativePath(_))));
    }
}
