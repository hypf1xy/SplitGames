// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use split_handler_spec::{CliErrorEnvelope, ErrorCode};
use thiserror::Error;

/// Unified error type for DAG orchestration, readiness probes, gamescope watchdog, and rollback.
#[derive(Debug, Error)]
pub enum OrchestratorError {
    #[error("E_READY_TIMEOUT: {0}")]
    ReadyTimeout(String),

    #[error("E_PROBE_FAILED: {0}")]
    ProbeFailed(String),

    #[error("E_VFS_FAILED: {0}")]
    Overlay(String),

    #[error("E_NETNS_FAILED: {0}")]
    Mesh(String),

    #[error("E_CAPABILITY_DENIED: {0}")]
    CapabilityDenied(String),

    #[error("E_SCHEMA_INVALID: {0}")]
    InvalidConfig(String),

    #[error("E_DEPENDENCY_MISSING: {0}")]
    DependencyMissing(String),

    #[error("E_IO_FAILED: I/O error during {context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("E_SEAT_CRASHED: seat {seat} exited unexpectedly with code {exit_code:?}: {detail}")]
    SeatCrashed {
        seat: u8,
        exit_code: Option<i32>,
        detail: String,
    },

    #[error("E_INVALID_TRANSITION: invalid state transition from {from} to {to}: {reason}")]
    InvalidTransition {
        from: String,
        to: String,
        reason: String,
    },

    #[error("E_INTERRUPTED: session interrupted by {signal}")]
    Interrupted { signal: String },
}

impl OrchestratorError {
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::ReadyTimeout(_) => ErrorCode::ReadyTimeout,
            Self::ProbeFailed(_) => ErrorCode::ProbeFailed,
            Self::SeatCrashed { .. } => ErrorCode::SeatCrashed,
            Self::InvalidTransition { .. } => ErrorCode::InvalidTransition,
            Self::Interrupted { .. } => ErrorCode::Interrupted,
            Self::Overlay(_) => ErrorCode::VfsFailed,
            Self::Io { .. } => ErrorCode::IoFailed,
            Self::Mesh(_) => ErrorCode::NetnsFailed,
            Self::CapabilityDenied(_) => ErrorCode::CapabilityDenied,
            Self::InvalidConfig(_) => ErrorCode::SchemaInvalid,
            Self::DependencyMissing(_) => ErrorCode::DependencyMissing,
        }
    }

    pub const fn exit_code(&self) -> u8 {
        self.code().exit_code()
    }

    pub fn to_cli_envelope(&self, stage: impl Into<String>) -> CliErrorEnvelope {
        let code = self.code();
        let suggestion = match self {
            Self::DependencyMissing(msg) => Some(format!(
                "Install or enable the missing dependency: {msg}"
            )),
            Self::CapabilityDenied(msg) => Some(format!(
                "Reduce the requested capability or grant it in the recipe: {msg}"
            )),
            Self::ReadyTimeout(_) => Some("Increase the readiness timeout or check the child log.".into()),
            Self::SeatCrashed { .. } => Some("Check the seat log and restart the session.".into()),
            Self::InvalidTransition { .. } => Some("Do not force state transitions; restart the session.".into()),
            Self::ProbeFailed(msg) => Some(format!("Re-probe readiness and check the child log: {msg}")),
            Self::Overlay(msg) => Some(format!("Check overlay mount permissions and free space: {msg}")),
            Self::Mesh(msg) => Some(format!("Check netns/relay setup and firewall rules: {msg}")),
            Self::InvalidConfig(msg) => Some(format!("Fix the recipe/config: {msg}")),
            Self::Io { context, .. } => Some(format!("Check I/O during {context} (permissions, disk space).")),
            Self::Interrupted { signal } => Some(format!("Session was interrupted by {signal}; restart cleanly.")),
        };
        CliErrorEnvelope {
            schema: CliErrorEnvelope::SCHEMA.to_string(),
            code,
            exit_code: code.exit_code(),
            stage: stage.into(),
            message: self.to_string(),
            suggestion,
        }
    }
}
