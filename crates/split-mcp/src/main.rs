// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `split-mcp` binary: stdio MCP server with a 1 MiB message cap (§6.9).
//! No HTTP transport; no remote `$ref` fetching.

use rmcp::ServiceExt;
use rmcp::transport::async_rw::AsyncRwTransport;
use rmcp::transport::stdio_pipes;

use split_mcp::MAX_MESSAGE_BYTES;
use split_mcp::SplitMcpServer;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (reader, writer) = stdio_pipes();
    let transport = AsyncRwTransport::<rmcp::RoleServer, _, _>::new(reader, writer)
        .with_max_line_length(MAX_MESSAGE_BYTES);
    let running = SplitMcpServer::new().serve(transport).await?;
    running.waiting().await?;
    Ok(())
}
