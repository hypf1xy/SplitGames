// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! MCP 2026-07-28 server for the nine §6.9 tools. All tools return
//! `structuredContent` via `Json<T>`; `outputSchema` is generated from the
//! same Rust types (JSON Schema 2020-12, via rmcp's `schemars` feature).

use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::{Json, tool, tool_handler, tool_router};

use crate::backends::Backends;
use crate::tools::{
    CaptureTileScreenshotInput, DiffGameUpdateInput, DiffLogsInput, DryRunMatrixInput,
    InspectBinaryInput, LaunchHeadlessSmokeInput, PlanAndDiffInput, ProbeGameInput,
    ValidateRecipeInput, capture_tile_screenshot, diff_game_update, diff_logs, dry_run_matrix,
    inspect_binary, launch_headless_smoke, plan_and_diff, probe_game, validate_recipe,
};

#[derive(Clone)]
pub struct SplitMcpServer {
    tool_router: ToolRouter<Self>,
    backends: Backends,
}

impl SplitMcpServer {
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
            backends: Backends::from_env(),
    }
    }

    pub fn with_backends(backends: Backends) -> Self {
        Self {
            tool_router: Self::tool_router(),
            backends,
        }
    }
}

impl Default for SplitMcpServer {
    fn default() -> Self {
        Self::new()
    }
}

#[tool_handler(router = self.tool_router, instructions = "SplitGames MCP: recipe validation, offline plan/matrix simulation, static binary inspection and fail-closed smoke/screenshot backends. No tool launches a game.")]
impl rmcp::ServerHandler for SplitMcpServer {}

#[tool_router(router = tool_router, vis = "pub")]
impl SplitMcpServer {
    #[tool(
        name = "splitgames_validate_recipe",
        description = "Validate a recipe.toml v2 (parse + builtin-mixin resolution). Invalid recipes return valid=false in structuredContent, not a transport error.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn splitgames_validate_recipe(
        &self,
        Parameters(input): Parameters<ValidateRecipeInput>,
    ) -> Result<Json<crate::tools::ValidateRecipeOutput>, rmcp::ErrorData> {
        tokio::task::spawn_blocking(move || validate_recipe(&input)).await.map(|r| r.map(Json).map_err(Into::into)).unwrap_or_else(|_| Err(rmcp::ErrorData::internal_error("spawn_blocking failed", None)))
    }

    #[tool(
        name = "splitgames_plan_and_diff",
        description = "Compile a deterministic plan.lock (no side effects) and optionally diff it against a saved plan.lock.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn splitgames_plan_and_diff(
        &self,
        Parameters(input): Parameters<PlanAndDiffInput>,
    ) -> Result<Json<crate::tools::PlanAndDiffOutput>, rmcp::ErrorData> {
        let backends = self.backends.clone(); tokio::task::spawn_blocking(move || plan_and_diff(&input, &backends)).await.map(|r| r.map(Json).map_err(Into::into)).unwrap_or_else(|_| Err(rmcp::ErrorData::internal_error("spawn_blocking failed", None)))
    }

    #[tool(
        name = "splitgames_dry_run_matrix",
        description = "Offline dry-run matrix over supported players/resolutions/compositors (no game launch). Unsupported axes are rejected.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn splitgames_dry_run_matrix(
        &self,
        Parameters(input): Parameters<DryRunMatrixInput>,
    ) -> Result<Json<crate::tools::DryRunMatrixOutput>, rmcp::ErrorData> {
        let backends = self.backends.clone(); tokio::task::spawn_blocking(move || dry_run_matrix(&input, &backends)).await.map(|r| r.map(Json).map_err(Into::into)).unwrap_or_else(|_| Err(rmcp::ErrorData::internal_error("spawn_blocking failed", None)))
    }

    #[tool(
        name = "splitgames_inspect_binary",
        description = "Statically inspect a PE/ELF binary (64 MiB cap, symlink rejected): format, imports, engine guess, anti-cheat markers, recommended mixins. Detection only.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn splitgames_inspect_binary(
        &self,
        Parameters(input): Parameters<InspectBinaryInput>,
    ) -> Result<Json<crate::tools::InspectBinaryOutput>, rmcp::ErrorData> {
        tokio::task::spawn_blocking(move || inspect_binary(&input)).await.map(|r| r.map(Json).map_err(Into::into)).unwrap_or_else(|_| Err(rmcp::ErrorData::internal_error("spawn_blocking failed", None)))
    }

    #[tool(
        name = "splitgames_probe_game",
        description = "Static-only probe: layout scan + binary inspection, confidence-scored draft recipe.toml. No live trace collection and no waiting; duration_sec is validated only.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn splitgames_probe_game(
        &self,
        Parameters(input): Parameters<ProbeGameInput>,
    ) -> Result<Json<crate::tools::ProbeOutput>, rmcp::ErrorData> {
        let backends = self.backends.clone(); tokio::task::spawn_blocking(move || probe_game(&input, &backends)).await.map(|r| r.map(Json).map_err(Into::into)).unwrap_or_else(|_| Err(rmcp::ErrorData::internal_error("spawn_blocking failed", None)))
    }

    #[tool(
        name = "splitgames_launch_headless_smoke",
        description = "Headless smoke backend. Fail-closed in this build (no gamescope/game launch); returns status=unavailable. Real runs are P3-03.",
        annotations(read_only_hint = false, destructive_hint = false, idempotent_hint = false, open_world_hint = false)
    )]
    pub async fn splitgames_launch_headless_smoke(
        &self,
        Parameters(input): Parameters<LaunchHeadlessSmokeInput>,
    ) -> Result<Json<crate::tools::SmokeOutput>, rmcp::ErrorData> {
        let backends = self.backends.clone(); tokio::task::spawn_blocking(move || launch_headless_smoke(&input, &backends)).await.map(|r| r.map(Json).map_err(Into::into)).unwrap_or_else(|_| Err(rmcp::ErrorData::internal_error("spawn_blocking failed", None)))
    }

    #[tool(
        name = "splitgames_diff_game_update",
        description = "Compare a recipe against a game directory: exe SHA-256/build change, AOB patch mismatches, missing paths. Never applies patches.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn splitgames_diff_game_update(
        &self,
        Parameters(input): Parameters<DiffGameUpdateInput>,
    ) -> Result<Json<crate::tools::DiffGameUpdateOutput>, rmcp::ErrorData> {
        tokio::task::spawn_blocking(move || diff_game_update(&input)).await.map(|r| r.map(Json).map_err(Into::into)).unwrap_or_else(|_| Err(rmcp::ErrorData::internal_error("spawn_blocking failed", None)))
    }

    #[tool(
        name = "splitgames_diff_logs",
        description = "Diff two NDJSON run logs: added errors and missing events (sorted, deterministic).",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn splitgames_diff_logs(
        &self,
        Parameters(input): Parameters<DiffLogsInput>,
    ) -> Result<Json<crate::tools::DiffLogsOutput>, rmcp::ErrorData> {
        tokio::task::spawn_blocking(move || diff_logs(&input)).await.map(|r| r.map(Json).map_err(Into::into)).unwrap_or_else(|_| Err(rmcp::ErrorData::internal_error("spawn_blocking failed", None)))
    }

    #[tool(
        name = "splitgames_capture_tile_screenshot",
        description = "Capture a tile screenshot for a running session. Fail-closed in this build (no Wayland capture); real capture needs hardware testing.",
        annotations(read_only_hint = true, destructive_hint = false, idempotent_hint = true, open_world_hint = false)
    )]
    pub async fn splitgames_capture_tile_screenshot(
        &self,
        Parameters(input): Parameters<CaptureTileScreenshotInput>,
    ) -> Result<Json<crate::tools::ScreenshotOutput>, rmcp::ErrorData> {
        let backends = self.backends.clone(); tokio::task::spawn_blocking(move || capture_tile_screenshot(&input, &backends)).await.map(|r| r.map(Json).map_err(Into::into)).unwrap_or_else(|_| Err(rmcp::ErrorData::internal_error("spawn_blocking failed", None)))
    }
}
