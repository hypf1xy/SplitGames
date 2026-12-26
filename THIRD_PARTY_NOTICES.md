<!--
SPDX-FileCopyrightText: 2026 SplitGames Contributors
SPDX-License-Identifier: GPL-3.0-or-later
-->

# Third-Party Notices and License Provenance

## Legacy MIT Baseline

SplitGames releases up through `v3.4.15` (commit `5a28547`) were published under the MIT License.
Per `docs/specs/DECISIONS.md`, active development continues under `GPL-3.0-or-later`, while the original MIT license text is preserved at `LICENSES/MIT.txt` for those foundational contributions.

## External Runtime Tools (Invoked Out-of-Process Only)

SplitGames invokes external system tools via `std::process::Command` and never embeds or links their source code or binaries in this repository:

| Tool | Upstream License | Boundary |
| :--- | :--- | :--- |
| `gamescope` | `BSD-2-Clause` / `BSD-3-Clause` | External Wayland micro-compositor process |
| `bubblewrap` (`bwrap`) | `LGPL-2.1-or-later` | External unprivileged sandbox process |
| `fuse-overlayfs` | `GPL-2.0-only` | External FUSE overlay process (not linked) |
| `passt` / `pasta` | `GPL-2.0-or-later AND BSD-3-Clause` | External rootless network namespace process |
| `Detanup01/gbe_fork` | `LGPL-3.0` | Never bundled; user-fetched at runtime with SHA-256 verification |

## Rust Crate Dependencies

All Rust crate dependencies are declared in `Cargo.toml` / `Cargo.lock` and audited against `deny.toml` (`cargo deny check`) and `cargo audit`.
