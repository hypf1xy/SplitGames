// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! P3-03: real smoke backend exercised only against stub `gamescope` and
//! stub child scripts — no real gamescope or game is launched.

use std::os::unix::fs::PermissionsExt;

use split_mcp::backends::{GamescopeSmokeBackend, SmokeBackend};

fn write_executable(path: &std::path::Path, body: &str) {
    std::fs::write(path, body).expect("write stub");
    let mut perms = std::fs::metadata(path).expect("stub metadata").permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).expect("chmod stub");
}

// Skips leading gamescope options, then runs the sentinel recorder (`sh -c`).
const STUB_PASSTHROUGH: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  if [ "$1" = "--" ]; then shift; break; fi
  shift
done
exec "$@"
"#;

// Runs the sentinel recorder (child exit code is recorded), then masks it
// with exit 0 — like gamescope 3.17.0 #2540. The backend must trust the
// sentinel, not the raw exit code.
const STUB_MASKING: &str = r#"#!/bin/sh
while [ $# -gt 0 ]; do
  if [ "$1" = "--" ]; then shift; break; fi
  shift
done
"$@"
exit 0
"#;

fn recipe_with_child(td: &tempfile::TempDir) -> std::path::PathBuf {
    let recipe = r#"schema = "splitgames.recipe/v2"
[meta]
slug = "smoke-test"
name = "Smoke Test"
version = "1.0.0"
min_players = 1
max_players = 2
[capabilities]
network = "none"
allow_wasm_plugin = false
allow_unsandboxed_helper = false
[launch]
exe = "child.sh"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
[vfs]
layers = []
"#;
    let path = td.path().join("recipe.toml");
    std::fs::write(&path, recipe).expect("write recipe");
    path
}

fn backend_with_stub(td: &tempfile::TempDir, stub_body: &str) -> GamescopeSmokeBackend {
    let stub = td.path().join("gamescope-stub");
    write_executable(&stub, stub_body);
    GamescopeSmokeBackend {
        program: stub.to_string_lossy().into_owned(),
    }
}

#[test]
fn smoke_backend_passes_when_child_exits_zero() {
    let td = tempfile::tempdir().unwrap();
    write_executable(&td.path().join("child.sh"), "#!/bin/sh\nexit 0\n");
    let backend = backend_with_stub(&td, STUB_PASSTHROUGH);
    let out = backend
        .launch(&recipe_with_child(&td), 1, 30)
        .expect("smoke passes");
    assert_eq!(out.status, "passed");
    assert_eq!(out.child_exit_code, Some(0));
    assert_eq!(out.reached_state, "headless");
    assert!(out.failed_stage.is_none());
}

#[test]
fn smoke_backend_uses_sentinel_when_gamescope_masks_exit() {
    let td = tempfile::tempdir().unwrap();
    write_executable(&td.path().join("child.sh"), "#!/bin/sh\nexit 3\n");
    let backend = backend_with_stub(&td, STUB_MASKING);
    let out = backend
        .launch(&recipe_with_child(&td), 1, 30)
        .expect("smoke fails via sentinel");
    assert_eq!(out.status, "failed");
    assert_eq!(out.child_exit_code, Some(3), "#2540: raw exit 0 must not win");
    assert_eq!(out.failed_stage.as_deref(), Some("child_exit"));
}

#[test]
fn smoke_backend_times_out_and_kills_child() {
    let td = tempfile::tempdir().unwrap();
    write_executable(&td.path().join("child.sh"), "#!/bin/sh\nsleep 10\n");
    let backend = backend_with_stub(&td, STUB_PASSTHROUGH);
    let out = backend
        .launch(&recipe_with_child(&td), 1, 1)
        .expect("smoke timeout");
    assert_eq!(out.status, "failed");
    assert_eq!(out.failed_stage.as_deref(), Some("timeout"));
    assert!(out.elapsed_ms >= 1000);
}
