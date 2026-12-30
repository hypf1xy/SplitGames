// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::path::PathBuf;

use split_wasm_host::aliases::{AliasError, resolve_alias};

fn roots() -> BTreeMap<String, PathBuf> {
    BTreeMap::from([("tmp".into(), PathBuf::from("/tmp/test-root"))])
}

#[test]
fn rejects_parent_absolute_and_unknown() {
    assert!(matches!(
        resolve_alias("tmp", "../escape", &roots()),
        Err(AliasError::PolicyDenied(_))
    ));
    assert!(matches!(
        resolve_alias("tmp", "/etc/passwd", &roots()),
        Err(AliasError::PolicyDenied(_))
    ));
    assert!(matches!(
        resolve_alias("bogus", "file.txt", &roots()),
        Err(AliasError::UnknownAlias(_))
    ));
    assert!(matches!(
        resolve_alias("tmp", "", &roots()),
        Err(AliasError::InvalidArgument(_))
    ));
}

#[test]
fn resolves_normal_relative_path() {
    let path = resolve_alias("tmp", "sub/dir/file.txt", &roots()).expect("resolves");
    assert_eq!(path, PathBuf::from("/tmp/test-root/sub/dir/file.txt"));
}

#[test]
fn rejects_symlink_component() {
    let dir = tempfile::tempdir().expect("tempdir");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(dir.path(), &link).expect("symlink");
    let mut roots = BTreeMap::new();
    roots.insert("tmp".into(), dir.path().to_path_buf());
    assert!(matches!(
        resolve_alias("tmp", "link/escape", &roots),
        Err(AliasError::PolicyDenied(_))
    ));
}
