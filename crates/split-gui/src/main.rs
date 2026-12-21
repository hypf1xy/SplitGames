#![allow(clippy::too_many_arguments)]

pub mod bridge;
pub mod models;
mod gamepad;
mod ipc;
mod picker;
mod prefs;
mod runner;
mod tray;

use cxx_qt_lib::{QGuiApplication, QQmlApplicationEngine, QQuickStyle, QString, QUrl};
use split_core::config::load_all_games;
use split_core::paths::SplitPaths;
use std::env;

fn main() {
    let smoke = env::args().any(|a| a == "--smoke");
    if smoke {
        let count = SplitPaths::from_env()
            .ok()
            .and_then(|p| load_all_games(&p).ok())
            .map_or(0, |g| g.len());
        println!("split-gui OK ({count} games)");
        return;
    }

    if let Ok(paths) = SplitPaths::from_env()
        && ipc::try_notify_existing(&ipc::socket_path(&paths))
    {
        return;
    }

    let mut app = QGuiApplication::new();
    QGuiApplication::set_desktop_file_name(&QString::from("split-gui"));
    bridge::set_app_version(env!("CARGO_PKG_VERSION"));
    bridge::set_app_icon();

    if env::var_os("QT_QUICK_CONTROLS_STYLE").is_none() {
        QQuickStyle::set_style(&QString::from("Basic"));
    }

    let mut engine = QQmlApplicationEngine::new();
    if let Some(engine) = engine.as_mut() {
        engine.load(&QUrl::from("qrc:/qt/qml/io/splitgames/ui/qml/Main.qml"));
    }

    if let Some(app) = app.as_mut() {
        app.exec();
    }
}
