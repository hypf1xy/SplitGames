// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use split_handler_spec::parse_smoke_toml;

#[test]
fn qa_smoke_toml_validates_with_sentinel() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../qa/smoke.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
    let cfg = parse_smoke_toml(&text).expect("qa/smoke.toml must validate");
    assert_eq!(cfg.backend, "gamescope-headless");
    assert!(cfg.exit_code_sentinel, "gamescope 3.17.0 #2540 guard");
    assert_eq!(cfg.seats, 2);
    assert!(cfg.assertions.all_windows_mapped);
    assert!(cfg.assertions.no_crash_exit);
    assert!(cfg.assertions.original_game_dir_untouched);
}
