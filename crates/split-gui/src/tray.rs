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
            icon_cache: vec![build_tray_icon_32()],
            is_tr,
        }
    }
}

fn build_tray_icon_32() -> Icon {
    const S: usize = 32;
    const SS: usize = 2;
    let mut data = Vec::with_capacity(S * S * 4);
    let inv = 1.0_f32 / (S as f32);

    for y in 0..S {
        for x in 0..S {
            let (mut aa, mut ar, mut ag, mut ab) = (0.0_f32, 0.0_f32, 0.0_f32, 0.0_f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let px = (x as f32 + (sx as f32 + 0.5) / SS as f32) * inv * 64.0;
                    let py = (y as f32 + (sy as f32 + 0.5) / SS as f32) * inv * 64.0;
                    if in_rounded_rect(px, py, 4.0, 4.0, 56.0, 56.0, 14.0) {
                        let on_h = (py - 32.0).abs() <= 1.6;
                        let on_v = py <= 32.0 && (px - 32.0).abs() <= 1.6;
                        let on_d = (px + py - 64.0).abs() <= 2.25;
                        let (r, g, b) = if on_h || on_v || on_d {
                            (17.0_f32, 18.0_f32, 20.0_f32)
                        } else if px + py < 64.0 {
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
        width: S as i32,
        height: S as i32,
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

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.qt_thread.queue(|mut q| {
            q.as_mut().tray_toggle_requested();
        });
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let tr = self.is_tr.load(Ordering::Relaxed);
        vec![
            StandardItem {
                label: if tr { "Pencereyi Göster" } else { "Show Window" }.to_string(),
                activate: Box::new(|this: &mut Self| {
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
                activate: Box::new(|this: &mut Self| {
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
                activate: Box::new(|this: &mut Self| {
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
                activate: Box::new(|this: &mut Self| {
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
