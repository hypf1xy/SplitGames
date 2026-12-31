// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use semver::Version;
use split_handler_spec::{
    COMPAT_REPORT_SCHEMA, CapabilityTier, CliErrorEnvelope, CompatReportEntry, ErrorCode,
    GpuVendor, HostSummary, NetworkStrategy, PLAN_LOCK_SCHEMA, PlanLock, ProbeCheckResult,
    ProbeStatus, RECEIPT_SCHEMA, ReportOutcome, SeatPlan, Timestamp, VerificationReceipt,
    VfsStrategy, compat_report_v1_schema_json, has_forbidden_binary_ext,
    parse_compat_report_json, parse_plan_lock_json, parse_receipt_json, parse_recipe_lock_toml,
    parse_recipe_toml, plan_lock_v1_schema_json, recipe_lock_v1_schema_json,
    recipe_v2_schema_json,
};

const LETHAL_COMPANY_RECIPE: &str = r#"
schema = "splitgames.recipe/v2"
extends = ["engine:unity-mono@1", "net:gbe-fork-invites@2026", "input:xinput-isolated@1", "runtime:proton-umu@1"]

[meta]
slug = "lethal-company"
name = "Lethal Company"
version = "2.0.0"
min_players = 2
max_players = 4
authors = ["community"]

[match]
steam_appid = 1966720
exe_names = ["Lethal Company.exe"]
tested_build_ids = ["16204910"]

[needs]
distinct_identity = true
lan_discovery = { protocol = "udp", ports = [47584] }
input_without_focus = true

[capabilities]
fs_read = ["$GAMEDIR"]
fs_write = ["$SAVES", "$WINDATA"]
network = "virtual_lan_only"
allow_wasm_plugin = false

[launch]
exe = "Lethal Company.exe"
umu_gameid = "1966720"
umu_store = "steam"
args = ["-screen-fullscreen", "0", "-screen-width", "{tile.w}", "-screen-height", "{tile.h}"]
ready_when = { all_of = ["gamescope_ready_fd", { window_mapped = { timeout_ms = 25000 } }] }

[vfs]
strategy = "auto"
layers = [{ kind = "modpack", id = "lc-split-ui-scale", optional_flag = "ui_scale" }]
persistent_paths = ["$WINDATA/LocalLow/ZeekerssRBLX/Lethal Company"]

[[options]]
id = "ui_scale"
type = "bool"
default = true
label = "Küçük ekran için büyük UI ölçeği"

[[verify]]
after_sec = 45
window_visible = true
game_dir_untouched = true
pad_events = "own_only"
"#;

const SAMPLE_RECIPE_LOCK: &str = r#"
schema = "splitgames.lock/v1"
generated_at = "2026-12-26T16:00:00Z"

[[artifacts]]
id = "gbe-fork-release"
role = "steam-emu"
version = "release-2026_09_27"
url = "https://github.com/Detanup01/gbe_fork/releases/download/release-2026_09_27/emu-win-release.7z"
sha256 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
size_bytes = 12345678
extract_only = ["steam_api64.dll", "steam_api.dll"]
license = "LGPL-3.0-or-later"
target_layer = "emulator"
"#;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("crate lives under <repo>/crates/split-handler-spec")
        .to_path_buf()
}

fn check_or_update_schema(filename: &str, generated: &str) {
    let parsed: serde_json::Value =
        serde_json::from_str(generated).expect("generated schema is valid JSON");
    assert_eq!(
        parsed.get("$schema").and_then(|v| v.as_str()),
        Some("https://json-schema.org/draft/2020-12/schema"),
        "{filename} must use JSON Schema Draft 2020-12"
    );
    assert_eq!(
        parsed.get("additionalProperties").and_then(|v| v.as_bool()),
        Some(false),
        "{filename} root object must forbid additionalProperties"
    );

    let path = repo_root().join("schemas").join(filename);
    if std::env::var_os("UPDATE_SCHEMAS").is_some_and(|v| v == "1") {
        fs::create_dir_all(path.parent().unwrap()).expect("create schemas/");
        fs::write(&path, generated).expect("write schema file");
        return;
    }

    let existing = fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "missing schema file {}: {e}\nRun: UPDATE_SCHEMAS=1 cargo test -p split-handler-spec --test schema_drift",
            path.display()
        )
    });
    assert_eq!(
        existing,
        generated,
        "schema drift detected in {}\nRun: UPDATE_SCHEMAS=1 cargo test -p split-handler-spec --test schema_drift",
        path.display()
    );
}

#[test]
fn schema_files_match_rust_types() {
    check_or_update_schema(
        "recipe-v2.schema.json",
        &recipe_v2_schema_json().expect("recipe v2 schema"),
    );
    check_or_update_schema(
        "recipe-lock-v1.schema.json",
        &recipe_lock_v1_schema_json().expect("recipe lock schema"),
    );
    check_or_update_schema(
        "plan-lock-v1.schema.json",
        &plan_lock_v1_schema_json().expect("plan lock schema"),
    );
    check_or_update_schema(
        "compat-report-v1.schema.json",
        &compat_report_v1_schema_json().expect("compat report schema"),
    );
}

#[test]
fn sample_lethal_company_recipe_validates() {
    let recipe = parse_recipe_toml(LETHAL_COMPANY_RECIPE).expect("valid recipe");
    assert_eq!(recipe.meta.slug, "lethal-company");
    assert_eq!(recipe.meta.version, Version::new(2, 0, 0));
    assert_eq!(recipe.compute_base_tier(), CapabilityTier::Tier3);
}

#[test]
fn sample_recipe_lock_validates() {
    let lock = parse_recipe_lock_toml(SAMPLE_RECIPE_LOCK).expect("valid lock");
    assert_eq!(lock.artifacts.len(), 1);
    assert_eq!(lock.artifacts[0].id, "gbe-fork-release");
    assert!(has_forbidden_binary_ext("steam_api64.dll"));
    assert!(has_forbidden_binary_ext("HELPER.PS1"));
    assert!(!has_forbidden_binary_ext("recipe.toml"));
}

#[test]
fn sample_plan_lock_round_trips() {
    let plan = PlanLock {
        schema: PLAN_LOCK_SCHEMA.to_string(),
        generated_at: Timestamp::parse("2026-12-26T16:00:00Z").unwrap(),
        recipe_slug: "lethal-company".to_string(),
        recipe_version: Version::new(2, 0, 0),
        recipe_sha256: Some(
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef".to_string(),
        ),
        players: 2,
        mixins_resolved: vec!["engine:unity-mono@1".to_string()],
        computed_tier: CapabilityTier::Tier3,
        network_provider: NetworkStrategy::GbeForkRegular,
        vfs_backend: VfsStrategy::KernelOverlayfs,
        host: HostSummary {
            kernel: Some("7.2.0".to_string()),
            compositor: Some("kwin".to_string()),
            ntsync_available: true,
            fuse_overlayfs_version: Some("1.18".to_string()),
            landlock_abi: Some(10),
        },
        seats: vec![
            SeatPlan {
                seat: 0,
                tile_width: 960,
                tile_height: 1080,
                bwrap_args: vec![],
                gamescope_args: vec![],
                netns: None,
                env: BTreeMap::new(),
                launch_args: vec![],
                vfs_layers: vec![],
                cgroup_cpu_weight: None,
                cgroup_io_weight: None,
                frame_gen_tool: None,
                frame_gen_version: None,
            },
            SeatPlan {
                seat: 1,
                tile_width: 960,
                tile_height: 1080,
                bwrap_args: vec![],
                gamescope_args: vec![],
                netns: None,
                env: BTreeMap::new(),
                launch_args: vec![],
                vfs_layers: vec![],
                cgroup_cpu_weight: None,
                cgroup_io_weight: None,
                frame_gen_tool: None,
                frame_gen_version: None,
            },
        ],
        config_diffs: vec![],
        patches: vec![],
        warnings: vec![],
    };
    let json = serde_json::to_string_pretty(&plan).expect("serialize plan");
    let decoded = parse_plan_lock_json(&json).expect("validate plan");
    assert_eq!(decoded, plan);
}

#[test]
fn rejects_unknown_fields_with_levenshtein_suggestion() {
    let bad = LETHAL_COMPANY_RECIPE.replace("slug = \"lethal-company\"", "slgu = \"lethal-company\"");
    let err = parse_recipe_toml(&bad).expect_err("must reject unknown field");
    assert_eq!(err.code(), ErrorCode::SchemaInvalid);
    let env = CliErrorEnvelope::from_spec_error("validate", &err);
    assert_eq!(env.exit_code, 10);
    assert_eq!(env.suggestion.as_deref(), Some("did you mean `slug`?"));
}

#[test]
fn rejects_gamedir_in_fs_write_and_path_traversal() {
    let gamedir_write =
        LETHAL_COMPANY_RECIPE.replace("[\"$SAVES\", \"$WINDATA\"]", "[\"$GAMEDIR\"]");
    assert!(parse_recipe_toml(&gamedir_write).is_err());

    let traversal = LETHAL_COMPANY_RECIPE.replace(
        "exe = \"Lethal Company.exe\"",
        "exe = \"../escape/game.exe\"",
    );
    assert!(parse_recipe_toml(&traversal).is_err());

    let lock_traversal = SAMPLE_RECIPE_LOCK.replace("steam_api64.dll", "../evil.dll");
    assert!(parse_recipe_lock_toml(&lock_traversal).is_err());
}

#[test]
fn rejects_umu_defaults_and_bad_templates() {
    let bad_gid = LETHAL_COMPANY_RECIPE.replace("umu_gameid = \"1966720\"", "umu_gameid = \"umu-default\"");
    assert!(parse_recipe_toml(&bad_gid).is_err());

    let bad_store = LETHAL_COMPANY_RECIPE.replace("umu_store = \"steam\"", "umu_store = \"none\"");
    assert!(parse_recipe_toml(&bad_store).is_err());

    let bad_tpl = LETHAL_COMPANY_RECIPE.replace("{tile.w}", "{til.w}");
    let err = parse_recipe_toml(&bad_tpl).expect_err("must reject unknown placeholder");
    assert_eq!(err.code(), ErrorCode::TemplateInvalid);
    assert_eq!(err.suggestion(), Some("{tile.w}"));

    let unclosed = LETHAL_COMPANY_RECIPE.replace("{tile.w}", "{tile.w");
    let err2 = parse_recipe_toml(&unclosed).expect_err("must reject unclosed brace");
    assert_eq!(err2.code(), ErrorCode::TemplateInvalid);
}

#[test]
fn rejects_insecure_lock_entries_and_invalid_options() {
    let http_url = SAMPLE_RECIPE_LOCK.replace("https://", "http://");
    assert!(parse_recipe_lock_toml(&http_url).is_err());

    let userinfo_url = SAMPLE_RECIPE_LOCK.replace("https://github.com/", "https://user:pass@github.com/");
    assert!(parse_recipe_lock_toml(&userinfo_url).is_err());

    let bad_sha = SAMPLE_RECIPE_LOCK.replace(
        "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        "0123456789ABCDEF",
    );
    assert!(parse_recipe_lock_toml(&bad_sha).is_err());

    let bad_ts = SAMPLE_RECIPE_LOCK.replace("2026-12-26T16:00:00Z", "2026-12-26 16:00:00");
    assert!(parse_recipe_lock_toml(&bad_ts).is_err());

    let long_label = LETHAL_COMPANY_RECIPE.replace(
        "Küçük ekran için büyük UI ölçeği",
        "Bu etiket kırk sekiz karakter sınırını açıkça aşan çok uzun bir metindir",
    );
    assert!(parse_recipe_toml(&long_label).is_err());

    let bad_default = LETHAL_COMPANY_RECIPE.replace("default = true", "default = \"yes\"");
    assert!(parse_recipe_toml(&bad_default).is_err());
}

#[test]
fn compute_base_tier_levels() {
    let minimal = |network: &str, wasm: bool, legacy: bool, layers: &str| {
        parse_recipe_toml(&format!(
            r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "test-game"
name = "Test Game"
version = "1.0.0"
min_players = 1
max_players = 2
[capabilities]
network = "{network}"
allow_wasm_plugin = {wasm}
allow_unsandboxed_helper = {legacy}
[launch]
exe = "game"
runner = "native-linux"
ready_when = "gamescope_ready_fd"
[vfs]
layers = [{layers}]
"#
        ))
        .expect("valid minimal recipe")
        .compute_base_tier()
    };

    assert_eq!(minimal("none", false, false, ""), CapabilityTier::Tier0);
    assert_eq!(minimal("loopback", true, false, ""), CapabilityTier::Tier1);
    assert_eq!(
        minimal("lan", false, false, r#"{ kind = "modpack", id = "m1" }"#),
        CapabilityTier::Tier2
    );
    assert_eq!(
        minimal("virtual_lan_only", false, false, ""),
        CapabilityTier::Tier3
    );
    assert_eq!(minimal("none", false, true, ""), CapabilityTier::Legacy);
}

#[test]
fn validates_aob_patterns_and_rfc6901_pointers() {
    let bad_ptr = format!(
        "{LETHAL_COMPANY_RECIPE}\n[[config]]\nroot = \"windata\"\nfile = \"cfg.json\"\nformat = \"json\"\n[config.set]\n\"/bad~2key\" = 1\n"
    );
    let err_ptr = parse_recipe_toml(&bad_ptr).unwrap_err();
    assert_eq!(err_ptr.code(), ErrorCode::SchemaInvalid);

    let bad_aob = format!(
        "{LETHAL_COMPANY_RECIPE}\n[[patches]]\nkind = \"aob\"\nfile = \"game.exe\"\npattern = \"?? ??\"\nreplace_at = 0\nreplace_bytes = \"90\"\n"
    );
    let err_aob = parse_recipe_toml(&bad_aob).unwrap_err();
    assert_eq!(err_aob.code(), ErrorCode::AobMismatch);
    assert_eq!(err_aob.code().exit_code(), 13);

    let ok_aob = format!(
        "{LETHAL_COMPANY_RECIPE}\n[[patches]]\nkind = \"aob\"\nfile = \"game.exe\"\npattern = \"48 8B 4? ?? 74 10\"\nreplace_at = 4\nreplace_bytes = \"EB\"\n"
    );
    assert!(parse_recipe_toml(&ok_aob).is_ok());
}

#[test]
fn compat_report_and_receipt_enforce_zero_pii_and_deny_unknown_fields() {
    let mut probes = BTreeMap::new();
    probes.insert("window_visible".to_string(), ProbeStatus::Pass);
    probes.insert("pad_own_only".to_string(), ProbeStatus::Pass);
    probes.insert("game_dir_untouched".to_string(), ProbeStatus::Pass);

    let receipt = VerificationReceipt {
        schema: RECEIPT_SCHEMA.to_string(),
        generated_at: Timestamp::parse("2026-12-28T10:00:00Z").unwrap(),
        recipe_slug: "lethal-company".to_string(),
        recipe_version: Version::new(2, 0, 0),
        players: 2,
        compat_report_opt_in: false,
        game_build_sha256: Some(
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".to_string(),
        ),
        proton: Some("GE-Proton11-18".to_string()),
        gamescope: Some("3.17.2".to_string()),
        kernel: Some("7.3.x".to_string()),
        gpu_vendor: GpuVendor::Amd,
        compositor: Some("kwin-wayland".to_string()),
        probe_results: vec![
            ProbeCheckResult {
                probe: "window_visible".to_string(),
                status: ProbeStatus::Pass,
                after_sec: Some(45),
                measured: Some("2/2".to_string()),
                detail: None,
            },
            ProbeCheckResult {
                probe: "pad_own_only".to_string(),
                status: ProbeStatus::Pass,
                after_sec: Some(45),
                measured: Some("own_only".to_string()),
                detail: None,
            },
            ProbeCheckResult {
                probe: "game_dir_untouched".to_string(),
                status: ProbeStatus::Pass,
                after_sec: Some(45),
                measured: Some("42 files verified".to_string()),
                detail: None,
            },
        ],
        lobby_join: ProbeStatus::HumanConfirmed,
        outcome: ReportOutcome::Pass,
        failure_stage: None,
    };

    let receipt_json = serde_json::to_string_pretty(&receipt).expect("serialize receipt");
    let decoded_receipt = parse_receipt_json(&receipt_json).expect("valid receipt");
    assert_eq!(decoded_receipt, receipt);

    let compat = receipt.to_compat_report().expect("project compat report");
    assert_eq!(compat.schema, COMPAT_REPORT_SCHEMA);
    assert_eq!(compat.probes.get("lobby_join"), Some(&ProbeStatus::HumanConfirmed));
    let compat_json = serde_json::to_string(&compat).expect("serialize compat");
    let decoded_compat: CompatReportEntry =
        parse_compat_report_json(&compat_json).expect("valid compat report");
    assert_eq!(decoded_compat, compat);

    // Unknown field (PII field like hostname) must be rejected by deny_unknown_fields.
    let with_hostname = compat_json.replacen("{", r#"{"hostname":"my-pc","#, 1);
    assert!(parse_compat_report_json(&with_hostname).is_err());

    // Embedded PII inside valid field names must also be rejected.
    for bad in [
        compat_json.replace("GE-Proton11-18", "/home/alice/proton/GE-Proton11-18"),
        compat_json.replace("kwin-wayland", "192.168.1.42"),
        compat_json.replace("kwin-wayland", "76561198000000001"),
        compat_json.replace("kwin-wayland", "550e8400-e29b-41d4-a716-446655440000"),
        compat_json.replace("7.3.x", "fe80::1"),
    ] {
        assert!(parse_compat_report_json(&bad).is_err(), "PII leaked past validator: {bad}");
    }
}

const LOBBY_OK: &str = r#"
[lifecycle]
[lifecycle.lobby]
enabled = true
host_ready = { port_listening = { proto = "udp", port = 47584, timeout_ms = 5000 } }
join_timeout_ms = 5000
host_seat = 1
expected_peers = 3
join_method = "config"
"#;

#[test]
fn lobby_spec_validates_and_defaults() {
    let recipe = parse_recipe_toml(&format!("{LETHAL_COMPANY_RECIPE}{LOBBY_OK}"))
        .expect("valid lobby recipe");
    let lobby = recipe.lifecycle.lobby.expect("lobby present");
    assert!(lobby.enabled);
    assert_eq!(lobby.host_seat, 1);
    assert_eq!(lobby.expected_peers, Some(3));
    assert!(!lobby.anti_cheat);

    let bare = parse_recipe_toml(&format!(
        "{LETHAL_COMPANY_RECIPE}\n[lifecycle]\n[lifecycle.lobby]\n"
    ))
    .expect("bare lobby defaults");
    let lobby = bare.lifecycle.lobby.expect("lobby present");
    assert!(!lobby.enabled);
    assert_eq!(lobby.host_seat, 1);
    assert_eq!(lobby.join_method, split_handler_spec::LobbyJoinMethod::Config);
}

#[test]
fn lobby_spec_rejects_invalid_configurations() {
    // Enabled without host_ready.
    let missing_ready = format!(
        "{LETHAL_COMPANY_RECIPE}\n[lifecycle]\n[lifecycle.lobby]\nenabled = true\n"
    );
    assert!(parse_recipe_toml(&missing_ready).is_err());

    // host_seat above max_players (4).
    let bad_seat = format!("{LETHAL_COMPANY_RECIPE}{LOBBY_OK}").replace(
        "host_seat = 1",
        "host_seat = 5",
    );
    assert!(parse_recipe_toml(&bad_seat).is_err());

    // join_timeout_ms must be 1..=180000.
    let bad_timeout = format!("{LETHAL_COMPANY_RECIPE}{LOBBY_OK}").replace(
        "join_timeout_ms = 5000",
        "join_timeout_ms = 0",
    );
    assert!(parse_recipe_toml(&bad_timeout).is_err());

    // expected_peers must be <= max_players - 1.
    let bad_peers = format!("{LETHAL_COMPANY_RECIPE}{LOBBY_OK}").replace(
        "expected_peers = 3",
        "expected_peers = 4",
    );
    assert!(parse_recipe_toml(&bad_peers).is_err());

    // Anti-cheat + virtual input macro is fail-closed (E_CAPABILITY_DENIED).
    let anti_cheat_macro = format!(
        "{LETHAL_COMPANY_RECIPE}\n[lifecycle]\n[lifecycle.lobby]\nenabled = true\n\
         host_ready = {{ port_listening = {{ proto = \"udp\", port = 47584, timeout_ms = 5000 }} }}\n\
         join_method = \"virtual_input_macro\"\nanti_cheat = true\n"
    );
    let err = parse_recipe_toml(&anti_cheat_macro).unwrap_err();
    assert_eq!(err.code(), ErrorCode::CapabilityDenied, "got: {err}");
}
