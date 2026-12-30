// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! "Bana Öğret" teach mode (P2-01): two-round clean-overlay snapshot diff
//! producing `[[config]]` (and `user.reg`) blocks.
//!
//! The crate is offline only — it never launches a game. The user captures
//! snapshots of the clean overlay before and after each teach round, and
//! `split-probe teach` intersects the two rounds so volatile noise
//! (timestamps, counters) is rejected instead of emitted.

pub mod cli;
pub mod diff;
pub mod error;
pub mod render;
pub mod snapshot;
pub mod solve;
pub mod teach;

pub use cli::cli_main;
pub use diff::{FileDiff, KeyChange, diff_snapshot, infer_format};
pub use error::ProbeError;
pub use render::render_config_fragment;
pub use snapshot::{Snapshot, SnapshotFile, load_snapshot};
pub use teach::{RejectedChange, RejectionReason, TeachOptions, TeachResult, parse_root, teach};
pub use solve::{
    BootChoice, Candidate, ProbeCheck, SolveBudget, SolveOptions, SolveResult, SyncChoice,
    TrialOutcome, TrialRecord, Wow64Choice, apply_candidate, baseline_boot, baseline_provider,
    baseline_sync, baseline_wow64, render_candidate_toml, simulate_trial, solve,
};
