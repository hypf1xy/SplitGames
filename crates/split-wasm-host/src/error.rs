// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Host errors. Exit codes continue the Section 6.11 sequence used by
//! `split-orchestrator` (50/51); wasm-host uses 52+.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum WasmHostError {
    #[error("usage error: {0}")]
    Usage(String),
    #[error("capabilities.allow_wasm_plugin is false")]
    CapabilityDisabled,
    #[error("unsigned .wasm rejected (signed-only by default; pass --allow-unsigned only for local tests)")]
    Unsigned,
    #[error("policy-denied: {0}")]
    PolicyDenied(String),
    #[error("invalid argument: {0}")]
    InvalidArgument(String),
    #[error("io error: {0}")]
    Io(String),
    #[error("guest trap: {0}")]
    Trap(String),
    #[error("guest timeout")]
    Timeout,
    #[error("guest handler-error: {0}")]
    Guest(String),
    #[error("wasm-hooks feature is disabled; rebuild with --features wasm-hooks")]
    FeatureDisabled,
}

impl WasmHostError {
    pub const fn exit_code(&self) -> i32 {
        match self {
            Self::Usage(_) => 2,
            Self::FeatureDisabled => 2,
            Self::CapabilityDisabled => 52,
            Self::Unsigned => 53,
            Self::PolicyDenied(_) => 52,
            Self::InvalidArgument(_) => 2,
            Self::Io(_) => 1,
            Self::Trap(_) => 54,
            Self::Timeout => 55,
            Self::Guest(_) => 54,
        }
    }
}
