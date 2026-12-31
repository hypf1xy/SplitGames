// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! P3-03 QA gate: no forbidden binary/script or symlink may live under
//! `recipes/**` (the DLL ban, §6.7 / §6.12). This reuses the same
//! `check_forbidden_extension` policy used for `.sgh` packages.

use std::path::Path;

use split_trust::check_forbidden_extension;

fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap_or_else(|e| panic!("read_dir {dir:?}: {e}")) {
        let entry = entry.unwrap_or_else(|e| panic!("entry in {dir:?}: {e}"));
        let path = entry.path();
        let meta = std::fs::symlink_metadata(&path).unwrap_or_else(|e| panic!("metadata {path:?}: {e}"));
        assert!(!meta.file_type().is_symlink(), "symlink under recipes/**: {path:?}");
        if meta.is_dir() {
            walk(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn recipes_tree_has_no_forbidden_binaries_or_symlinks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    assert!(root.is_dir(), "recipes dir missing: {root:?}");
    let mut files = Vec::new();
    walk(&root, &mut files);
    assert!(
        files.iter().any(|p| p.file_name().and_then(|n| n.to_str()) == Some("recipe.toml")),
        "expected at least one recipe.toml under recipes/**"
    );
    for file in &files {
        let rel = file
            .strip_prefix(&root)
            .unwrap_or_else(|_| panic!("{file:?} outside {root:?}"))
            .to_string_lossy()
            .into_owned();
        check_forbidden_extension(&rel)
            .unwrap_or_else(|e| panic!("forbidden binary under recipes/**: {rel}: {e}"));
    }
}
