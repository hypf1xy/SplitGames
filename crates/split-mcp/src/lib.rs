// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `split-mcp`: stdio MCP 2026-07-28 server for SplitGames (P3-02).
//!
//! Tools are offline or fail-closed by default: no tool launches a game.
//! `launch_headless_smoke` and `capture_tile_screenshot` have fail-closed
//! default backends; `probe_game` is static-only.

pub mod backends;
pub mod error;
pub mod server;
pub mod snapshot;
pub mod tools;

pub use error::MAX_MESSAGE_BYTES;
pub use server::SplitMcpServer;
