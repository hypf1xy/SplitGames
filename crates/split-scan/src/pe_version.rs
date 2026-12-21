//! Bounded, zero-`unsafe` Windows PE `VS_VERSIONINFO` extractor built on `goblin`.

use goblin::pe::PE;
use goblin::pe::section_table::SectionTable;

const RT_VERSION: u32 = 16;
const MAX_DIR_ENTRIES: usize = 256;
const MAX_VERSION_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PeVersionInfo {
    pub product_name: Option<String>,
    pub original_filename: Option<String>,
    pub company_name: Option<String>,
    pub file_version: Option<String>,
    pub file_description: Option<String>,
}

impl PeVersionInfo {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.product_name.is_none()
            && self.original_filename.is_none()
            && self.company_name.is_none()
            && self.file_version.is_none()
            && self.file_description.is_none()
    }
}

struct NodeInfo {
    key: String,
    w_type: u16,
    val_off: usize,
    val_end: usize,
    children_off: usize,
    node_end: usize,
}

fn u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let sl = buf.get(off..off.checked_add(2)?)?;
    Some(u16::from_le_bytes([sl[0], sl[1]]))
}

fn u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let sl = buf.get(off..off.checked_add(4)?)?;
    Some(u32::from_le_bytes([sl[0], sl[1], sl[2], sl[3]]))
}

fn align4(n: usize) -> Option<usize> {
    n.checked_add(3).map(|v| v & !3)
}

fn rva_to_off(sections: &[SectionTable], rva: u32) -> Option<usize> {
    for s in sections {
        let va = s.virtual_address;
        if rva >= va {
            let delta = rva - va;
            if delta < s.size_of_raw_data {
                return s.pointer_to_raw_data.checked_add(delta).map(|v| v as usize);
            }
        }
    }
    None
}

fn read_dir_entries(bytes: &[u8], dir_off: usize) -> Option<Vec<(u32, u32)>> {
    let named = u16_le(bytes, dir_off.checked_add(12)?)? as usize;
    let ids = u16_le(bytes, dir_off.checked_add(14)?)? as usize;
    let total = named.saturating_add(ids).min(MAX_DIR_ENTRIES);
    let mut out = Vec::with_capacity(total);
    let table_off = dir_off.checked_add(16)?;
    for i in 0..total {
        let ent_off = table_off.checked_add(i.checked_mul(8)?)?;
        out.push((u32_le(bytes, ent_off)?, u32_le(bytes, ent_off.checked_add(4)?)?));
    }
    Some(out)
}

fn read_utf16_z(buf: &[u8], start: usize, end: usize) -> Option<(String, usize)> {
    let mut units = Vec::new();
    let mut pos = start;
    while pos.checked_add(2)? <= end {
        let u = u16_le(buf, pos)?;
        pos += 2;
        if u == 0 {
            return Some((String::from_utf16_lossy(&units), pos));
        }
        units.push(u);
    }
    Some((String::from_utf16_lossy(&units), pos))
}

fn parse_node(buf: &[u8], off: usize) -> Option<NodeInfo> {
    let len = u16_le(buf, off)? as usize;
    if len < 6 {
        return None;
    }
    let val_len = u16_le(buf, off.checked_add(2)?)? as usize;
    let w_type = u16_le(buf, off.checked_add(4)?)?;
    let node_end = off.checked_add(len)?.min(buf.len());
    let (key, after_key) = read_utf16_z(buf, off.checked_add(6)?, node_end)?;
    let val_off = align4(after_key)?.min(node_end);
    let val_bytes = if w_type == 1 {
        val_len.saturating_mul(2)
    } else {
        val_len
    };
    let val_end = val_off.checked_add(val_bytes)?.min(node_end);
    let children_off = align4(val_end)?.min(node_end);
    Some(NodeInfo {
        key,
        w_type,
        val_off,
        val_end,
        children_off,
        node_end,
    })
}

fn parse_vs_version_info(buf: &[u8]) -> Option<PeVersionInfo> {
    let root = parse_node(buf, 0)?;
    if root.key != "VS_VERSION_INFO" {
        return None;
    }
    let mut out = PeVersionInfo::default();
    let mut child_off = root.children_off;
    while child_off.checked_add(6)? <= root.node_end {
        let Some(child) = parse_node(buf, child_off) else {
            break;
        };
        if child.key == "StringFileInfo" {
            let mut tbl_off = child.children_off;
            while tbl_off.checked_add(6)? <= child.node_end {
                let Some(tbl) = parse_node(buf, tbl_off) else {
                    break;
                };
                let mut str_off = tbl.children_off;
                while str_off.checked_add(6)? <= tbl.node_end {
                    let Some(entry) = parse_node(buf, str_off) else {
                        break;
                    };
                    if entry.w_type == 1 && entry.val_off < entry.val_end {
                        let (val, _) = read_utf16_z(buf, entry.val_off, entry.val_end)?;
                        let trimmed = val.trim().to_owned();
                        if !trimmed.is_empty() {
                            match entry.key.to_ascii_lowercase().as_str() {
                                "productname" if out.product_name.is_none() => {
                                    out.product_name = Some(trimmed);
                                }
                                "originalfilename" if out.original_filename.is_none() => {
                                    out.original_filename = Some(trimmed);
                                }
                                "companyname" if out.company_name.is_none() => {
                                    out.company_name = Some(trimmed);
                                }
                                "fileversion" if out.file_version.is_none() => {
                                    out.file_version = Some(trimmed);
                                }
                                "filedescription" if out.file_description.is_none() => {
                                    out.file_description = Some(trimmed);
                                }
                                _ => {}
                            }
                        }
                    }
                    let next = align4(entry.node_end)?;
                    if next <= str_off {
                        break;
                    }
                    str_off = next;
                }
                let next_tbl = align4(tbl.node_end)?;
                if next_tbl <= tbl_off {
                    break;
                }
                tbl_off = next_tbl;
            }
        }
        let next_child = align4(child.node_end)?;
        if next_child <= child_off {
            break;
        }
        child_off = next_child;
    }
    (!out.is_empty()).then_some(out)
}

/// Extracts `VS_VERSIONINFO` string fields from raw PE32 or PE64 bytes.
#[must_use]
pub fn extract_pe_version_info(bytes: &[u8]) -> Option<PeVersionInfo> {
    if !bytes.starts_with(b"MZ") {
        return None;
    }
    let pe = PE::parse(bytes).ok()?;
    let opt = pe.header.optional_header.as_ref()?;
    let res_dir = opt.data_directories.get_resource_table()?;
    if res_dir.virtual_address == 0 || res_dir.size == 0 {
        return None;
    }
    let res_base = rva_to_off(&pe.sections, res_dir.virtual_address)?;
    let l1 = read_dir_entries(bytes, res_base)?;
    let (_, type_off) = l1.into_iter().find(|(id, off)| {
        (id & 0x8000_0000) == 0 && *id == RT_VERSION && (off & 0x8000_0000) != 0
    })?;
    let l2_dir = res_base.checked_add((type_off & 0x7FFF_FFFF) as usize)?;
    let l2 = read_dir_entries(bytes, l2_dir)?;
    let (_, name_off) = l2.into_iter().find(|(_, off)| (off & 0x8000_0000) != 0)?;
    let l3_dir = res_base.checked_add((name_off & 0x7FFF_FFFF) as usize)?;
    let l3 = read_dir_entries(bytes, l3_dir)?;
    let (_, data_ent_rel) = l3.into_iter().find(|(_, off)| (off & 0x8000_0000) == 0)?;
    let data_ent = res_base.checked_add(data_ent_rel as usize)?;
    let data_rva = u32_le(bytes, data_ent)?;
    let data_size = u32_le(bytes, data_ent.checked_add(4)?)? as usize;
    if data_size == 0 || data_size > MAX_VERSION_BYTES {
        return None;
    }
    let data_off = rva_to_off(&pe.sections, data_rva)?;
    let ver_slice = bytes.get(data_off..data_off.checked_add(data_size)?)?;
    parse_vs_version_info(ver_slice)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pad4(buf: &mut Vec<u8>) {
        while !buf.len().is_multiple_of(4) {
            buf.push(0);
        }
    }

    fn utf16z_bytes(s: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity((s.len() + 1) * 2);
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out.extend_from_slice(&[0, 0]);
        out
    }

    fn build_node(key: &str, w_type: u16, value: &[u8], val_len_units: u16, children: &[Vec<u8>]) -> Vec<u8> {
        let mut buf = vec![0u8; 6];
        buf.extend_from_slice(&utf16z_bytes(key));
        pad4(&mut buf);
        buf.extend_from_slice(value);
        pad4(&mut buf);
        for ch in children {
            pad4(&mut buf);
            buf.extend_from_slice(ch);
        }
        let total = buf.len() as u16;
        buf[0..2].copy_from_slice(&total.to_le_bytes());
        buf[2..4].copy_from_slice(&val_len_units.to_le_bytes());
        buf[4..6].copy_from_slice(&w_type.to_le_bytes());
        buf
    }

    #[test]
    fn parses_synthetic_vs_version_info_and_survives_garbage() {
        assert!(extract_pe_version_info(b"").is_none());
        assert!(extract_pe_version_info(b"MZshort").is_none());
        assert!(parse_vs_version_info(&[0u8; 32]).is_none());

        let str_entry = |k: &str, v: &str| {
            let vb = utf16z_bytes(v);
            build_node(k, 1, &vb, (vb.len() / 2) as u16, &[])
        };
        let lang_tbl = build_node(
            "040904B0",
            1,
            &[],
            0,
            &[
                str_entry("ProductName", "Call of Duty: Black Ops II"),
                str_entry("OriginalFilename", "t6mp.exe"),
                str_entry("FileVersion", "1.0.0.1"),
            ],
        );
        let sfi = build_node("StringFileInfo", 1, &[], 0, &[lang_tbl]);
        let root = build_node("VS_VERSION_INFO", 0, &[0u8; 52], 52, &[sfi]);

        let parsed = parse_vs_version_info(&root).expect("should parse");
        assert_eq!(parsed.product_name.as_deref(), Some("Call of Duty: Black Ops II"));
        assert_eq!(parsed.original_filename.as_deref(), Some("t6mp.exe"));
        assert_eq!(parsed.file_version.as_deref(), Some("1.0.0.1"));
    }
}
