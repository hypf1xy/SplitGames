// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::future::Future;
use std::pin::Pin;

use split_handler_spec::LobbyJoinMethod;

use crate::error::OrchestratorError;

/// Sub-state machine for the optional lobby phase (Section 6.4):
/// host opens first, waits for `host_ready`, then seats join sequentially
/// and `peers_discovered` is verified before the session becomes `Active`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LobbyState {
    Idle,
    HostReady,
    Joining,
    Verified,
    Failed,
}

impl LobbyState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::HostReady => "host_ready",
            Self::Joining => "joining",
            Self::Verified => "verified",
            Self::Failed => "failed",
        }
    }

    pub const fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::Idle, Self::HostReady)
                | (Self::HostReady, Self::Joining)
                | (Self::HostReady, Self::Verified)
                | (Self::HostReady, Self::Failed)
                | (Self::Joining, Self::Joining)
                | (Self::Joining, Self::Verified)
                | (Self::Joining, Self::Failed)
                | (Self::Verified, Self::Failed)
                | (Self::Failed, Self::Idle)
                | (Self::Failed, Self::HostReady)
                | (Self::Idle, Self::Failed)
        )
    }
}

/// Tells a non-host seat to join the host's lobby using `join_method`.
/// Real implementations drive CLI args / console commands / config files;
/// virtual input macros are forbidden for anti-cheat games (fail-closed).
pub trait LobbyJoiner: Send + Sync {
    fn join_seat<'a>(
        &'a self,
        seat: u8,
        host_seat: u8,
        join_method: LobbyJoinMethod,
    ) -> Pin<Box<dyn Future<Output = Result<(), OrchestratorError>> + Send + 'a>>;
}

/// Returns verified peer seat IDs discovered by the host seat (e.g. UDP
/// discovery). Must not include `host_seat` and must be duplicate-free.
pub trait PeerDiscovery: Send + Sync {
    fn discovered_peers<'a>(
        &'a self,
        host_seat: u8,
    ) -> Pin<Box<dyn Future<Output = Result<Vec<u8>, OrchestratorError>> + Send + 'a>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lobby_state_allows_expected_edges_and_rejects_skips() {
        assert!(LobbyState::Idle.can_transition_to(LobbyState::HostReady));
        assert!(LobbyState::HostReady.can_transition_to(LobbyState::Joining));
        assert!(LobbyState::Joining.can_transition_to(LobbyState::Verified));
        assert!(LobbyState::Verified.can_transition_to(LobbyState::Failed));
        assert!(LobbyState::Failed.can_transition_to(LobbyState::Idle));
        assert!(LobbyState::Failed.can_transition_to(LobbyState::HostReady));
        assert!(LobbyState::HostReady.can_transition_to(LobbyState::Verified));
        assert!(LobbyState::Joining.can_transition_to(LobbyState::Joining));
        assert!(LobbyState::Joining.can_transition_to(LobbyState::Failed));
        assert!(!LobbyState::Idle.can_transition_to(LobbyState::Verified));
        assert!(!LobbyState::Verified.can_transition_to(LobbyState::Joining));
        assert_eq!(LobbyState::HostReady.as_str(), "host_ready");
    }
}
