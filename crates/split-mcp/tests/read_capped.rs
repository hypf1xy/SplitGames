// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

use std::os::unix::fs::symlink;
use std::path::PathBuf;

use split_mcp::error::{McpError, read_capped_file};

#[test]
fn read_capped_file_rejects_symlink_fifo_and_oversize() {
    let dir = tempfile::tempdir().expect("tempdir");
    let ok = dir.path().join("ok.txt");
    std::fs::write(&ok, b"hello").expect("write");
    assert_eq!(read_capped_file(&ok, 10).expect("read ok"), b"hello");

    let link = dir.path().join("link.txt");
    symlink(&ok, &link).expect("symlink");
    assert!(matches!(read_capped_file(&link, 10), Err(McpError::Io { .. })));

    let fifo = dir.path().join("fifo");
    let fifo_c = std::ffi::CString::new(fifo.to_string_lossy().into_owned()).expect("cstring");
    assert_eq!(unsafe { libc::mkfifo(fifo_c.as_ptr(), 0o600) }, 0);
    // FIFO must be rejected on fd type check, not hang on read.
    assert!(read_capped_file(&fifo, 10).is_err());

    let big = dir.path().join("big.bin");
    std::fs::write(&big, vec![0u8; 11]).expect("write big");
    assert!(matches!(
        read_capped_file(&big, 10),
        Err(McpError::Oversize(_))
    ));

    let _ = PathBuf::from("/dev/zero");
    assert!(read_capped_file(&PathBuf::from("/dev/zero"), 10).is_err());
}
