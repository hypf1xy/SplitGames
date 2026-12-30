// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! P2-02 Auto-Solver: offline, budget-limited search over launch axes
//! (`ntsync`/`fsync`, WOW64, XInput mode, network provider, boot delay),
//! returning the *smallest* change to the base recipe that passes the
//! injected probe evaluator.
//!
//! This module never launches a game. Real launches are ask-first, so the
//! only built-in evaluator is a deterministic host-compatibility simulation
//! (`simulate_trial`); callers may inject any evaluator (e.g. recorded
//! probe results) into [`solve`].

use serde::Serialize;
use split_core::provider::{
    PROVIDER_LADDER, ProviderAvailability, evaluate_provider_candidate, ladder_rank, strategy_id,
};
use split_handler_spec::{
    BootPolicy, NtsyncMode, PadIdentity, RecipeV2, RunnerKind,
};

use crate::error::ProbeError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncChoice {
    Auto,
    NtsyncRequire,
    NtsyncOff,
    Fsync,
}

impl SyncChoice {
    pub fn ntsync_mode(self) -> NtsyncMode {
        match self {
            Self::Auto => NtsyncMode::Auto,
            Self::NtsyncRequire => NtsyncMode::Require,
            Self::NtsyncOff | Self::Fsync => NtsyncMode::Off,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::NtsyncRequire => "ntsync-require",
            Self::NtsyncOff => "ntsync-off",
            Self::Fsync => "fsync",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Wow64Choice {
    Auto,
    On,
    Off,
}

impl Wow64Choice {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::On => "on",
            Self::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BootChoice {
    Parallel,
    SequentialUntilReady,
    Stagger(u64),
}

impl BootChoice {
    pub fn as_str(self) -> String {
        match self {
            Self::Parallel => "parallel".to_string(),
            Self::SequentialUntilReady => "sequential-until-ready".to_string(),
            Self::Stagger(ms) => format!("stagger-{ms}ms"),
        }
    }
}

/// A single launch configuration differing from the base recipe only on the
/// five solver axes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Candidate {
    pub sync: SyncChoice,
    pub wow64: Wow64Choice,
    pub xinput: PadIdentity,
    pub provider: split_handler_spec::NetworkStrategy,
    pub boot: BootChoice,
    /// Number of axes differing from the base recipe.
    pub diff_count: u32,
    /// Weighted cost: provider rank distance, plus 1 per changed axis,
    /// plus `stagger_ms / 250` for staggered boots.
    pub cost: u32,
    pub id: String,
}

impl Candidate {
    pub fn id_of(
        sync: SyncChoice,
        wow64: Wow64Choice,
        xinput: PadIdentity,
        provider: split_handler_spec::NetworkStrategy,
        boot: BootChoice,
    ) -> String {
        format!(
            "sync={} wow64={} xinput={:?} provider={} boot={}",
            sync.as_str(),
            wow64.as_str(),
            xinput,
            strategy_id(provider),
            boot.as_str()
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProbeCheck {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrialOutcome {
    pub passed: bool,
    pub checks: Vec<ProbeCheck>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrialRecord {
    pub candidate: Candidate,
    pub outcome: TrialOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SolveBudget {
    pub max_trials: usize,
    pub max_elapsed_ms: u64,
}

impl Default for SolveBudget {
    fn default() -> Self {
        Self {
            max_trials: 12,
            max_elapsed_ms: 120_000,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SolveOptions {
    /// Expand provider candidates to the full ladder instead of the
    /// recipe-declared strategies (still eligibility-filtered).
    pub ladder: bool,
    pub legacy_netns_opt_in: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct SolveResult {
    pub trials: Vec<TrialRecord>,
    pub recommendation: Option<Candidate>,
    pub exhausted: bool,
    pub budget: SolveBudget,
}

pub fn baseline_sync(recipe: &RecipeV2) -> SyncChoice {
    if recipe.launch.env.get("PROTON_USE_FSYNC").is_some_and(|v| v == "1") {
        return SyncChoice::Fsync;
    }
    match recipe.launch.ntsync {
        NtsyncMode::Auto => SyncChoice::Auto,
        NtsyncMode::Require => SyncChoice::NtsyncRequire,
        NtsyncMode::Off => SyncChoice::NtsyncOff,
    }
}

pub fn baseline_wow64(recipe: &RecipeV2) -> Wow64Choice {
    match recipe.launch.env.get("PROTON_USE_WOW64").map(String::as_str) {
        Some("1") => Wow64Choice::On,
        Some("0") => Wow64Choice::Off,
        _ => Wow64Choice::Auto,
    }
}

pub fn baseline_provider(recipe: &RecipeV2) -> split_handler_spec::NetworkStrategy {
    recipe
        .network
        .strategy
        .first()
        .copied()
        .unwrap_or(split_handler_spec::NetworkStrategy::NativeLan)
}

pub fn baseline_boot(recipe: &RecipeV2) -> BootChoice {
    match recipe.lifecycle.boot_policy {
        BootPolicy::Parallel => BootChoice::Parallel,
        BootPolicy::SequentialUntilReady => BootChoice::SequentialUntilReady,
        BootPolicy::StaggerMs => BootChoice::Stagger(recipe.lifecycle.stagger_ms.unwrap_or(0)),
    }
}

fn provider_candidates(
    recipe: &RecipeV2,
    avail: &ProviderAvailability,
    opts: &SolveOptions,
) -> Vec<split_handler_spec::NetworkStrategy> {
    let declared = &recipe.network.strategy;
    let implicit_default = declared.is_empty() || declared.as_slice() == [split_handler_spec::NetworkStrategy::NativeLan];
    let pool: Vec<split_handler_spec::NetworkStrategy> = if opts.ladder || (implicit_default && recipe.needs.distinct_identity) {
        PROVIDER_LADDER.to_vec()
    } else if declared.is_empty() {
        vec![split_handler_spec::NetworkStrategy::NativeLan]
    } else {
        declared.clone()
    };
    let mut out: Vec<_> = pool
        .into_iter()
        .filter(|&s| evaluate_provider_candidate(s, recipe, avail).eligible)
        .collect();
    out.sort_by_key(|&s| ladder_rank(s));
    out.dedup();
    out
}

fn enumerate_candidates(
    recipe: &RecipeV2,
    avail: &ProviderAvailability,
    opts: &SolveOptions,
) -> Vec<Candidate> {
    let is_proton = recipe.launch.runner == RunnerKind::Umu;
    let sync_values: Vec<SyncChoice> = if is_proton {
        vec![SyncChoice::Auto, SyncChoice::NtsyncRequire, SyncChoice::NtsyncOff, SyncChoice::Fsync]
    } else {
        vec![baseline_sync(recipe)]
    };
    let wow64_values: Vec<Wow64Choice> = if is_proton {
        vec![Wow64Choice::Auto, Wow64Choice::On, Wow64Choice::Off]
    } else {
        vec![baseline_wow64(recipe)]
    };
    let xinput_values = [
        PadIdentity::Xinput,
        PadIdentity::SonyXinput,
        PadIdentity::Dualsense,
        PadIdentity::KbmProxy,
    ];
    let providers = provider_candidates(recipe, avail, opts);
    let boots = [
        BootChoice::Parallel,
        BootChoice::SequentialUntilReady,
        BootChoice::Stagger(250),
        BootChoice::Stagger(500),
        BootChoice::Stagger(1000),
    ];

    let base = (
        baseline_sync(recipe),
        baseline_wow64(recipe),
        recipe.input_routing.pad_identity,
        baseline_provider(recipe),
        baseline_boot(recipe),
    );
    let mut candidates = Vec::new();
    for sync in sync_values.iter().copied() {
        for wow64 in wow64_values.iter().copied() {
            for xinput in xinput_values.iter().copied() {
                for provider in &providers {
                    for boot in boots.iter().copied() {
                        let diff_count = u32::from(sync != base.0)
                            + u32::from(wow64 != base.1)
                            + u32::from(xinput != base.2)
                            + u32::from(provider != &base.3)
                            + u32::from(boot != base.4);
                        let mut cost = diff_count;
                        cost = cost.saturating_add(
                            u32::from(ladder_rank(*provider).abs_diff(ladder_rank(base.3))),
                        );
                        if let BootChoice::Stagger(ms) = boot {
                            cost = cost.saturating_add(u32::try_from(ms / 250).unwrap_or(u32::MAX));
                        }
                        candidates.push(Candidate {
                            sync,
                            wow64,
                            xinput,
                            provider: *provider,
                            boot,
                            diff_count,
                            cost,
                            id: Candidate::id_of(sync, wow64, xinput, *provider, boot),
                        });
                    }
                }
            }
        }
    }
    candidates.sort_by(|a, b| (a.diff_count, a.cost, &a.id).cmp(&(b.diff_count, b.cost, &b.id)));
    candidates.dedup_by(|a, b| a.id == b.id);
    candidates
}

/// Searches candidates in increasing-diff order and returns the first that
/// passes `evaluator`, stopping when the budget is exhausted.
pub fn solve(
    recipe: &RecipeV2,
    avail: &ProviderAvailability,
    opts: &SolveOptions,
    budget: &SolveBudget,
    evaluator: &mut dyn FnMut(&Candidate) -> TrialOutcome,
) -> Result<SolveResult, ProbeError> {
    if budget.max_trials == 0 || budget.max_elapsed_ms == 0 {
        return Err(ProbeError::InvalidBudget(format!(
            "budget must be >= 1 trial and > 0 ms (got {}/{}ms)",
            budget.max_trials, budget.max_elapsed_ms
        )));
    }
    let mut trials = Vec::new();
    let mut elapsed_total = 0u64;
    let mut recommendation = None;
    let mut exhausted = false;
    for candidate in enumerate_candidates(recipe, avail, opts) {
        if trials.len() >= budget.max_trials || elapsed_total >= budget.max_elapsed_ms {
            exhausted = true;
            break;
        }
        let outcome = evaluator(&candidate);
        elapsed_total = elapsed_total.saturating_add(outcome.elapsed_ms);
        let passed = outcome.passed;
        trials.push(TrialRecord {
            candidate: candidate.clone(),
            outcome,
        });
        if passed {
            recommendation = Some(candidate);
            break;
        }
    }
    if recommendation.is_none() && trials.len() >= budget.max_trials {
        exhausted = true;
    }
    Ok(SolveResult {
        trials,
        recommendation,
        exhausted,
        budget: budget.clone(),
    })
}

/// Applies a candidate to a clone of the base recipe (the base is untouched).
pub fn apply_candidate(base: &RecipeV2, candidate: &Candidate) -> RecipeV2 {
    let mut out = base.clone();
    out.launch.ntsync = candidate.sync.ntsync_mode();
    out.launch.env.remove("PROTON_USE_NTSYNC");
    out.launch.env.remove("PROTON_USE_FSYNC");
    match candidate.sync {
        SyncChoice::NtsyncRequire => {
            out.launch.env.insert("PROTON_USE_NTSYNC".to_string(), "1".to_string());
        }
        SyncChoice::NtsyncOff | SyncChoice::Fsync => {
            out.launch.env.insert("PROTON_USE_NTSYNC".to_string(), "0".to_string());
        }
        SyncChoice::Auto => {}
    }
    if candidate.sync == SyncChoice::Fsync {
        out.launch.env.insert("PROTON_USE_FSYNC".to_string(), "1".to_string());
    }
    out.launch.env.remove("PROTON_USE_WOW64");
    match candidate.wow64 {
        Wow64Choice::On => {
            out.launch.env.insert("PROTON_USE_WOW64".to_string(), "1".to_string());
        }
        Wow64Choice::Off => {
            out.launch.env.insert("PROTON_USE_WOW64".to_string(), "0".to_string());
        }
        Wow64Choice::Auto => {}
    }
    out.launch.env.remove("PROTON_SONY_HIDRAW_XINPUT");
    if candidate.xinput == PadIdentity::SonyXinput {
        out.launch.env.insert("PROTON_SONY_HIDRAW_XINPUT".to_string(), "1".to_string());
    }
    out.input_routing.pad_identity = candidate.xinput;
    out.network.strategy = vec![candidate.provider];
    match candidate.boot {
        BootChoice::Parallel => {
            out.lifecycle.boot_policy = BootPolicy::Parallel;
            out.lifecycle.stagger_ms = None;
        }
        BootChoice::SequentialUntilReady => {
            out.lifecycle.boot_policy = BootPolicy::SequentialUntilReady;
            out.lifecycle.stagger_ms = None;
        }
        BootChoice::Stagger(ms) => {
            out.lifecycle.boot_policy = BootPolicy::StaggerMs;
            out.lifecycle.stagger_ms = Some(ms);
        }
    }
    out
}

pub fn render_candidate_toml(base: &RecipeV2, candidate: &Candidate) -> Result<String, ProbeError> {
    let applied = apply_candidate(base, candidate);
    toml::to_string(&applied).map_err(|e| ProbeError::RecipeParse(e.to_string()))
}

/// Deterministic host-compatibility simulation (no game launch).
///
/// Gates: `ntsync-require` needs `/dev/ntsync`; the provider artifact must
/// be locally available; Sony XInput hidraw mapping needs a Proton runner.
/// All other probes are synthetic passes — this models host eligibility
/// only, not real runtime verification.
pub fn simulate_trial(
    candidate: &Candidate,
    recipe: &RecipeV2,
    avail: &ProviderAvailability,
    ntsync_available: bool,
) -> TrialOutcome {
    let mut checks = Vec::new();
    let mut passed = true;
    let mut fail = |checks: &mut Vec<ProbeCheck>, name: &'static str, detail: String| {
        checks.push(ProbeCheck {
            name: name.to_string(),
            passed: false,
            detail,
        });
        passed = false;
    };
    if candidate.sync == SyncChoice::NtsyncRequire && !ntsync_available {
        fail(&mut checks, "ntsync_available", "ntsync-require but /dev/ntsync missing".to_string());
    } else {
        checks.push(ProbeCheck {
            name: "ntsync_available".to_string(),
            passed: true,
            detail: "sync mode compatible with host".to_string(),
        });
    }
    let status = evaluate_provider_candidate(candidate.provider, recipe, avail);
    if !status.available {
        fail(&mut checks, "provider_available", status.reason.clone());
    } else {
        checks.push(ProbeCheck {
            name: "provider_available".to_string(),
            passed: true,
            detail: status.reason.clone(),
        });
    }
    if candidate.xinput == PadIdentity::SonyXinput && recipe.launch.runner != RunnerKind::Umu {
        fail(
            &mut checks,
            "xinput_runner",
            "Sony hidraw XInput mapping requires a Proton (umu) runner".to_string(),
        );
    } else {
        checks.push(ProbeCheck {
            name: "xinput_runner".to_string(),
            passed: true,
            detail: "pad identity compatible with runner".to_string(),
        });
    }
    checks.push(ProbeCheck {
        name: "window_visible".to_string(),
        passed: true,
        detail: "synthetic simulation pass".to_string(),
    });
    checks.push(ProbeCheck {
        name: "peers_discovered".to_string(),
        passed: true,
        detail: "synthetic simulation pass".to_string(),
    });
    let elapsed_ms = match candidate.boot {
        BootChoice::Stagger(ms) => 1500 + ms,
        _ => 1500,
    };
    TrialOutcome {
        passed,
        checks,
        elapsed_ms,
    }
}
