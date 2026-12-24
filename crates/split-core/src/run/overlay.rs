use super::*;

pub(crate) fn safe_ovl_arg(p: &Path, link_dir: &Path, tag: &str) -> Result<String, String> {
    if tag.is_empty()
        || tag == "."
        || tag == ".."
        || tag.contains('/')
        || tag.contains('\\')
        || tag.contains('\0')
    {
        return Err(format!("Invalid overlay link tag: {tag}"));
    }
    let ps = p.to_string_lossy();
    if !ps.contains(':') && !ps.contains(',') && !ps.contains('\\') {
        return Ok(ps.into_owned());
    }
    if fs::symlink_metadata(link_dir)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(format!("Refusing symlink link_dir: {}", link_dir.display()));
    }
    ensure_dir_0700(link_dir).map_err(|e| e.to_string())?;
    let lp = link_dir.join(tag);
    if fs::symlink_metadata(&lp).is_ok() {
        let _ = fs::remove_file(&lp);
    }
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    std::os::unix::fs::symlink(&abs, &lp).map_err(|e| e.to_string())?;
    Ok(lp.to_string_lossy().into_owned())
}

#[cfg(test)]
mod overlay_tests {
    use super::*;

    #[test]
    fn rejects_traversal_tags_in_safe_ovl_arg() {
        let base = std::env::temp_dir().join("split-ovl-test-unused");
        for bad in ["", ".", "..", "../x", "a/b", "a\\b", "a\0b"] {
            assert!(safe_ovl_arg(Path::new("/tmp/a:b"), &base, bad).is_err());
        }
    }
}
