use crate::bridge::qobject;
use cxx_qt::CxxQtThread;
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{MenuItem, StandardItem};
use ksni::{Icon, ToolTip, Tray};

pub struct SplitTray {
    qt_thread: CxxQtThread<qobject::SplitApp>,
    icon_cache: Vec<Icon>,
}

impl SplitTray {
    pub fn new(qt_thread: CxxQtThread<qobject::SplitApp>) -> Self {
        Self {
            qt_thread,
            icon_cache: vec![build_tray_icon_32()],
        }
    }
}

/// `widgets.py::make_app_icon()` ikonu: 32x32 ARGB32 network byte order.
fn build_tray_icon_32() -> Icon {
    const S: i32 = 32;
    let mut data = Vec::with_capacity((S * S * 4) as usize);
    for y in 0..S {
        for x in 0..S {
            let in_bg = in_rounded_rect(x, y, 1, 1, 30, 30, 7);
            let in_left = in_rounded_rect(x, y, 5, 6, 10, 20, 2);
            let in_right = in_rounded_rect(x, y, 17, 6, 10, 20, 2);
            let px: [u8; 4] = if in_left {
                [0xff, 0x4f, 0x8c, 0xff]
            } else if in_right {
                [0xff, 0x22, 0xc5, 0x5e]
            } else if in_bg {
                [0xff, 0x14, 0x18, 0x21]
            } else {
                [0x00, 0x00, 0x00, 0x00]
            };
            data.extend_from_slice(&px);
        }
    }
    Icon {
        width: S,
        height: S,
        data,
    }
}

fn in_rounded_rect(x: i32, y: i32, rx: i32, ry: i32, rw: i32, rh: i32, rad: i32) -> bool {
    if x < rx || y < ry || x >= rx + rw || y >= ry + rh {
        return false;
    }
    let cx = if x < rx + rad {
        rx + rad
    } else if x >= rx + rw - rad {
        rx + rw - rad - 1
    } else {
        x
    };
    let cy = if y < ry + rad {
        ry + rad
    } else if y >= ry + rh - rad {
        ry + rh - rad - 1
    } else {
        y
    };
    let dx = x - cx;
    let dy = y - cy;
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
        ToolTip {
            title: "SplitGames".to_string(),
            description: "Split-screen launcher".to_string(),
            ..Default::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.qt_thread.queue(|mut q| {
            q.as_mut().tray_toggle_requested();
        });
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            StandardItem {
                label: "Show Window".to_string(),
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
                label: "Swap Screens (swap)".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.qt_thread.queue(|q| {
                        q.swap_live_screens();
                    });
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Stop All (split-stop)".to_string(),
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
                label: "Quit".to_string(),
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

pub fn spawn_tray(qt_thread: CxxQtThread<qobject::SplitApp>) -> Option<Handle<SplitTray>> {
    SplitTray::new(qt_thread).spawn().ok()
}
