// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use split_handler_spec::{CliErrorEnvelope, ErrorCode};
use thiserror::Error;

/// Unified error type for 6-layer VFS, `bwrap`, Landlock, and `seccompiler` operations.
#[derive(Debug, Error)]
pub enum SandboxError {
    #[error("E_VFS_FAILED: {0}")]
    Vfs(String),

    #[error("E_CAPABILITY_DENIED: {0}")]
    CapabilityDenied(String),

    #[error("E_DEPENDENCY_MISSING: {0}")]
    DependencyMissing(String),

    #[error("E_SCHEMA_INVALID: {0}")]
    InvalidConfig(String),

    #[error("E_CAPABILITY_DENIED: Landlock policy error: {0}")]
    Landlock(String),

    #[error("E_CAPABILITY_DENIED: seccomp-bpf policy error: {0}")]
    Seccomp(String),

    #[error("E_VFS_FAILED: I/O error during {context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl SandboxError {
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::Vfs(_) | Self::Io { .. } => ErrorCode::VfsFailed,
            Self::CapabilityDenied(_) | Self::Landlock(_) | Self::Seccomp(_) => {
                ErrorCode::CapabilityDenied
            }
            Self::DependencyMissing(_) => ErrorCode::DependencyMissing,
            Self::InvalidConfig(_) => ErrorCode::SchemaInvalid,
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
