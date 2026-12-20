use super::*;

pub(super) fn safe_ovl_arg(p: &Path, link_dir: &Path, tag: &str) -> Result<String, String> {
    let ps = p.to_string_lossy();
    if !ps.contains(':') && !ps.contains(',') && !ps.contains('\\') {
        return Ok(ps.into_owned());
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
