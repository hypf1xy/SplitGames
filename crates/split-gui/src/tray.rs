use crate::bridge::qobject;
use cxx_qt::CxxQtThread;
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{MenuItem, StandardItem};
use ksni::{Icon, ToolTip, Tray};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub struct SplitTray {
    qt_thread: CxxQtThread<qobject::SplitApp>,
    icon_cache: Vec<Icon>,
    is_tr: Arc<AtomicBool>,
}

impl SplitTray {
    pub fn new(qt_thread: CxxQtThread<qobject::SplitApp>, is_tr: Arc<AtomicBool>) -> Self {
        Self {
            qt_thread,
            icon_cache: build_tray_icons(),
            is_tr,
        }
    }
}

fn build_tray_icons() -> Vec<Icon> {
    // (size, pad, box_sz, radius, bar_px, diag_half_w)
    const SPECS: &[(usize, f32, f32, f32, usize, f32)] = &[
        (16, 1.0, 14.0, 3.0, 1, 0.65),
        (22, 1.0, 20.0, 5.0, 2, 0.90),
        (24, 2.0, 20.0, 5.0, 2, 0.90),
        (32, 2.0, 28.0, 7.0, 2, 1.05),
        (48, 3.0, 42.0, 10.0, 2, 1.30),
        (64, 4.0, 56.0, 14.0, 4, 2.00),
    ];
    SPECS
        .iter()
        .map(|&(sz, pad, box_sz, rad, bar, diag_hw)| {
            build_tray_icon_crisp(sz, pad, box_sz, rad, bar, diag_hw)
        })
        .collect()
}

fn build_tray_icon_crisp(
    sz: usize,
    pad: f32,
    box_sz: f32,
    rad: f32,
    bar: usize,
    diag_hw: f32,
) -> Icon {
    const SS: usize = 4;
    let mut data = Vec::with_capacity(sz * sz * 4);
    let b_start = if bar % 2 == 1 {
        sz / 2 - 1
    } else {
        sz / 2 - bar / 2
    };
    let b_end = b_start + bar;
    let sz_f = sz as f32;

    for y in 0..sz {
        for x in 0..sz {
            let on_h = y >= b_start && y < b_end;
            let on_v = y < b_end && x >= b_start && x < b_end;
            let (mut aa, mut ar, mut ag, mut ab) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let px = x as f32 + (sx as f32 + 0.5) / SS as f32;
                    let py = y as f32 + (sy as f32 + 0.5) / SS as f32;
                    if in_rounded_rect(px, py, pad, pad, box_sz, box_sz, rad) {
                        // Diagonal distance to line x + y = sz
                        let d_dist = (px + py - sz_f).abs() * std::f32::consts::FRAC_1_SQRT_2;
                        let on_d = d_dist <= diag_hw;
                        let (r, g, b) = if on_h || on_v || on_d {
                            (17.0_f32, 18.0_f32, 20.0_f32)
                        } else if px + py < sz_f {
                            (240.0_f32, 241.0_f32, 244.0_f32)
                        } else {
                            (235.0_f32, 195.0_f32, 166.0_f32)
                        };
                        aa += 1.0;
                        ar += r;
                        ag += g;
                        ab += b;
                    }
                }
            }
            if aa <= 0.0 {
                data.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let s = (SS * SS) as f32;
                data.extend_from_slice(&[
                    ((aa / s) * 255.0).round().clamp(0.0, 255.0) as u8,
                    (ar / aa).round().clamp(0.0, 255.0) as u8,
                    (ag / aa).round().clamp(0.0, 255.0) as u8,
                    (ab / aa).round().clamp(0.0, 255.0) as u8,
                ]);
            }
        }
    }

    Icon {
        width: sz as i32,
        height: sz as i32,
        data,
    }
}

fn in_rounded_rect(x: f32, y: f32, rx: f32, ry: f32, rw: f32, rh: f32, rad: f32) -> bool {
    if x < rx || y < ry || x > rx + rw || y > ry + rh {
        return false;
    }
    let cx = x.clamp(rx + rad, rx + rw - rad);
    let cy = y.clamp(ry + rad, ry + rh - rad);
    let (dx, dy) = (x - cx, y - cy);
    dx * dx + dy * dy <= rad * rad
}

impl Tray for SplitTray {
    fn id(&self) -> String {
        "io.splitgames.ui".to_string()
    }

    fn title(&self) -> String {
        "SplitGames".to_string()
    }

    fn icon_name(&self) -> String {
        "splitgames".to_string()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        self.icon_cache.clone()
    }

    fn tool_tip(&self) -> ToolTip {
        let tr = self.is_tr.load(Ordering::Relaxed);
        ToolTip {
            title: "SplitGames".to_string(),
            description: if tr {
                "Bölünmüş ekran oyun başlatıcı"
            } else {
                "Split-screen game launcher"
            }
            .to_string(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32, _xdg_token: Option<String>) {
        let _ = self.qt_thread.queue(|mut q| {
            q.as_mut().tray_toggle_requested();
        });
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let tr = self.is_tr.load(Ordering::Relaxed);
        vec![
            StandardItem {
                label: if tr { "Pencereyi Göster" } else { "Show Window" }.to_string(),
                activate: Box::new(|this: &mut Self, _xdg_token: Option<String>| {
                    let _ = this.qt_thread.queue(|mut q| {
                        q.as_mut().ipc_show_requested();
                    });
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: if tr {
                    "Ekranları Değiştir (swap)"
                } else {
                    "Swap Screens (swap)"
                }
                .to_string(),
                activate: Box::new(|this: &mut Self, _xdg_token: Option<String>| {
                    let _ = this.qt_thread.queue(|q| {
                        q.swap_live_screens();
                    });
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: if tr {
                    "Tümünü Durdur (split-stop)"
                } else {
                    "Stop All (split-stop)"
                }
                .to_string(),
                activate: Box::new(|this: &mut Self, _xdg_token: Option<String>| {
                    let _ = this.qt_thread.queue(|q| {
                        q.stop_all(false);
                    });
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: if tr { "Çıkış" } else { "Quit" }.to_string(),
                icon_name: "application-exit".to_string(),
                activate: Box::new(|this: &mut Self, _xdg_token: Option<String>| {
                    let _ = this.qt_thread.queue(|mut q| {
                        q.as_mut().force_quit_requested();
                    });
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn spawn_tray(
    qt_thread: CxxQtThread<qobject::SplitApp>,
    is_tr: Arc<AtomicBool>,
) -> Option<Handle<SplitTray>> {
    SplitTray::new(qt_thread, is_tr).spawn().ok()
}
