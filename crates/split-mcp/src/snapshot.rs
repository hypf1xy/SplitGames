// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Deterministic `tools/list` snapshot for CI drift detection (§6.9).
//! Regenerate with: `UPDATE_MCP_SNAPSHOT=1 cargo test -p split-mcp --test snapshot_drift`

use crate::server::SplitMcpServer;

pub fn tools_snapshot_json() -> Result<String, serde_json::Error> {
    let tools = SplitMcpServer::tool_router().list_all();
    let mut rendered = serde_json::to_string_pretty(&tools)?;
    rendered.push('\n');
    Ok(rendered)
}
