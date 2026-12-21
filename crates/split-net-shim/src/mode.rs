use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DEFAULT_RELAY_PORT_START: u16 = 47584;
pub const DEFAULT_RELAY_PORT_END: u16 = 47599;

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

impl NetworkMode {
    #[must_use]
    pub fn default_userspace_relay(runtime_dir: &Path) -> Self {
        Self::UserspaceRelay {
            socket_path: runtime_dir.join("split-run/lan.sock"),
            relay_ports: (DEFAULT_RELAY_PORT_START..=DEFAULT_RELAY_PORT_END).collect(),
            rewrite_broadcast: true,
        }
    }
}
