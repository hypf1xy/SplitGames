---
trigger: glob
globs: "**/crates/split-mcp/**, **/schemas/mcp-tools.snapshot.json"
description: "rmcp 3.17.0, stdio 1 MiB cap, 9 §6.9 tools, and fail-closed backend rules for split-mcp."
---

# split-mcp Rules

- `rmcp 3.17.0`, `default-features = false`, features `server`/`macros`/`schemars`/`transport-io` only; `chrono` stays off (RUSTSEC-2026-0543).
- Stdio only, 1 MiB message cap (`AsyncRwTransport::with_max_line_length`). No HTTP transport, no remote `$ref` fetching (SSRF).
- All 9 §6.9 tools: JSON Schema 2020-12 `inputSchema`/`outputSchema` (`additionalProperties: false`), `structuredContent`, explicit `annotations` (`destructiveHint: false`).
- Backends are injectable traits with fail-closed defaults: no game/gamescope launch, no live trace collection, no Wayland capture. Real smoke/capture backends are P3-03/hardware-gated.
- `schemas/mcp-tools.snapshot.json` drift test (`UPDATE_MCP_SNAPSHOT=1` to regenerate); keep tool registration as the single source.
- Separate binary (`[[bin]] split-mcp`), not a `split-cli` multicall dispatch. Packaging (`install.sh`/PKGBUILD/AppImage) is P3-06.
