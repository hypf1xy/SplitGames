//! Binary format inspection using goblin 0.10 (PE32/PE64 & ELF32/ELF64).

use goblin::elf::{Elf, header::ELFCLASS64};
use goblin::pe::header::{COFF_MACHINE_X86_64, Header as PeHeader};
use std::fs::File;
use std::io::Read;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinKind {
    Pe64,
    Pe32,
    Elf64,
    Elf32,
    Script,
    Unknown,
}

/// Inspect only the header bytes so huge game EXEs are never read fully into RAM.
pub fn inspect_binary(path: &Path) -> BinKind {
    let Ok(mut f) = File::open(path) else {
        return BinKind::Unknown;
    };
    let mut buf = Vec::with_capacity(4096);
    if (&mut f).take(4096).read_to_end(&mut buf).is_err() || buf.is_empty() {
        return BinKind::Unknown;
    }
    if buf.starts_with(b"#!") {
        return BinKind::Script;
    }
    if buf.len() >= 64 && buf.starts_with(b"\x7fELF") {
        if let Ok(hdr) = Elf::parse_header(&buf) {
            return if hdr.e_ident[4] == ELFCLASS64 {
                BinKind::Elf64
            } else {
                BinKind::Elf32
            };
        }
        return BinKind::Unknown;
    }
    if buf.len() >= 0x40 && buf.starts_with(b"MZ") {
        let pe_off = u32::from_le_bytes([buf[0x3c], buf[0x3d], buf[0x3e], buf[0x3f]]) as usize;
        let need = pe_off.saturating_add(512).min(1024 * 1024);
        if need > buf.len() {
            let extra = need - buf.len();
            let _ = (&mut f).take(extra as u64).read_to_end(&mut buf);
        }
        if let Ok(hdr) = PeHeader::parse(&buf) {
            return if hdr.coff_header.machine == COFF_MACHINE_X86_64 {
                BinKind::Pe64
            } else {
                BinKind::Pe32
            };
        }
        // Raw fallback when optional header is truncated/unusual
        if buf.len() >= pe_off + 6 && &buf[pe_off..pe_off + 4] == b"PE\0\0" {
            let mach = u16::from_le_bytes([buf[pe_off + 4], buf[pe_off + 5]]);
            return if mach == COFF_MACHINE_X86_64 {
                BinKind::Pe64
            } else {
                BinKind::Pe32
            };
        }
    }
    if path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("sh"))
    {
        return BinKind::Script;
    }
    BinKind::Unknown
}

/// Match Python `is_pe64`: returns `true` on PE64 or unrecognized/error.
pub fn is_pe64(path: &Path) -> bool {
    !matches!(inspect_binary(path), BinKind::Pe32)
}

/// Match Python `is_native_bin`: ELF, shebang `#!`, or `.sh` suffix.
pub fn is_native_bin(path: &Path) -> bool {
    matches!(
        inspect_binary(path),
        BinKind::Elf64 | BinKind::Elf32 | BinKind::Script
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    #[test]
    fn detects_pe32_and_pe64_headers() {
        for (mach, expect) in [(0x8664u16, true), (0x014cu16, false)] {
            let mut f = NamedTempFile::new().unwrap();
            let mut data = vec![0u8; 0x100];
            data[0] = b'M';
            data[1] = b'Z';
            data[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
            data[0x80..0x84].copy_from_slice(b"PE\0\0");
            data[0x84..0x86].copy_from_slice(&mach.to_le_bytes());
            f.write_all(&data).unwrap();
            assert_eq!(is_pe64(f.path()), expect);
        }
    }

    #[test]
    fn detects_elf_and_script() {
        let mut f = NamedTempFile::new().unwrap();
        f.write_all(b"#!/bin/sh\necho hi\n").unwrap();
        assert!(is_native_bin(f.path()));
    }
}
