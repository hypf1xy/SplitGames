use crate::bridge::qobject;
use cxx_qt::CxxQtThread;
use cxx_qt_lib::QString;
use std::io::ErrorKind;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;

pub fn spawn_picker(
    qt_thread: CxxQtThread<qobject::SplitApp>,
    token: String,
    mode: String,
    title: String,
    start_dir: String,
    filter: String,
) {
    thread::spawn(move || {
        let base_dir = if !start_dir.is_empty()
            && Path::new(&start_dir).is_absolute()
            && Path::new(&start_dir).is_dir()
        {
            start_dir
        } else {
            std::env::var("HOME")
                .ok()
                .filter(|h| Path::new(h).is_absolute() && Path::new(h).is_dir())
                .unwrap_or_else(|| "/".to_string())
        };

        // 1) Native KDE Plasma dialog (kdialog)
        if let Some(res) = run_kdialog(&mode, &title, &base_dir, &filter) {
            emit_result(&qt_thread, token, res);
            return;
        }
        // 2) Fallback GTK dialog (zenity)
        if let Some(res) = run_zenity(&mode, &title, &base_dir) {
            emit_result(&qt_thread, token, res);
            return;
        }
        // 3) Neither installed -> ask QML to open QtQuick.Dialogs fallback
        let _ = qt_thread.queue(move |mut q| {
            q.as_mut()
                .native_picker_fallback(QString::from(token.as_str()));
        });
    });
}

fn clean_host_cmd(program: &str) -> Command {
    let mut cmd = Command::new(program);
    if let Ok(orig) = std::env::var("SPLIT_ORIG_LD_LIBRARY_PATH") {
        if orig.is_empty() {
            cmd.env_remove("LD_LIBRARY_PATH");
        } else {
            cmd.env("LD_LIBRARY_PATH", orig);
        }
        for var in [
            "QT_PLUGIN_PATH",
            "QT_QPA_PLATFORM_PLUGIN_PATH",
            "QML_IMPORT_PATH",
            "QML2_IMPORT_PATH",
        ] {
            cmd.env_remove(var);
        }
    }
    cmd
}

fn run_kdialog(mode: &str, title: &str, base_dir: &str, filter: &str) -> Option<Option<String>> {
    let mut cmd = clean_host_cmd("kdialog");
    match mode {
        "dir" => {
            cmd.arg("--getexistingdirectory").arg(base_dir);
        }
        "save" => {
            cmd.arg("--getsavefilename").arg(base_dir);
            let f = filter.trim();
            if !f.is_empty() && !f.starts_with('-') {
                cmd.arg(f);
            }
        }
        _ => {
            cmd.arg("--getopenfilename").arg(base_dir);
            let f = filter.trim();
            if !f.is_empty() && !f.starts_with('-') {
                cmd.arg(f);
            }
        }
    }
    if !title.trim().is_empty() {
        cmd.arg("--title").arg(title.trim());
    }
    match cmd.stdout(Stdio::piped()).stderr(Stdio::null()).output() {
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(_) => Some(None),
        Ok(out) if out.status.success() => {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            Some((!s.is_empty()).then_some(s))
        }
        Ok(_) => Some(None), // User cancelled
    }
}

fn run_zenity(mode: &str, title: &str, base_dir: &str) -> Option<Option<String>> {
    let mut cmd = clean_host_cmd("zenity");
    cmd.arg("--file-selection");
    match mode {
        "dir" => {
            cmd.arg("--directory");
        }
        "save" => {
            cmd.arg("--save").arg("--confirm-overwrite");
        }
        _ => {}
    }
    let prefix = if base_dir.ends_with('/') {
        base_dir.to_string()
    } else {
        format!("{base_dir}/")
    };
    cmd.arg(format!("--filename={prefix}"));
    if !title.trim().is_empty() {
        cmd.arg(format!("--title={}", title.trim()));
    }
    match cmd.stdout(Stdio::piped()).stderr(Stdio::null()).output() {
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(_) => Some(None),
        Ok(out) if out.status.success() => {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            Some((!s.is_empty()).then_some(s))
        }
        Ok(_) => Some(None),
    }
}

fn emit_result(qt_thread: &CxxQtThread<qobject::SplitApp>, token: String, res: Option<String>) {
    if let Some(path) = res {
        let _ = qt_thread.queue(move |mut q| {
            q.as_mut()
                .native_picked(QString::from(token.as_str()), QString::from(path.as_str()));
        });
    }
}
