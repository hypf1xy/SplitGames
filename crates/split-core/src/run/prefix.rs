use super::*;

pub(super) fn to_win_path(p: &Path) -> String {
    let abs = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir().unwrap_or_default().join(p)
    };
    format!("Z:{}", abs.to_string_lossy().replace('/', "\\"))
}

pub fn stable_steamid(pname: &str) -> u64 {
    match pname {
        "Player1" => 76561197960287931,
        "Player2" => 76561197960287932,
        "Player3" => 76561197960287933,
        "Player4" => 76561197960287934,
        _ => {
            let hex = sha256_hex(format!("split-steamid:{pname}").as_bytes());
            let h = u64::from_str_radix(&hex[..8], 16).unwrap_or(0);
            76561197960288000 + (h % 1_000_000)
        }
    }
}

fn is_valid_sid64_str(cv: &str) -> bool {
    cv.len() == 17 && cv.starts_with("7656119") && cv.bytes().all(|b| b.is_ascii_digit())
}

pub(super) fn read_existing_steamid(paths: &[PathBuf]) -> Option<u64> {
    for p in paths {
        if !p.is_file() {
            continue;
        }
        let Ok(raw) = fs::read_to_string(p) else {
            continue;
        };
        let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
        let mut sec = String::new();
        for ln in text.lines() {
            let st = ln.trim();
            if st.starts_with('[') && st.ends_with(']') {
                sec = st.to_ascii_lowercase();
                continue;
            }
            if sec == "[user::general]"
                && !st.starts_with('#')
                && !st.starts_with(';')
                && let Some((k, v)) = st.split_once('=')
                && k.trim().eq_ignore_ascii_case("account_steamid")
            {
                let cv = v.trim();
                if is_valid_sid64_str(cv) {
                    return cv.parse::<u64>().ok();
                }
            }
        }
    }
    None
}

fn acquire_ini_lock(path: &Path) -> Result<nix::fcntl::Flock<std::fs::File>, String> {
    let sdir = split_run_dir();
    let _ = ensure_dir_0700(&sdir);
    let h = sha256_hex(path.to_string_lossy().as_bytes());
    let lk = sdir.join(format!("ini-{}.lock", &h[..12]));
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits())
        .mode(0o600)
        .open(&lk)
        .map_err(|e| e.to_string())?;
    Flock::lock(file, FlockArg::LockExclusive).map_err(|(_, e)| e.to_string())
}

pub(super) fn sync_user_ini(path: &Path, pname: &str, steamid: u64) -> Result<(), String> {
    if pname.contains(['\r', '\n']) {
        return Err("pname contains CR/LF (INI injection)".into());
    }
    // Lock before checking/reading the target (SG-38).
    let _guard = acquire_ini_lock(path)?;
    if fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return Err(format!("Refusing symlink INI: {}", path.display()));
    }
    if !path.is_file() {
        let body = format!(
            "[user::general]\naccount_name={pname}\naccount_steamid={steamid}\nlanguage=english\nip_country=US\n"
        );
        return write_atomic(path, body.as_bytes(), 0o644).map_err(|e| e.to_string());
    }
    let raw = match OpenOptions::new()
        .read(true)
        .custom_flags(nix::fcntl::OFlag::O_NOFOLLOW.bits())
        .open(path)
        .and_then(|mut f| {
            let mut buf = Vec::new();
            std::io::Read::read_to_end(&mut f, &mut buf).map(|_| buf)
        }) {
        Ok(bytes) => {
            if bytes.len() > 2 * 1024 * 1024 {
                return Err(format!("Refusing oversized INI ({} bytes): {}", bytes.len(), path.display()));
            }
            String::from_utf8(bytes)
                .map_err(|e| format!("Refusing to overwrite non-UTF-8 {}: {e}", path.display()))?
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("Cannot read {}: {e}", path.display())),
    };
    let text = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    // First pass: preserve any active valid account_steamid even if a commented line appears above it.
    let mut existing_valid_id: Option<String> = None;
    {
        let mut scan_sec = String::new();
        for ln in text.lines() {
            let st = ln.trim();
            if st.starts_with('[') && st.ends_with(']') {
                scan_sec = st.to_ascii_lowercase();
                continue;
            }
            if scan_sec == "[user::general]"
                && !st.starts_with('#')
                && !st.starts_with(';')
                && let Some((k, v)) = st.split_once('=')
                && k.trim().eq_ignore_ascii_case("account_steamid")
            {
                let cv = v.trim();
                if is_valid_sid64_str(cv) {
                    existing_valid_id = Some(cv.to_string());
                    break;
                }
            }
        }
    }
    let target_id = existing_valid_id.unwrap_or_else(|| steamid.to_string());
    let mut out: Vec<String> = Vec::new();
    let mut sec = String::new();
    let mut saw_gen = false;
    let mut set_nm = false;
    let mut set_id = false;
    for ln in text.lines() {
        let st = ln.trim();
        if st.starts_with('[') && st.ends_with(']') {
            if sec == "[user::general]" {
                if !set_nm {
                    out.push(format!("account_name={pname}"));
                    set_nm = true;
                }
                if !set_id {
                    out.push(format!("account_steamid={target_id}"));
                    set_id = true;
                }
            }
            sec = st.to_ascii_lowercase();
            if sec == "[user::general]" {
                saw_gen = true;
            }
            out.push(ln.to_string());
            continue;
        }
        if sec == "[user::general]" {
            let low_c = st
                .trim_start_matches(['#', ';'])
                .trim()
                .to_ascii_lowercase()
                .replace([' ', '\t'], "");
            if low_c.starts_with("account_name=") {
                if !set_nm {
                    out.push(format!("account_name={pname}"));
                    set_nm = true;
                }
                continue;
            }
            if low_c.starts_with("account_steamid=") {
                if !set_id {
                    out.push(format!("account_steamid={target_id}"));
                    set_id = true;
                }
                continue;
            }
        }
        out.push(ln.to_string());
    }
    if sec == "[user::general]" {
        if !set_nm {
            out.push(format!("account_name={pname}"));
        }
        if !set_id {
            out.push(format!("account_steamid={target_id}"));
        }
    }
    if !saw_gen {
        let mut head = vec![
            "[user::general]".to_string(),
            format!("account_name={pname}"),
            format!("account_steamid={steamid}"),
            "language=english".to_string(),
            "ip_country=US".to_string(),
            String::new(),
        ];
        head.extend(out);
        out = head;
    }
    let mut final_txt = out.join("\n");
    final_txt.push('\n');
    write_atomic(path, final_txt.as_bytes(), 0o644).map_err(|e| e.to_string())
}

pub(super) fn check_emu_username_mismatch(p_ovl: &Path, pname: &str, slot: usize, slug: &str) {
    if !p_ovl.is_dir() {
        return;
    }
    let mut stack = vec![p_ovl.to_path_buf()];
    let mut checked_eos = false;
    let mut checked_gal = false;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for entry in rd.flatten() {
            let p = entry.path();
            let Ok(ft) = entry.file_type() else { continue };
            if ft.is_dir() {
                stack.push(p);
                continue;
            }
            let fnm = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if fnm == "nemirtingasepicemu.json" && !checked_eos {
                checked_eos = true;
                if let Ok(raw) = fs::read_to_string(&p)
                    && let Ok(v) = serde_json::from_str::<Value>(&raw)
                    && let Some(eu) = v
                        .get("EOSEmu")
                        .and_then(|x| x.get("User"))
                        .and_then(|x| x.get("UserName"))
                        .and_then(Value::as_str)
                    && !eu.is_empty()
                    && eu != pname
                {
                    println!("  [WARN] P{slot} EOS username ({eu}) != {pname}. Run: split-upgrade {slug}");
                }
                continue;
            }
            if fnm == "nemirtingasgalaxyemu.json" && !checked_gal {
                checked_gal = true;
                if let Ok(raw) = fs::read_to_string(&p)
                    && let Ok(v) = serde_json::from_str::<Value>(&raw)
                    && let Some(gu) = v.get("username").and_then(Value::as_str)
                    && !gu.is_empty()
                    && gu != pname
                {
                    println!("  [WARN] P{slot} Galaxy username ({gu}) != {pname}. Run: split-upgrade {slug}");
                }
                continue;
            }
        }
    }
}
