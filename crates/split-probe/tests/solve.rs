// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use split_handler_spec::{
    BootPolicy, NetworkStrategy, NtsyncMode, PadIdentity, parse_recipe_toml, validate_recipe,
};
use split_probe::{
    BootChoice, Candidate, SolveBudget, SolveOptions, SyncChoice, TrialOutcome, Wow64Choice,
    apply_candidate, baseline_boot, baseline_provider, baseline_sync, baseline_wow64,
    render_candidate_toml, simulate_trial, solve,
};

fn base_recipe(extra: &str) -> split_handler_spec::RecipeV2 {
    parse_recipe_toml(&format!(
        r#"
schema = "splitgames.recipe/v2"
[meta]
slug = "demo"
name = "Demo"
version = "1.0.0"
min_players = 2
max_players = 2
[capabilities]
network = "lan"
{extra}
"#,
    ))
    .expect("valid recipe")
}

fn umu_recipe() -> split_handler_spec::RecipeV2 {
    base_recipe(r#"
[launch]
exe = "Game.exe"
runner = "umu"
umu_gameid = "123"
umu_store = "steam"
ntsync = "require"
ready_when = "gamescope_ready_fd"
"#)
}

fn pass_all(_: &Candidate) -> TrialOutcome {
    TrialOutcome {
        passed: true,
        checks: vec![],
        elapsed_ms: 100,
    }
}

fn fail_all(_: &Candidate) -> TrialOutcome {
    TrialOutcome {
        passed: false,
        checks: vec![],
        elapsed_ms: 100,
    }
}

#[test]
fn smallest_diff_passing_candidate_wins() {
    let recipe = umu_recipe();
    let mut evaluator = |c: &Candidate| TrialOutcome {
        passed: c.sync != SyncChoice::NtsyncRequire,
        checks: vec![],
        elapsed_ms: 100,
    };
    let result = solve(
        &recipe,
        &split_core::provider::ProviderAvailability::default(),
        &SolveOptions::default(),
        &SolveBudget {
            max_trials: 12,
            max_elapsed_ms: 120_000,
        },
        &mut evaluator,
    )
    .unwrap();
    assert_eq!(result.trials.len(), 2, "baseline fails, next diff-1 candidate passes");
    assert_eq!(result.trials[0].candidate.diff_count, 0);
    let rec = result.recommendation.expect("recommendation");
    assert_eq!(rec.diff_count, 1);
    assert_ne!(rec.sync, SyncChoice::NtsyncRequire);
    assert_eq!(rec.sync, SyncChoice::Auto, "cheapest diff-1 candidate first");
    assert!(!result.exhausted);
}

#[test]
fn trial_budget_exhausts_without_recommendation() {
    let recipe = umu_recipe();
    let mut evaluator = fail_all;
    let result = solve(
        &recipe,
        &split_core::provider::ProviderAvailability::default(),
        &SolveOptions::default(),
        &SolveBudget {
            max_trials: 1,
            max_elapsed_ms: 120_000,
        },
        &mut evaluator,
    )
    .unwrap();
    assert_eq!(result.trials.len(), 1);
    assert!(result.recommendation.is_none());
    assert!(result.exhausted);
}

#[test]
fn elapsed_budget_stops_after_first_trial() {
    let recipe = umu_recipe();
    let mut evaluator = |_: &Candidate| TrialOutcome {
        passed: false,
        checks: vec![],
        elapsed_ms: 2000,
    };
    let result = solve(
        &recipe,
        &split_core::provider::ProviderAvailability::default(),
        &SolveOptions::default(),
        &SolveBudget {
            max_trials: 12,
            max_elapsed_ms: 1500,
        },
        &mut evaluator,
    )
    .unwrap();
    assert_eq!(result.trials.len(), 1);
    assert!(result.exhausted);
}

#[test]
fn invalid_budget_is_rejected() {
    let recipe = umu_recipe();
    let mut evaluator = pass_all;
    let err = solve(
        &recipe,
        &split_core::provider::ProviderAvailability::default(),
        &SolveOptions::default(),
        &SolveBudget {
            max_trials: 0,
            max_elapsed_ms: 100,
        },
        &mut evaluator,
    )
    .unwrap_err();
    assert!(err.to_string().contains("budget"));
}

#[test]
fn baseline_axes_are_derived_from_recipe() {
    let recipe = base_recipe(r#"
[launch]
exe = "Game.exe"
runner = "umu"
umu_gameid = "123"
umu_store = "steam"
ntsync = "off"
ready_when = "gamescope_ready_fd"
[launch.env]
PROTON_USE_FSYNC = "1"
PROTON_USE_WOW64 = "1"
[lifecycle]
boot_policy = "stagger_ms"
stagger_ms = 500
[network]
strategy = ["gbe-fork-regular"]
"#);
    assert_eq!(baseline_sync(&recipe), SyncChoice::Fsync);
    assert_eq!(baseline_wow64(&recipe), Wow64Choice::On);
    assert_eq!(baseline_provider(&recipe), NetworkStrategy::GbeForkRegular);
    assert_eq!(baseline_boot(&recipe), BootChoice::Stagger(500));
}

#[test]
fn apply_candidate_mutates_clone_only() {
    let recipe = umu_recipe();
    let candidate = Candidate {
        sync: SyncChoice::Fsync,
        wow64: Wow64Choice::On,
        xinput: PadIdentity::SonyXinput,
        provider: NetworkStrategy::GbeForkRegular,
        boot: BootChoice::Stagger(500),
        diff_count: 5,
        cost: 7,
        id: Candidate::id_of(
            SyncChoice::Fsync,
            Wow64Choice::On,
            PadIdentity::SonyXinput,
            NetworkStrategy::GbeForkRegular,
            BootChoice::Stagger(500),
        ),
    };
    let applied = apply_candidate(&recipe, &candidate);
    assert_eq!(applied.launch.ntsync, NtsyncMode::Off);
    assert_eq!(applied.launch.env.get("PROTON_USE_NTSYNC").map(String::as_str), Some("0"));
    assert_eq!(applied.launch.env.get("PROTON_USE_FSYNC").map(String::as_str), Some("1"));
    assert_eq!(applied.launch.env.get("PROTON_USE_WOW64").map(String::as_str), Some("1"));
    assert_eq!(
        applied.launch.env.get("PROTON_SONY_HIDRAW_XINPUT").map(String::as_str),
        Some("1")
    );
    assert_eq!(applied.input_routing.pad_identity, PadIdentity::SonyXinput);
    assert_eq!(applied.network.strategy, vec![NetworkStrategy::GbeForkRegular]);
    assert_eq!(applied.lifecycle.boot_policy, BootPolicy::StaggerMs);
    assert_eq!(applied.lifecycle.stagger_ms, Some(500));
    // Base untouched.
    assert_eq!(recipe.launch.ntsync, NtsyncMode::Require);
    assert!(recipe.launch.env.is_empty());
}

#[test]
fn rendered_candidate_parses_and_validates() {
    let recipe = umu_recipe();
    let candidate = Candidate {
        sync: SyncChoice::Auto,
        wow64: Wow64Choice::Auto,
        xinput: PadIdentity::Xinput,
        provider: NetworkStrategy::NativeLan,
        boot: BootChoice::SequentialUntilReady,
        diff_count: 0,
        cost: 0,
        id: Candidate::id_of(
            SyncChoice::Auto,
            Wow64Choice::Auto,
            PadIdentity::Xinput,
            NetworkStrategy::NativeLan,
            BootChoice::SequentialUntilReady,
        ),
    };
    let toml = render_candidate_toml(&recipe, &candidate).unwrap();
    let parsed = parse_recipe_toml(&toml).expect("candidate TOML must parse");
    validate_recipe(&parsed).expect("candidate must validate");
    assert_eq!(parsed.launch.ntsync, NtsyncMode::Auto);
}

#[test]
fn simulation_gates_ntsync_and_provider_availability() {
    let recipe = umu_recipe();
    let avail = split_core::provider::ProviderAvailability::default();
    let require_native = Candidate {
        sync: SyncChoice::NtsyncRequire,
        wow64: Wow64Choice::Auto,
        xinput: PadIdentity::Xinput,
        provider: NetworkStrategy::NativeLan,
        boot: BootChoice::SequentialUntilReady,
        diff_count: 0,
        cost: 0,
        id: Candidate::id_of(
            SyncChoice::NtsyncRequire,
            Wow64Choice::Auto,
            PadIdentity::Xinput,
            NetworkStrategy::NativeLan,
            BootChoice::SequentialUntilReady,
        ),
    };
    assert!(!simulate_trial(&require_native, &recipe, &avail, false).passed);
    assert!(simulate_trial(&require_native, &recipe, &avail, true).passed);

    let gbe = Candidate {
        provider: NetworkStrategy::GbeForkRegular,
        ..require_native.clone()
    };
    assert!(
        !simulate_trial(&gbe, &recipe, &avail, true).passed,
        "gbe artifact not cached -> provider gate fails"
    );
}

#[test]
fn distinct_identity_excludes_native_lan_candidates() {
    let recipe = base_recipe(r#"
[needs]
distinct_identity = true
[launch]
exe = "Game.exe"
runner = "umu"
umu_gameid = "123"
umu_store = "steam"
ready_when = "gamescope_ready_fd"
"#);
    let mut evaluator = pass_all;
    let result = solve(
        &recipe,
        &split_core::provider::ProviderAvailability::default(),
        &SolveOptions::default(),
        &SolveBudget {
            max_trials: 12,
            max_elapsed_ms: 120_000,
        },
        &mut evaluator,
    )
    .unwrap();
    let first = &result.trials[0].candidate;
    assert_ne!(
        first.provider,
        NetworkStrategy::NativeLan,
        "native-lan is ineligible when distinct_identity is required"
    );
}
