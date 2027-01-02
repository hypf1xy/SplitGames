pub mod broker;
pub mod mode;
pub mod protocol;

/// Maximum `sockaddr_un.sun_path` length (107 bytes + NUL in a 108-byte field).
pub const MAX_SUN_PATH: usize = 107;

pub use broker::{BrokerError, UserspaceRelayBroker};
pub use mode::{DEFAULT_RELAY_PORT_END, DEFAULT_RELAY_PORT_START, NetworkMode};
pub use protocol::{
    FrameIoError, HEADER_LEN, MAX_PAYLOAD_LEN, MsgType, PROTO_VERSION, ProtocolError, RelayFrame,
    read_frame, write_frame,
};
