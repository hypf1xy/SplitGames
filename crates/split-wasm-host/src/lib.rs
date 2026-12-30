// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! `split-wasm-host` (P2-04): feature-gated (`wasm-hooks`) wasmtime
//! component host for `wit/handler.wit`. Without the feature the
//! binary fails closed. Policy/alias/limit modules are feature-free
//! and unit-testable.

pub mod aliases;
pub mod error;
pub mod limits;
pub mod policy;

#[cfg(feature = "wasm-hooks")]
pub mod host;

#[cfg(feature = "wasm-hooks")]
pub mod cli;

#[cfg(feature = "wasm-hooks")]
pub use host::{HostOptions, HookResult, run_hook};
