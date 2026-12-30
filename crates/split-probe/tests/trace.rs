// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::Path;

use split_handler_spec::{parse_recipe_toml, validate_recipe};
use split_probe::{
    BinaryFormat, DraftOptions, EngineGuess, PathKind, SdkKind, StaticInspect, TraceProto,
    build_report, classify_import, classify_path, confidence, inspect_binary_bytes, merge_facts,
    parse_fanotify_jsonl, parse_strace, parse_winedebug, render_draft_recipe,
};

fn game_root() -> &'static Path {
    Path::new("/games/demo")
}

#[test]
fn strace_parses_files_and_ports_with_proto_tracking() {
    let text = r#"
open("/games/demo/config.ini", O_RDONLY) = 3
openat(AT_FDCWD, "/games/demo/saves/slot1.dat", O_RDWR) = 4
socket(AF_INET, SOCK_DGRAM, 0) = 5
bind(5, sockaddr_in {sin_family=AF_INET, sin_port=htons(47584)}, 16) = 0
socket(AF_INET, SOCK_STREAM, 0) = 6
connect(6, sockaddr_in {sin_family=AF_INET, sin_port=htons(7777)}, 16) = 0
"#;
    let facts = parse_strace(text, game_root());
    assert_eq!(facts.config_paths.len(), 1);
    assert_eq!(facts.config_paths[0].kind, PathKind::Game);
    assert_eq!(facts.save_paths.len(), 1);
    assert_eq!(facts.save_paths[0].kind, PathKind::Game);
    assert_eq!(
        facts.ports,
        vec![
            split_probe::ObservedPort { proto: TraceProto::Tcp, port: 7777 },
            split_probe::ObservedPort { proto: TraceProto::Udp, port: 47584 },
        ]
    );
}

#[test]
fn winedebug_parses_file_sync_and_winsock() {
    let text = r#"
file: "C:\\Users\\yasin\\AppData\\Roaming\\Demo\\config.ini" opened
sync: CreateMutex(0, 0, "Local\\DemoSingleInstance")
sync: CreateMutex(0, 0, "EasyAntiCheatMutex")
winsock: bind SOCK_DGRAM sin_port=htons(47584)
"#;
    let facts = parse_winedebug(text, game_root());
    assert_eq!(facts.config_paths.len(), 1);
    assert_eq!(facts.config_paths[0].kind, PathKind::Windata);
    assert_eq!(facts.mutexes.len(), 2);
    assert!(facts.anti_tamper_hints.contains(&"EasyAntiCheatMutex".to_owned()));
    assert_eq!(
        facts.ports,
        vec![split_probe::ObservedPort { proto: TraceProto::Udp, port: 47584 }]
    );
}

#[test]
fn fanotify_jsonl_filters_by_mask_and_classifies_home() {
    let text = r#"{"path": "/home/yasin/.local/share/Demo/saves/slot1.dat", "mask": "FAN_OPEN", "pid": 42}
{"path": "/home/yasin/.local/share/Demo/other.dat", "mask": "FAN_CLOSE", "pid": 42}
"#;
    let facts = parse_fanotify_jsonl(text, game_root()).unwrap();
    assert_eq!(facts.save_paths.len(), 1);
    assert_eq!(facts.save_paths[0].kind, PathKind::Home);
    assert_eq!(
        facts.save_paths[0].rel_after_marker.as_deref(),
        Some(".local/share/Demo/saves/slot1.dat")
    );
    assert!(parse_fanotify_jsonl("{not json}\n", game_root()).is_err());
}

#[test]
fn classify_path_distinguishes_roots() {
    assert_eq!(classify_path("/games/demo/x.ini", game_root()), PathKind::Game);
    assert_eq!(
        classify_path("/home/yasin/AppData/Local/x.ini", game_root()),
        PathKind::Windata
    );
    assert_eq!(
        classify_path("/home/yasin/.wine/drive_c/x.ini", game_root()),
        PathKind::Prefix
    );
    assert_eq!(
        classify_path("/home/yasin/.config/x.ini", game_root()),
        PathKind::Home
    );
    assert_eq!(classify_path("/tmp/x.ini", game_root()), PathKind::External);
}

#[test]
fn import_classification_detects_sdk_and_anticheat() {
    assert_eq!(
        classify_import("steam_api64.dll"),
        (None, Some(SdkKind::Steam), false)
    );
    assert_eq!(
        classify_import("UnityPlayer.dll"),
        (Some(EngineGuess::Unity), None, false)
    );
    assert_eq!(
        classify_import("EasyAntiCheat.dll"),
        (None, None, true)
    );
    assert_eq!(
        classify_import("kernel32.dll"),
        (None, None, false)
    );
}

#[test]
fn stub_binary_is_unknown_with_warning() {
    let inspect = inspect_binary_bytes(b"MZstub");
    assert_eq!(inspect.format, BinaryFormat::Unknown);
    assert_eq!(inspect.engine_guess, EngineGuess::Unknown);
    assert!(!inspect.warnings.is_empty());
}

#[test]
fn confidence_grows_with_evidence() {
    let empty = split_probe::TraceFacts::default();
    let with_ports = split_probe::TraceFacts {
        ports: vec![split_probe::ObservedPort { proto: TraceProto::Udp, port: 47584 }],
        ..Default::default()
    };
    let static_inspect = StaticInspect {
        format: BinaryFormat::Pe,
        is_64: true,
        imports: vec!["steam_api64.dll".to_owned()],
        engine_guess: EngineGuess::Unity,
        sdks: vec![SdkKind::Steam],
        anti_cheat_markers: vec![],
        warnings: vec![],
    };
    assert!(confidence(None, &empty) < confidence(None, &with_ports));
    assert!(confidence(Some(&static_inspect), &with_ports) > confidence(None, &with_ports));
    assert!(confidence(Some(&static_inspect), &with_ports) <= 1.0);
}

#[test]
fn merge_deduplicates_ports() {
    let a = parse_strace(
        "socket(AF_INET, SOCK_DGRAM, 0) = 5\nbind(5, sockaddr_in {sin_port=htons(47584)}, 16) = 0\n",
        game_root(),
    );
    let b = parse_winedebug("winsock: bind SOCK_DGRAM sin_port=htons(47584)\n", game_root());
    let merged = merge_facts(a, b);
    assert_eq!(merged.ports.len(), 1);
}

#[test]
fn draft_round_trips_and_uses_observed_ports() {
    let facts = parse_strace(
        r#"open("/games/demo/config.ini", O_RDONLY) = 3
socket(AF_INET, SOCK_DGRAM, 0) = 5
bind(5, sockaddr_in {sin_port=htons(47584)}, 16) = 0"#,
        game_root(),
    );
    let report = build_report(
        Some(StaticInspect {
            format: BinaryFormat::Pe,
            is_64: true,
            imports: vec![],
            engine_guess: EngineGuess::Unity,
            sdks: vec![],
            anti_cheat_markers: vec![],
            warnings: vec![],
        }),
        facts,
    );
    let draft = render_draft_recipe(
        &report,
        &DraftOptions {
            slug: "demo".to_owned(),
            name: "Demo".to_owned(),
            exe_rel: "Demo.exe".to_owned(),
            umu_gameid: None,
            umu_store: None,
        },
    )
    .unwrap();
    assert!(draft.contains("expected_ports_udp = [47584]"));
    assert!(draft.contains("runner = \"emulator\""));
    assert!(draft.contains("extends = [\"engine:unity-mono@1\"]"));
    let parsed = parse_recipe_toml(&draft).unwrap();
    validate_recipe(&parsed).unwrap();
}

#[test]
fn draft_rejects_unsafe_exe_and_invalid_slug() {
    let report = build_report(None, split_probe::TraceFacts::default());
    let err = render_draft_recipe(
        &report,
        &DraftOptions {
            slug: "demo".to_owned(),
            name: "Demo".to_owned(),
            exe_rel: "../evil.exe".to_owned(),
            umu_gameid: None,
            umu_store: None,
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("unsafe relative path"));
    let err = render_draft_recipe(
        &report,
        &DraftOptions {
            slug: ".bad".to_owned(),
            name: "Demo".to_owned(),
            exe_rel: "Demo.exe".to_owned(),
            umu_gameid: None,
            umu_store: None,
        },
    )
    .unwrap_err();
    assert!(err.to_string().contains("invalid slug"));
}

#[test]
fn anti_cheat_evidence_flags_report_and_draft_warning() {
    let facts = parse_winedebug(
        "sync: CreateMutex(0, 0, \"EasyAntiCheatMutex\")\n",
        game_root(),
    );
    let report = build_report(None, facts);
    assert!(report.anti_cheat_detected);
    let draft = render_draft_recipe(
        &report,
        &DraftOptions {
            slug: "demo".to_owned(),
            name: "Demo".to_owned(),
            exe_rel: "Demo.exe".to_owned(),
            umu_gameid: None,
            umu_store: None,
        },
    )
    .unwrap();
    assert!(draft.contains("anti-cheat"));
}

#[test]
fn draft_uses_umu_only_with_both_ids() {
    let report = build_report(None, split_probe::TraceFacts::default());
    let draft = render_draft_recipe(
        &report,
        &DraftOptions {
            slug: "demo".to_owned(),
            name: "Demo".to_owned(),
            exe_rel: "Demo.exe".to_owned(),
            umu_gameid: Some("123".to_owned()),
            umu_store: Some("steam".to_owned()),
        },
    )
    .unwrap();
    assert!(draft.contains("runner = \"umu\""));
    assert!(draft.contains("umu_gameid = \"123\""));
}
