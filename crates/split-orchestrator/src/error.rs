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

    #[error("E_VFS_FAILED: I/O error during {context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },

    #[error("E_PROBE_FAILED: seat {seat} exited unexpectedly with code {exit_code:?}: {detail}")]
    SeatCrashed {
        seat: u8,
        exit_code: Option<i32>,
        detail: String,
    },

    #[error("E_PROBE_FAILED: invalid state transition from {from} to {to}: {reason}")]
    InvalidTransition {
        from: String,
        to: String,
        reason: String,
    },

    #[error("E_PROBE_FAILED: session interrupted by {signal}")]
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
            Self::ProbeFailed(_)
            | Self::SeatCrashed { .. }
            | Self::InvalidTransition { .. }
            | Self::Interrupted { .. } => ErrorCode::ProbeFailed,
            Self::Overlay(_) | Self::Io { .. } => ErrorCode::VfsFailed,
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
        CliErrorEnvelope {
            schema: CliErrorEnvelope::SCHEMA.to_string(),
            code,
            exit_code: code.exit_code(),
            stage: stage.into(),
            message: self.to_string(),
            suggestion: None,
        }
    }
}
