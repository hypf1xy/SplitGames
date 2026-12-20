use crate::config::{GameConfig, LayoutMode, safe_i64};
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MonitorRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Default for MonitorRect {
    fn default() -> Self {
        Self {
            x: 0,
            y: 0,
            w: 1920,
            h: 1080,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotRect {
    pub slot: u8,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub iw: i32,
    pub ih: i32,
    pub stretch: bool,
}

/// `core.py::compute_layout` birebir Rust portu.
pub fn compute_layout(
    mons: &[MonitorRect],
    players: u8,
    vertical_2p: bool,
    force_split: bool,
    cfg: Option<&GameConfig>,
) -> Vec<SlotRect> {
    let fallback = [MonitorRect::default()];
    let mons = if mons.is_empty() { &fallback[..] } else { mons };
    let mon0 = mons[0];
    let (mx, my, mw, mh) = (mon0.x, mon0.y, mon0.w, mon0.h);
    let (hw, hh) = (mw / 2, mh / 2);

    let players_usize = usize::from(players);
    let lmode = cfg.and_then(|c| c.layout_mode).unwrap_or(LayoutMode::Auto);

    let pmons_valid: Option<Vec<usize>> = cfg
        .and_then(|c| c.player_monitors.as_ref())
        .filter(|list| list.len() >= players_usize && players_usize > 0)
        .and_then(|list| {
            list.iter()
                .take(players_usize)
                .map(|v| match v {
                    Value::Number(n) => n
                        .as_i64()
                        .filter(|&i| i >= 0 && (i as usize) < mons.len())
                        .map(|i| i as usize),
                    _ => None,
                })
                .collect()
        });

    let mut raw: Vec<(i32, i32, i32, i32)> = if let Some(indices) = pmons_valid {
        indices
            .into_iter()
            .map(|m| (mons[m].x, mons[m].y, mons[m].w, mons[m].h))
            .collect()
    } else if players == 2 && mons.len() >= 2 && !force_split {
        vec![
            (mons[0].x, mons[0].y, mons[0].w, mons[0].h),
            (mons[1].x, mons[1].y, mons[1].w, mons[1].h),
        ]
    } else if players == 1 {
        vec![(mx, my, mw, mh)]
    } else if players == 2 && vertical_2p {
        vec![(mx, my, hw, mh), (mx + hw, my, mw - hw, mh)]
    } else if players == 2 {
        vec![(mx, my, mw, hh), (mx, my + hh, mw, mh - hh)]
    } else if players == 3 && lmode == LayoutMode::ThreeByOne {
        let tw = mw / 3;
        vec![
            (mx, my, tw, mh),
            (mx + tw, my, tw, mh),
            (mx + tw * 2, my, mw - tw * 2, mh),
        ]
    } else if players == 3 && lmode == LayoutMode::OneByThree {
        let th = mh / 3;
        vec![
            (mx, my, mw, th),
            (mx, my + th, mw, th),
            (mx, my + th * 2, mw, mh - th * 2),
        ]
    } else if players == 3 {
        // core.py: P1 sol-alt, P2 sağ-alt, P3 üst tam genişlik
        vec![
            (mx, my + hh, hw, mh - hh),
            (mx + hw, my + hh, mw - hw, mh - hh),
            (mx, my, mw, hh),
        ]
    } else {
        vec![
            (mx, my, hw, hh),
            (mx + hw, my, mw - hw, hh),
            (mx, my + hh, hw, mh - hh),
            (mx + hw, my + hh, mw - hw, mh - hh),
        ]
    };

    let div_raw = cfg
        .and_then(|c| c.divider_px)
        .map(Value::from)
        .map_or(0, |v| safe_i64(&v, 0));
    let div = div_raw.clamp(0, 16) as i32;
    let two_mon_unsplit = players == 2 && mons.len() >= 2 && !force_split;

    if div > 0 && players > 1 && !two_mon_unsplit {
        raw = raw
            .into_iter()
            .map(|(x, y, ow, oh)| (x, y, (ow - div).max(1), (oh - div).max(1)))
            .collect();
    }

    let stretch_wide = cfg.and_then(|c| c.stretch_wide).unwrap_or(false);
    let lowres_600p = cfg.and_then(|c| c.lowres_600p).unwrap_or(false);
    let force_16_9 = cfg.and_then(|c| c.force_16_9).unwrap_or(false);
    let render_w = cfg.and_then(|c| c.render_w).unwrap_or(1280) as i32;
    let render_h = cfg.and_then(|c| c.render_h).unwrap_or(720) as i32;

    raw.into_iter()
        .enumerate()
        .map(|(idx, (x, y, ow, oh))| {
            let mut iw = ow;
            let mut ih = oh;
            let mut stretch = false;
            let wide = (i64::from(ow) * 10) >= (i64::from(oh) * 25);

            if stretch_wide && wide {
                iw = (ow / 2).max(1);
                ih = oh;
                stretch = true;
            }
            if lowres_600p && oh < 600 {
                ih = 600;
                if stretch_wide && wide {
                    iw = (600.0 * (f64::from(ow) / 2.0) / f64::from(oh)).round_ties_even() as i32;
                } else {
                    let scaled = (600.0 * f64::from(ow) / f64::from(oh)).round_ties_even() as i32;
                    iw = if ow >= 1280 { ow.min(scaled) } else { scaled };
                }
                stretch = true;
            }
            if players > 1 && force_16_9 && !two_mon_unsplit {
                iw = render_w;
                ih = render_h;
                stretch = true;
            }

            SlotRect {
                slot: (idx + 1) as u8,
                x,
                y,
                w: ow,
                h: oh,
                iw,
                ih,
                stretch,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bo2_horizontal_lowres_600p_matches_python() {
        let mons = [MonitorRect::default()];
        let cfg = GameConfig {
            lowres_600p: Some(true),
            stretch_wide: Some(false),
            force_16_9: Some(false),
            ..Default::default()
        };
        let out = compute_layout(&mons, 2, false, false, Some(&cfg));
        assert_eq!(out.len(), 2);
        assert_eq!((out[0].x, out[0].y, out[0].w, out[0].h, out[0].iw, out[0].ih, out[0].stretch),
                   (0, 0, 1920, 540, 1920, 600, true));
        assert_eq!((out[1].x, out[1].y, out[1].w, out[1].h), (0, 540, 1920, 540));
    }

    #[test]
    fn three_player_auto_3x1_1x3_match_core_py() {
        let mons = [MonitorRect::default()];
        let auto = compute_layout(&mons, 3, true, false, None);
        assert_eq!((auto[0].x, auto[0].y, auto[0].w, auto[0].h), (0, 540, 960, 540));
        assert_eq!((auto[1].x, auto[1].y, auto[1].w, auto[1].h), (960, 540, 960, 540));
        assert_eq!((auto[2].x, auto[2].y, auto[2].w, auto[2].h), (0, 0, 1920, 540));

        let c3x1 = GameConfig {
            layout_mode: Some(LayoutMode::ThreeByOne),
            ..Default::default()
        };
        let r3 = compute_layout(&mons, 3, true, false, Some(&c3x1));
        assert_eq!((r3[0].w, r3[1].w, r3[2].w), (640, 640, 640));

        let c1x3 = GameConfig {
            layout_mode: Some(LayoutMode::OneByThree),
            ..Default::default()
        };
        let r1 = compute_layout(&mons, 3, true, false, Some(&c1x3));
        assert_eq!((r1[0].h, r1[1].h, r1[2].h), (360, 360, 360));
    }

    #[test]
    fn divider_and_stretch_wide_and_force_16_9() {
        let mons = [MonitorRect { x: 0, y: 0, w: 2560, h: 1080 }];
        let cfg = GameConfig {
            divider_px: Some(25), // 16'ya clamp
            stretch_wide: Some(true),
            force_16_9: Some(false),
            ..Default::default()
        };
        let out = compute_layout(&mons, 2, false, false, Some(&cfg));
        assert_eq!((out[0].w, out[0].h), (2544, 524));
        assert_eq!((out[0].iw, out[0].ih, out[0].stretch), (1272, 524, true));

        let cfg169 = GameConfig {
            force_16_9: Some(true),
            render_w: Some(1280),
            render_h: Some(720),
            ..Default::default()
        };
        let out169 = compute_layout(&mons, 2, true, false, Some(&cfg169));
        assert_eq!((out169[0].iw, out169[0].ih, out169[0].stretch), (1280, 720, true));
    }

    #[test]
    fn two_monitors_and_force_split() {
        let mons = [
            MonitorRect { x: 0, y: 0, w: 1920, h: 1080 },
            MonitorRect { x: 1920, y: 0, w: 2560, h: 1440 },
        ];
        let dual = compute_layout(&mons, 2, true, false, None);
        assert_eq!((dual[0].w, dual[1].x, dual[1].w), (1920, 1920, 2560));

        let split = compute_layout(&mons, 2, true, true, None);
        assert_eq!((split[0].w, split[1].x, split[1].w), (960, 960, 960));
    }
}
