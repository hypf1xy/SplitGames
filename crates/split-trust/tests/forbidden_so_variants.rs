// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use split_trust::check_forbidden_extension;

#[test]
fn so_variants_are_all_rejected() {
    for bad in [
        "libfoo.so",
        "libfoo.so.1",
        "libfoo.so.1a",
        "libfoo.so.dev",
        "libfoo.so.1.so.2",
        "x/libfoo.SO.2",
    ] {
        assert!(check_forbidden_extension(bad).is_err(), "{bad} must be rejected");
    }
    assert!(check_forbidden_extension("data/game.txt").is_ok());
    assert!(check_forbidden_extension("data.software").is_ok());
}
