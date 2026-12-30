// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! "Bana Öğret" teach mode (P2-01): two-round clean-overlay snapshot diff
//! producing `[[config]]` (and `user.reg`) blocks, plus P3-01 black-box trace
//! (static `goblin` inspection + captured `strace`/`WINEDEBUG`/fanotify
//! parsers) producing a confidence-scored draft `recipe.toml`.
//!
//! The crate is offline only — it never launches a game. The user captures
//! snapshots of the clean overlay before and after each teach round, and
//! `split-probe teach` intersects the two rounds so volatile noise
//! (timestamps, counters) is rejected instead of emitted. `split-probe trace`
//! only parses captured trace files; real collection backends are traits
//! with fail-closed defaults.

pub mod cli;
pub mod diff;
pub mod draft;
pub mod error;
pub mod render;
pub mod snapshot;
pub mod solve;
pub mod static_inspect;
pub mod teach;
pub mod trace;

pub use cli::cli_main;
pub use diff::{FileDiff, KeyChange, diff_snapshot, infer_format};
pub use draft::{DraftOptions, render_draft_recipe};
pub use error::ProbeError;
pub use render::render_config_fragment;
pub use static_inspect::{
    BinaryFormat, EngineGuess, MAX_INSPECT_BYTES, SdkKind, StaticInspect, classify_import,
    inspect_binary_bytes, inspect_binary_file, scan_layout,
};
pub use trace::{
    FanotifyBackend, NoLaunchRunner, ObservedPath, ObservedPort, PathCategory, PathKind,
    TraceFacts, TraceProto, TraceReport, TraceRunner, UnavailableFanotify, build_report,
    classify_path, confidence, merge_facts, parse_fanotify_jsonl, parse_strace, parse_winedebug,
};
pub use snapshot::{Snapshot, SnapshotFile, load_snapshot};
pub use teach::{RejectedChange, RejectionReason, TeachOptions, TeachResult, parse_root, teach};
pub use solve::{
    BootChoice, Candidate, ProbeCheck, SolveBudget, SolveOptions, SolveResult, SyncChoice,
    TrialOutcome, TrialRecord, Wow64Choice, apply_candidate, baseline_boot, baseline_provider,
    baseline_sync, baseline_wow64, render_candidate_toml, simulate_trial, solve,
};
