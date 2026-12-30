// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::process::ExitCode;

fn main() -> ExitCode {
    #[cfg(feature = "wasm-hooks")]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        ExitCode::from(split_wasm_host::cli::cli_main(&args) as u8)
    }
    #[cfg(not(feature = "wasm-hooks"))]
    {
        eprintln!("ERROR: wasm-hooks feature is disabled; rebuild with --features wasm-hooks");
        ExitCode::from(2)
    }
}
