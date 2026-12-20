use super::*;

pub(super) fn find_exe_case(root: &Path, rel_exe: &str) -> String {
    let norm = rel_exe.replace('\\', "/");
    if root.join(&norm).exists() {
        return norm;
    }
    let mut cur = root.to_path_buf();
    let mut out = Vec::new();
    for part in norm.split('/').filter(|p| !p.is_empty() && *p != ".") {
        if !cur.is_dir() {
            return norm;
        }
        let hit = fs::read_dir(&cur).ok().and_then(|rd| {
            rd.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .find(|nm| nm.eq_ignore_ascii_case(part))
        });
        let Some(hit) = hit else {
            return norm;
        };
        cur.push(&hit);
        out.push(hit);
    }
    if out.is_empty() {
        norm
    } else {
        out.join("/")
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fmt_args(
    raw: Option<&Value>,
    iw: i32,
    ih: i32,
    ow: i32,
    oh: i32,
    slot: usize,
    profile: &str,
    players: usize,
) -> Vec<String> {
    let toks: Vec<String> = match raw {
        Some(Value::String(s)) => posix_shlex_split(s),
        Some(Value::Array(arr)) => arr
            .iter()
            .map(|v| match v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            })
            .collect(),
        _ => Vec::new(),
    };
    let prof = if profile.is_empty() {
        format!("Player{slot}")
    } else {
        profile.to_string()
    };
    toks.into_iter()
        .map(|tk| {
            tk.replace("{iw}", &iw.to_string())
                .replace("{ih}", &ih.to_string())
                .replace("{ow}", &ow.to_string())
                .replace("{oh}", &oh.to_string())
                .replace("{slot}", &slot.to_string())
                .replace("{profile}", &prof)
                .replace("{players}", &players.to_string())
        })
        .collect()
}

pub(super) fn self_subcmd(tool_name: &str, subcmd: &str) -> Vec<String> {
    if let Some(bd) = std::env::var_os("SPLIT_BIN_DIR").filter(|s| !s.is_empty()) {
        let cand = PathBuf::from(bd).join(tool_name);
        if cand.is_file() {
            return vec![cand.to_string_lossy().into_owned()];
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        let bn = exe
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        if matches!(bn.as_str(), "splitgames" | "split-cli") {
            return vec![exe.to_string_lossy().into_owned(), subcmd.into()];
        }
    }
    vec![resolve_tool(tool_name).to_string_lossy().into_owned()]
}

#[allow(clippy::too_many_arguments)]
pub(super) fn compute_inst_res(
    cfg: &Map<String, Value>,
    mons: &[(i32, i32, i32, i32)],
    idx: usize,
    players: usize,
    vertical_2p: bool,
    force_split: bool,
) -> (i32, i32, i32, i32, bool) {
    let (mw, mh) = (mons[0].2, mons[0].3);
    let (hw, hh) = (mw / 2, mh / 2);
    let pmons: Vec<usize> = cfg
        .get("player_monitors")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64().map(|u| u as usize))
                .collect()
        })
        .unwrap_or_default();
    let lmode = cfg_str(cfg, "layout_mode").to_ascii_lowercase();
    let div = cfg_i64(cfg, "divider_px", 0).clamp(0, 16) as i32;

    let (mut ow, mut oh) = if let Some(&pm) = pmons.get(idx)
        && pm < mons.len()
    {
        (mons[pm].2, mons[pm].3)
    } else if players == 1 {
        (mw, mh)
    } else if players == 2 && mons.len() >= 2 && !force_split {
        (mons[idx].2, mons[idx].3)
    } else if players == 2 && vertical_2p {
        (if idx == 0 { hw } else { mw - hw }, mh)
    } else if players == 2 {
        (mw, if idx == 0 { hh } else { mh - hh })
    } else if players == 3 && lmode == "3x1" {
        let tw = mw / 3;
        (if idx < 2 { tw } else { mw - tw * 2 }, mh)
    } else if players == 3 && lmode == "1x3" {
        let th = mh / 3;
        (mw, if idx < 2 { th } else { mh - th * 2 })
    } else if players == 3 && idx == 2 {
        (mw, hh)
    } else if players == 3 {
        (if idx == 0 { hw } else { mw - hw }, mh - hh)
    } else {
        (
            if idx.is_multiple_of(2) { hw } else { mw - hw },
            if idx < 2 { hh } else { mh - hh },
        )
    };

    if div > 0 && players > 1 && !(players == 2 && mons.len() >= 2 && !force_split) {
        ow = (ow - div).max(320);
        oh = (oh - div).max(240);
    }
    let (mut iw, mut ih, mut stretch) = (ow, oh, false);
    let wide = ow * 10 >= oh * 25;
    if cfg_bool(cfg, "stretch_wide", false) && wide {
        iw = (ow / 2).max(1);
        ih = oh;
        stretch = true;
    }
    if cfg_bool(cfg, "lowres_600p", false) && oh < 600 {
        ih = 600;
        iw = if cfg_bool(cfg, "stretch_wide", false) && wide {
            (600.0 * (ow as f64 / 2.0) / oh as f64).round() as i32
        } else {
            let raw = (600.0 * ow as f64 / oh as f64).round() as i32;
            if ow >= 1280 { ow.min(raw) } else { raw }
        };
        stretch = true;
    }
    if players > 1
        && cfg_bool(cfg, "force_16_9", false)
        && !(players == 2 && mons.len() >= 2 && !force_split)
    {
        iw = cfg_i64(cfg, "render_w", 1280) as i32;
        ih = cfg_i64(cfg, "render_h", 720) as i32;
        stretch = true;
    }
    (iw, ih, ow, oh, stretch)
}
