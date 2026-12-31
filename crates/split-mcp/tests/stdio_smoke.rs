// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Spawns the real `split-mcp` binary over stdio: initialize, tools/list,
//! and one read-only tools/call. No game is launched.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};

fn read_response(reader: &mut BufReader<std::process::ChildStdout>) -> serde_json::Value {
    let mut line = String::new();
    reader.read_line(&mut line).expect("read stdio response");
    serde_json::from_str(&line).expect("response is JSON")
}

#[test]
fn stdio_initialize_list_and_call_validate_recipe() {
    let td = tempfile::tempdir().unwrap();
    let recipe_path = td.path().join("recipe.toml");
    std::fs::write(
        &recipe_path,
        r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "test-game"
name = "Test Game"
version = "1.0.0"
min_players = 1
max_players = 2
[capabilities]
network = "none"
allow_wasm_plugin = false
allow_unsandboxed_helper = false
[launch]
exe = "game.exe"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
[vfs]
layers = []
"#,
    )
    .expect("write recipe");

    let mut child: Child = Command::new(env!("CARGO_BIN_EXE_split-mcp"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn split-mcp");
    let stdin = child.stdin.as_mut().expect("stdin");
    let mut reader = BufReader::new(child.stdout.take().expect("stdout"));

    stdin
        .write_all(br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2026-07-28","capabilities":{},"clientInfo":{"name":"stdio-smoke","version":"0.1.0"}}}"#)
        .expect("send initialize");
    stdin.write_all(b"\n").expect("send newline");
    let init = read_response(&mut reader);
    assert_eq!(init.get("id").and_then(|v| v.as_i64()), Some(1));
    assert!(init.get("result").is_some(), "initialize result present");

    stdin
        .write_all(b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n")
        .expect("send initialized notification");

    stdin
        .write_all(b"{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\",\"params\":{}}\n")
        .expect("send tools/list");
    let list = read_response(&mut reader);
    let tools = list
        .get("result")
        .and_then(|r| r.get("tools"))
        .and_then(|v| v.as_array())
        .expect("tools array");
    assert_eq!(tools.len(), 9, "nine §6.9 tools");

    let call = serde_json::json!({
        "jsonrpc": "2.0",
        "id": 3,
        "method": "tools/call",
        "params": {
            "name": "splitgames_validate_recipe",
            "arguments": { "path": recipe_path.to_string_lossy() }
        }
    });
    stdin.write_all(format!("{call}\n").as_bytes()).expect("send tools/call");
    let call_result = read_response(&mut reader);
    let structured = call_result
        .get("result")
        .and_then(|r| r.get("structuredContent"))
        .expect("structuredContent present");
    assert_eq!(structured.get("valid").and_then(|v| v.as_bool()), Some(true));

    let _ = child.kill();
    let _ = child.wait();
}
