use super::*;

fn load_default_proton() -> String {
    let cfg_p = crate::paths::SplitPaths::from_env()
        .map(|p| p.ui_json())
        .unwrap_or_else(|_| home_dir().join(".config/split-gui/ui.json"));
    if cfg_p.is_file() {
        match fs::read_to_string(&cfg_p) {
            Ok(txt) => match serde_json::from_str::<Value>(&txt) {
                Ok(Value::Object(map)) => {
                    if let Some(v) = map.get("default_proton") {
                        return v.as_str().unwrap_or("").trim().to_string();
                    }
                    return "Proton-GE Latest".into();
                }
                Ok(_) => {
                    eprintln!(
                        "[split-run] WARN: {} root is not a JSON object; ignoring default_proton.",
                        cfg_p.display()
                    );
                }
                Err(e) => {
                    eprintln!(
                        "[split-run] WARN: Failed to parse {}: {e}; ignoring default_proton.",
                        cfg_p.display()
                    );
                }
            },
            Err(e) => {
                eprintln!(
                    "[split-run] WARN: Failed to read {}: {e}; ignoring default_proton.",
                    cfg_p.display()
                );
            }
        }
    }
    "Proton-GE Latest".into()
}

fn find_steam_roots() -> Vec<PathBuf> {
    let home = home_dir();
    let cands = [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".steam/root"),
    ];
    let mut roots: Vec<PathBuf> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let add = |p: PathBuf, roots: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>| {
        if !p.is_dir() {
            return;
        }
        let rp = realpath_lenient(&p);
        if seen.insert(rp) {
            roots.push(p);
        }
    };
    for c in cands {
        add(c, &mut roots, &mut seen);
    }
    static PATH_RE: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r#""path"\s+"([^"]+)""#).unwrap());
    let initial = roots.clone();
    for r in initial {
        let vdf = r.join("steamapps/libraryfolders.vdf");
        if let Ok(txt) = fs::read_to_string(&vdf) {
            for caps in PATH_RE.captures_iter(&txt) {
                let mp = caps[1].replace("\\\\", "\\");
                add(PathBuf::from(mp), &mut roots, &mut seen);
            }
        }
    }
    roots
}

pub(super) fn resolve_steam_runtime(
    mode: &str,
    gameroot: &str,
    arch: &str,
) -> (Vec<String>, Vec<String>, String) {
    let m = if mode.trim().is_empty() {
        "auto".to_string()
    } else {
        mode.trim().to_ascii_lowercase()
    };
    if m == "none" {
        return (vec![], vec![], "none".into());
    }
    let gr_low = gameroot.replace('\\', "/").to_ascii_lowercase();
    let order: Vec<&str> = if m == "auto" {
        if !gr_low.contains("/steamapps/common/") {
            return (vec![], vec![], "none".into());
        }
        if arch == "x86" {
            vec!["scout", "soldier", "sniper", "4"]
        } else {
            vec!["sniper", "soldier", "scout", "4"]
        }
    } else if matches!(m.as_str(), "scout" | "soldier" | "sniper" | "4") {
        vec![m.as_str()]
    } else {
        return (vec![], vec![], "none".into());
    };

    let roots = find_steam_roots();
    let find_entry = |folder: &str, script_nm: &str| -> Option<(String, String)> {
        for r in &roots {
            let d = r.join("steamapps/common").join(folder);
            let ep = d.join(script_nm);
            if is_executable_file(&ep) {
                return Some((
                    d.to_string_lossy().into_owned(),
                    ep.to_string_lossy().into_owned(),
                ));
            }
        }
        None
    };

    for kind in order {
        match kind {
            "scout" => {
                if let (Some((sol_d, sol_e)), Some((sct_d, sct_e))) = (
                    find_entry("SteamLinuxRuntime_soldier", "_v2-entry-point"),
                    find_entry("SteamLinuxRuntime", "scout-on-soldier-entry-point-v2"),
                ) {
                    return (
                        vec![sol_d, sct_d],
                        vec![sol_e, "--verb=run".into(), "--".into(), sct_e, "--".into()],
                        "scout".into(),
                    );
                }
            }
            "soldier" => {
                if let Some((d, ep)) = find_entry("SteamLinuxRuntime_soldier", "_v2-entry-point") {
                    return (
                        vec![d],
                        vec![ep, "--verb=run".into(), "--".into()],
                        "soldier".into(),
                    );
                }
            }
            "sniper" => {
                if let Some((d, ep)) = find_entry("SteamLinuxRuntime_sniper", "_v2-entry-point") {
                    return (
                        vec![d],
                        vec![ep, "--verb=run".into(), "--".into()],
                        "sniper".into(),
                    );
                }
            }
            "4" => {
                if let Some((d, ep)) = find_entry("SteamLinuxRuntime_4", "_v2-entry-point") {
                    return (
                        vec![d],
                        vec![ep, "--verb=run".into(), "--".into()],
                        "4".into(),
                    );
                }
            }
            _ => {}
        }
    }
    (vec![], vec![], "none".into())
}

pub(super) fn warn_low_ram(players: usize, native: bool) {
    let Ok(meminfo) = fs::read_to_string("/proc/meminfo") else {
        return;
    };
    let mut avail_kb = 0u64;
    for ln in meminfo.lines() {
        if let Some(rest) = ln.strip_prefix("MemAvailable:") {
            avail_kb = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(0);
            break;
        }
    }
    if avail_kb == 0 {
        return;
    }
    let avail_gb = avail_kb as f64 / (1024.0 * 1024.0);
    let need_gb = (if native { 1.5 } else { 3.0 }) * players as f64;
    if avail_gb < need_gb || (players >= 3 && avail_gb < 8.0) {
        println!(
            "  [WARN] Low free RAM ({avail_gb:.1} GiB). {players} players may hit OOM/swap."
        );
    }
}

fn valid_proton_dir(d: &Path) -> bool {
    d.is_dir()
        && (d.join("proton").is_file()
            || d.join("bin/wine").is_file()
            || d.join("files/bin/wine").is_file())
}

pub(super) fn resolve_proton(cfg: &Map<String, Value>) -> Option<PathBuf> {
    let wine_root = home_dir().join(".local/share/lutris/runners/wine");
    let mut proton_name = cfg
        .get("proton")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(load_default_proton);

    if proton_name.is_empty() {
        static LUTRIS_WINE_VERSION_RE: std::sync::LazyLock<Regex> =
            std::sync::LazyLock::new(|| {
                Regex::new(
                    r#"(?m)^wine:\s*\n(?:[ \t]+.*\n)*?[ \t]+version:\s*['"]?([^'"\n#]+)['"]?"#,
                )
                .expect("lutris wine version regex")
            });
        for wy in [
            home_dir().join(".config/lutris/runners/wine.yml"),
            home_dir().join(".local/share/lutris/runners/wine.yml"),
        ] {
            if let Ok(txt) = fs::read_to_string(&wy)
                && let Some(caps) = LUTRIS_WINE_VERSION_RE.captures(&txt)
            {
                proton_name = caps[1].trim().to_string();
                break;
            }
        }
    }
    let proton_exp = if let Some(rest) = proton_name.strip_prefix("~/") {
        home_dir().join(rest)
    } else if !proton_name.is_empty() {
        PathBuf::from(&proton_name)
    } else {
        PathBuf::new()
    };
    const SYSTEM_PROTON_ROOTS: &[&str] = &[
        "/usr/share/steam/compatibilitytools.d",
        "/usr/share/steam",
        "/usr/lib/steam",
    ];
    let candidate = if !proton_exp.as_os_str().is_empty() && proton_exp.is_absolute() {
        // Absolute / `~` paths must canonicalize and stay under the home dir
        // or an explicit system Proton root (e.g. Steam's compatibilitytools.d).
        let home_canon = home_dir().canonicalize().unwrap_or_else(|_| home_dir());
        let allowed = std::iter::once(home_canon)
            .chain(SYSTEM_PROTON_ROOTS.iter().map(|r| {
                Path::new(r).canonicalize().unwrap_or_else(|_| PathBuf::from(r))
            }));
        match proton_exp.canonicalize() {
            Ok(canon) if allowed.into_iter().any(|root| canon.starts_with(&root)) => canon,
            _ => PathBuf::new(),
        }
    } else if !proton_name.is_empty()
        && !proton_exp
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
    {
        wine_root.join(&proton_name)
    } else {
        PathBuf::new()
    };
    if valid_proton_dir(&candidate) {
        return Some(candidate);
    }
    if !proton_name.is_empty() {
        println!(
            "  [WARN] Configured Proton '{proton_name}' not found; searching fallback runners..."
        );
    }
    let mut cands = vec![
        wine_root.join("Proton-GE Latest"),
        wine_root.join("Proton-CachyOS Latest-x86_64_v3"),
        wine_root.join("GDK-Proton11-17"),
    ];
    for root in [wine_root.clone()]
        .into_iter()
        .chain(SYSTEM_PROTON_ROOTS.iter().map(PathBuf::from))
    {
        if let Ok(rd) = fs::read_dir(&root) {
            let mut extras: Vec<PathBuf> = rd
                .flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    if name.to_ascii_lowercase().contains("proton") {
                        Some(e.path())
                    } else {
                        None
                    }
                })
                .collect();
            extras.sort();
            cands.extend(extras);
        }
    }
    cands.into_iter().find(|d| valid_proton_dir(d))
}

pub(super) fn sanitized_base_env() -> HashMap<String, String> {
    let mut env: HashMap<String, String> = std::env::vars().collect();
    // Restore original host LD_LIBRARY_PATH when launched from an AppImage wrapper.
    if let Some(orig_lp) = env.remove("SPLIT_ORIG_LD_LIBRARY_PATH") {
        if orig_lp.is_empty() {
            env.remove("LD_LIBRARY_PATH");
        } else {
            env.insert("LD_LIBRARY_PATH".into(), orig_lp);
        }
    }
    if let Some(lp) = env.get("LD_LIBRARY_PATH").cloned() {
        let kept: Vec<&str> = lp
            .split(':')
            .filter(|x| !x.is_empty() && !x.contains("/lutris/runtime/"))
            .collect();
        if kept.is_empty() {
            env.remove("LD_LIBRARY_PATH");
        } else {
            env.insert("LD_LIBRARY_PATH".into(), kept.join(":"));
        }
    }
    for k in [
        "PYTHONPATH",
        "PYTHONSTARTUP",
        "PYTHONHOME",
        "LD_DEBUG",
        "LD_ORIGIN_PATH",
        "LD_DYNAMIC_WEAK",
        "PERL5OPT",
        "RUBYOPT",
        "NODE_OPTIONS",
        "IFS",
        "CDPATH",
        "STEAM_RUNTIME",
        "PRESSURE_VESSEL_RUNTIME",
        "LD_PRELOAD",
        "LD_AUDIT",
        "BASH_ENV",
        "ENV",
        "GCONV_PATH",
        "QT_PLUGIN_PATH",
        "QT_QPA_PLATFORM_PLUGIN_PATH",
        "QML_IMPORT_PATH",
        "QML2_IMPORT_PATH",
        "MANGOHUD",
        "MANGOHUD_CONFIG",
        "MANGOHUD_CONFIGFILE",
        "MANGOHUD_DLSYM",
        "ENABLE_VKBASALT",
        "ENABLE_GAMESCOPE_WSI",
        "MESA_LOADER_DRIVER_OVERRIDE",
        "GALLIUM_DRIVER",
        "GAMEID",
        "APPIMAGE_EXTRACT_AND_RUN",
        "OPENSSL_CONF",
        "DOTNET_STARTUP_HOOKS",
        "GLIBC_TUNABLES",
        "SPLIT_SESSION",
        "SPLIT_GAME",
        "SPLIT_SANDBOX_BACKEND",
        "SPLIT_LANDLOCK",
        "SPLIT_GAMESCOPE_BIN",
        "SPLIT_NS_HELPER",
        "SPLIT_DEBUG",
        "SPLIT_WM",
        "SPLIT_GOLDBERG_DIR",
        "SPLIT_BIN_DIR",
        "SPLIT_UNSHARE_IPC",
        "SPLIT_ISOLATE_DEV",
        "SPLIT_INPUT_WHITELIST",
        "SPLIT_WATCH_PID",
        "SPLIT_RELAY_STATUS_SOCK",
    ] {
        env.remove(k);
    }
    env
}
