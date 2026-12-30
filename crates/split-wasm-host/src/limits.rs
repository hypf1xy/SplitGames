// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Resource ceilings for `split-wasm-host` (Handler Rework Section 6.6):
//! 64 MiB linear memory, fuel + epoch interruption, per-hook time budgets.

pub const MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_READ_BYTES: usize = 16 * 1024 * 1024;
pub const MAX_WRITE_BYTES: usize = 16 * 1024 * 1024;

/// Hook names accepted on the CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookKind {
    BeforeLaunch,
    OnReady,
    OnSeatResized,
    OnTeardown,
}

impl HookKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BeforeLaunch => "before-launch",
            Self::OnReady => "on-ready",
            Self::OnSeatResized => "on-seat-resized",
            Self::OnTeardown => "on-teardown",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "before-launch" => Some(Self::BeforeLaunch),
            "on-ready" => Some(Self::OnReady),
            "on-seat-resized" => Some(Self::OnSeatResized),
            "on-teardown" => Some(Self::OnTeardown),
            _ => None,
        }
    }

    pub const fn is_async(self) -> bool {
        matches!(self, Self::OnReady | Self::OnSeatResized)
    }

    /// Per-hook wall-clock budget (ms) and default fuel budget.
    pub const fn budget(self) -> (u64, u64) {
        match self {
            Self::BeforeLaunch => (5_000, 5_000_000),
            Self::OnReady => (60_000, 50_000_000),
            Self::OnSeatResized => (3_000, 3_000_000),
            Self::OnTeardown => (5_000, 5_000_000),
        }
    }
}
