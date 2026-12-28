// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use split_handler_spec::{CliErrorEnvelope, ErrorCode};
use thiserror::Error;

/// Error type for `.sgh` packaging, forbidden-binary checks, `recipe.lock` caching, and signing.
#[derive(Debug, Error)]
pub enum TrustError {
    #[error("E_FORBIDDEN_BINARY: forbidden binary or script in .sgh package: {path} ({reason})")]
    ForbiddenBinary { path: String, reason: String },

    #[error("E_SIGNATURE_INVALID: {0}")]
    SignatureInvalid(String),

    #[error("E_SCHEMA_INVALID: {0}")]
    InvalidArchive(String),

    #[error("E_SCHEMA_INVALID: {0}")]
    Schema(String),

    #[error("E_CAPABILITY_DENIED: {0}")]
    CapabilityDenied(String),

    #[error("E_DEPENDENCY_MISSING: {0}")]
    MissingArtifact(String),

    #[error("E_SCHEMA_INVALID: I/O error during {context}: {source}")]
    Io {
        context: String,
        #[source]
        source: std::io::Error,
    },
}

impl TrustError {
    pub fn io(context: impl Into<String>, source: std::io::Error) -> Self {
        Self::Io {
            context: context.into(),
            source,
        }
    }

    pub const fn code(&self) -> ErrorCode {
        match self {
            Self::ForbiddenBinary { .. } => ErrorCode::ForbiddenBinary,
            Self::SignatureInvalid(_) => ErrorCode::SignatureInvalid,
            Self::CapabilityDenied(_) => ErrorCode::CapabilityDenied,
            Self::MissingArtifact(_) => ErrorCode::DependencyMissing,
            Self::InvalidArchive(_) | Self::Schema(_) | Self::Io { .. } => ErrorCode::SchemaInvalid,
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

impl From<split_handler_spec::SpecError> for TrustError {
    fn from(err: split_handler_spec::SpecError) -> Self {
        Self::Schema(err.to_string())
    }
}
