//! `split-stream` and `split-remote`: Sunshine/Apollo apps.json upsert, capability probe,
//! and loopback token-auth X11 MJPEG preview (`subtle::ConstantTimeEq` + `ffmpeg x11grab`).

use crate::atomic::unix_timestamp;
use crate::register::shlex_quote;
use crate::sysutil::{home_dir, resolve_persistent_tool, run_with_timeout, valid_slug, which, write_atomic};
use nix::sys::signal::{SigHandler, Signal, signal};
use serde_json::{Map, Value};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;
use subtle::ConstantTimeEq;

static STOP_SERVER: AtomicBool = AtomicBool::new(false);

extern "C" fn on_sigterm(_: i32) {
    STOP_SERVER.store(true, Ordering::Relaxed);
}

fn sink_name_for(slug: &str, slot: u8) -> String {
    let cleaned: String = slug
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("split_{cleaned}_p{slot}")
}

fn check_gamescope_headless() -> bool {
    let gs = if Path::new("/usr/bin/gamescope").is_file() {
        Some(PathBuf::from("/usr/bin/gamescope"))
    } else {
        which("gamescope")
    };
    let Some(gs_b) = gs else { return false };
    run_with_timeout(Command::new(gs_b).arg("--help"), Duration::from_secs(2))
        .map(|o| {
            let mut s = String::from_utf8_lossy(&o.stdout).into_owned();
            s.push_str(&String::from_utf8_lossy(&o.stderr));
            s.contains("--backend")
        })
        .unwrap_or(false)
}

fn audio_bin_path() -> PathBuf {
    resolve_persistent_tool("split-audio")
}

fn make_sunshine_stream_app(
    slug: &str,
    slot: u8,
    sink_name: &str,
    width: u32,
    height: u32,
) -> Value {
    let run_bin = resolve_persistent_tool("split-run");
    let aud_bin = audio_bin_path();
    let run_q = shlex_quote(&run_bin.to_string_lossy());
    let aud_q = shlex_quote(&aud_bin.to_string_lossy());
    let slug_q = shlex_quote(slug);
    let env_pref = if sink_name.is_empty() {
        String::new()
    } else {
        let sq = shlex_quote(sink_name);
        format!("env PULSE_SINK={sq} PIPEWIRE_NODE={sq} ")
    };
    serde_json::json!({
        "name": format!("SplitGames {slug} P{slot}"),
        "detached": [format!("{env_pref}{run_q} {slug_q} --wait")],
        "prep-cmd": [{
            "do": format!("{aud_q} --create {slug_q} {slot} null"),
            "undo": format!("{aud_q} --cleanup {slug_q}"),
        }],
        "_hint_headless_gamescope": format!("gamescope --backend headless -W {width} -H {height} --"),
        "_hint_sunshine_conf": if sink_name.is_empty() { String::new() } else { format!("audio_sink = {sink_name}") },
    })
}

fn make_remote_app_entry(slug: &str, slot: u8, width: u32, height: u32) -> Value {
    let run_q = shlex_quote(&resolve_persistent_tool("split-run").to_string_lossy());
    let aud_q = shlex_quote(&resolve_persistent_tool("split-audio").to_string_lossy());
    let slug_q = shlex_quote(slug);
    let sink = sink_name_for(slug, slot);
    let sink_q = shlex_quote(&sink);
    serde_json::json!({
        "name": format!("SplitGames {slug} P{slot}"),
        "detached": [format!("env PULSE_SINK={sink_q} PIPEWIRE_NODE={sink_q} {run_q} {slug_q} --wait")],
        "prep-cmd": [{
            "do": format!("{aud_q} --create {slug_q} {slot} null"),
            "undo": format!("{aud_q} --cleanup {slug_q}"),
        }],
        "output": "",
        "_hint_headless": format!("gamescope --backend headless -W {width} -H {height} --"),
        "_hint_audio_sink": sink,
    })
}

pub fn install_sunshine_app(slug: &str, slot: u8, apps_path: &Path) -> Result<String, String> {
    if !valid_slug(slug) || !(1..=4).contains(&slot) {
        return Err("Invalid slug or slot".to_string());
    }
    if let Some(p) = apps_path.parent() {
        fs::create_dir_all(p).map_err(|e| e.to_string())?;
    }
    let mut data: Map<String, Value> = if apps_path.is_file() {
        let bak = PathBuf::from(format!("{}.bak.{}", apps_path.display(), unix_timestamp()));
        let _ = fs::copy(apps_path, bak);
        let raw = fs::read(apps_path).map_err(|e| e.to_string())?;
        match serde_json::from_slice::<Value>(&raw).map_err(|e| e.to_string())? {
            Value::Object(m) => m,
            _ => return Err("apps.json root must be a JSON object.".to_string()),
        }
    } else {
        let mut d = Map::new();
        d.insert("env".into(), Value::Object(Map::new()));
        d.insert("apps".into(), Value::Array(Vec::new()));
        d
    };

    if !data.contains_key("apps") {
        data.insert("apps".into(), Value::Array(Vec::new()));
    }
    let Some(apps) = data.get_mut("apps").and_then(Value::as_array_mut) else {
        return Err("apps.json 'apps' must be a list.".to_string());
    };
    let raw_entry = make_remote_app_entry(slug, slot, 1280, 720);
    let mut entry = Map::new();
    if let Value::Object(m) = raw_entry {
        for (k, v) in m {
            if !k.starts_with('_') {
                entry.insert(k, v);
            }
        }
    }
    let entry_name = entry
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let entry_val = Value::Object(entry);
    if let Some(pos) = apps.iter().position(|a| {
        a.as_object()
            .and_then(|o| o.get("name"))
            .and_then(Value::as_str)
            == Some(entry_name.as_str())
    }) {
        apps[pos] = entry_val;
    } else {
        apps.push(entry_val);
    }
    let mut txt = serde_json::to_string_pretty(&Value::Object(data)).map_err(|e| e.to_string())?;
    txt.push('\n');
    write_atomic(apps_path, txt.as_bytes(), 0o644).map_err(|e| e.to_string())?;
    Ok(entry_name)
}

fn is_loopback_bind(bind: &str) -> bool {
    matches!(bind, "127.0.0.1" | "::1" | "localhost")
}

fn generate_urlsafe_token() -> Result<String, String> {
    let mut buf = [0u8; 24];
    File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .map_err(|e| format!("CSPRNG error: {e}"))?;
    // RFC 4648 base64url without padding (24 bytes = 32 chars exact)
    const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(32);
    for &[b0, b1, b2] in buf.as_chunks::<3>().0 {
        let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(ALPHA[((n >> 18) & 0x3F) as usize] as char);
        out.push(ALPHA[((n >> 12) & 0x3F) as usize] as char);
        out.push(ALPHA[((n >> 6) & 0x3F) as usize] as char);
        out.push(ALPHA[(n & 0x3F) as usize] as char);
    }
    Ok(out)
}

fn extract_token_query(path: &str) -> &str {
    let Some((_, q)) = path.split_once('?') else {
        return "";
    };
    for pair in q.split('&') {
        if let Some(val) = pair.strip_prefix("token=") {
            return val;
        }
    }
    ""
}

fn token_matches_ct(got: &str, want: &str) -> bool {
    bool::from(got.as_bytes().ct_eq(want.as_bytes()))
}

fn handle_preview_client(mut stream: TcpStream, token: &str, fps: u32) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut req_buf = [0u8; 4096];
    let mut n = 0usize;
    while n < req_buf.len() {
        match stream.read(&mut req_buf[n..]) {
            Ok(0) => break,
            Ok(k) => {
                n += k;
                if req_buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            Err(_) => break,
        }
    }
    if n == 0 {
        return;
    }
    let req = String::from_utf8_lossy(&req_buf[..n]);
    let Some(first_line) = req.lines().next() else {
        return;
    };
    let mut parts = first_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let path = parts.next().unwrap_or("/");
    if method != "GET" {
        let _ = stream.write_all(
            b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        );
        return;
    }
    let got_tok = extract_token_query(path);
    if !token_matches_ct(got_tok, token) {
        let _ = stream
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        return;
    }
    if path.split('?').next() == Some("/stream") {
        let src_mode = std::env::var("SPLIT_REMOTE_SOURCE").unwrap_or_else(|_| "auto".to_string());
        let pw_target =
            std::env::var("SPLIT_REMOTE_TARGET").unwrap_or_else(|_| "gamescope".to_string());
        let child_res = spawn_preview_capture(&src_mode, &pw_target, fps);
        let Ok(mut child) = child_res else {
            let _ = stream.write_all(b"HTTP/1.1 500 Internal Server Error\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        };
        let hdr = b"HTTP/1.1 200 OK\r\nContent-Type: multipart/x-mixed-replace; boundary=ffmpeg\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
        if stream.write_all(hdr).is_ok()
            && let Some(mut stdout) = child.stdout.take()
        {
            let mut chunk = [0u8; 32_768];
            while !STOP_SERVER.load(Ordering::Relaxed) {
                match stdout.read(&mut chunk) {
                    Ok(0) => break,
                    Ok(k) => {
                        if stream.write_all(&chunk[..k]).is_err() {
                            break;
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        return;
    }
    let body = format!(
        "<!doctype html><html><body style='margin:0;background:#000'><img src='/stream?token={token}' style='width:100vw;height:100vh;object-fit:contain'></body></html>"
    );
    let resp = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(resp.as_bytes());
}

fn run_mjpeg(bind: &str, port: u16, fps: u32, allow_lan: bool) -> i32 {
    let src_mode = std::env::var("SPLIT_REMOTE_SOURCE").unwrap_or_else(|_| "auto".to_string());
    let pw_target =
        std::env::var("SPLIT_REMOTE_TARGET").unwrap_or_else(|_| "gamescope".to_string());
    let pw_ok = has_pipewire_capture();
    if src_mode.eq_ignore_ascii_case("pipewire") && !pw_ok {
        eprintln!(
            "ERROR: gst-launch-1.0 with pipewiresrc + multipartmux required for PipeWire capture."
        );
        return 1;
    }
    if !pw_ok && which("ffmpeg").is_none() {
        eprintln!("ERROR: ffmpeg (x11grab) or gst-launch-1.0+pipewiresrc required.");
        return 1;
    }
    if std::env::var("XDG_SESSION_TYPE")
        .unwrap_or_default()
        .eq_ignore_ascii_case("wayland")
    {
        if pw_ok && pipewire_target_present(&pw_target) {
            println!(
                "[split-remote] Using native PipeWire capture (target-object={pw_target}, vaapi={}).",
                has_vaapi_encoder()
            );
        } else {
            eprintln!(
                "[split-remote] WARN: Wayland session detected; falling back to x11grab unless PipeWire target '{pw_target}' is active."
            );
        }
    }
    if !is_loopback_bind(bind) && !allow_lan {
        eprintln!("ERROR: Refusing non-loopback bind without --allow-lan.");
        return 1;
    }
    let tok = match generate_urlsafe_token() {
        Ok(t) => t,
        Err(e) => {
            eprintln!("ERROR: {e}");
            return 1;
        }
    };
    let addr = if bind.contains(':') {
        format!("[{bind}]:{port}")
    } else {
        format!("{bind}:{port}")
    };
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("ERROR: Cannot bind {addr}: {e}");
            return 1;
        }
    };
    let _ = listener.set_nonblocking(true);
    STOP_SERVER.store(false, Ordering::Relaxed);
    unsafe {
        let _ = signal(Signal::SIGTERM, SigHandler::Handler(on_sigterm));
        let _ = signal(Signal::SIGINT, SigHandler::Handler(on_sigterm));
    }
    let fps_c = fps.clamp(1, 60);
    let url_host = if bind.contains(':') && !bind.starts_with('[') {
        format!("[{bind}]")
    } else {
        bind.to_owned()
    };
    println!("[split-remote] Preview URL: http://{url_host}:{port}/?token={tok}");
    let _ = io::stdout().flush();

    let tok_arc = Arc::new(tok);
    let active_clients = Arc::new(AtomicUsize::new(0));
    const MAX_PREVIEW_CLIENTS: usize = 16;
    while !STOP_SERVER.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                if active_clients.load(Ordering::Acquire) >= MAX_PREVIEW_CLIENTS {
                    drop(stream);
                    continue;
                }
                let _ = stream.set_nonblocking(false);
                let t = Arc::clone(&tok_arc);
                let cnt = Arc::clone(&active_clients);
                cnt.fetch_add(1, Ordering::AcqRel);
                thread::spawn(move || {
                    struct ClientGuard(Arc<AtomicUsize>);
                    impl Drop for ClientGuard {
                        fn drop(&mut self) {
                            self.0.fetch_sub(1, Ordering::AcqRel);
                        }
                    }
                    let _guard = ClientGuard(cnt);
                    handle_preview_client(stream, &t, fps_c);
                });
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(50));
            }
            Err(_) => break,
        }
    }
    0
}

pub fn stream_cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-stream --check | --prepare <slug> <slot> | --sunshine-app <slug> <slot> | --cleanup <slug>"
        );
        return 0;
    }
    match args[0].as_str() {
        "--check" => {
            let out = serde_json::json!({
                "sunshine": which("sunshine").is_some(),
                "apollo": which("apollo").is_some(),
                "pactl": which("pactl").is_some(),
                "ffmpeg": which("ffmpeg").is_some(),
                "pipewire_capture": has_pipewire_capture(),
                "vaapi_enc": has_vaapi_encoder(),
                "gamescope_headless": check_gamescope_headless(),
            });
            println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
            0
        }
        cmd @ ("--prepare" | "--sunshine-app") if args.len() >= 3 => {
            let slug = &args[1];
            let Ok(slot) = args[2].parse::<u8>() else {
                return 1;
            };
            if !valid_slug(slug) || !(1..=4).contains(&slot) {
                return 1;
            }
            let mut sink = sink_name_for(slug, slot);
            if cmd == "--prepare" {
                let ab = audio_bin_path();
                if ab.is_file()
                    && let Ok(out) = Command::new(ab)
                        .args(["--create", slug, &slot.to_string(), "null"])
                        .output()
                    && out.status.success()
                {
                    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                    if !s.is_empty() {
                        sink = s;
                    }
                }
            }
            let app = make_sunshine_stream_app(slug, slot, &sink, 1280, 720);
            println!("{}", serde_json::to_string_pretty(&app).unwrap_or_default());
            if !sink.is_empty() {
                eprintln!(
                    "[split-stream] NOTE: Set 'audio_sink = {sink}' in sunshine.conf to prevent host audio bleed."
                );
            }
            0
        }
        "--cleanup" if args.len() >= 2 => {
            if !valid_slug(&args[1]) {
                return 1;
            }
            let ab = audio_bin_path();
            if ab.is_file() {
                let _ = Command::new(ab).args(["--cleanup", &args[1]]).status();
            }
            0
        }
        _ => 1,
    }
}

pub fn remote_cli_main(args: &[String]) -> i32 {
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!(
            "Usage: split-remote --check | --export-sunshine <slug> <slot> | --install-sunshine <slug> <slot> [--apps-json path] | --mjpeg-preview [--bind 127.0.0.1] [--port 8765] [--fps 20] [--allow-lan] | --cleanup <slug>"
        );
        return 0;
    }
    match args[0].as_str() {
        "--check" => {
            let uinput_rw =
                nix::unistd::access(Path::new("/dev/uinput"), nix::unistd::AccessFlags::W_OK)
                    .is_ok();
            let out = serde_json::json!({
                "session_type": std::env::var("XDG_SESSION_TYPE").unwrap_or_else(|_| "unknown".into()),
                "sunshine": which("sunshine").is_some(),
                "apollo": which("apollo").is_some(),
                "pactl": which("pactl").is_some(),
                "ffmpeg": which("ffmpeg").is_some(),
                "gst_launch": which("gst-launch-1.0").is_some(),
                "uinput_rw": uinput_rw,
                "pipewire_capture": has_pipewire_capture(),
                "vaapi_enc": has_vaapi_encoder(),
                "gamescope_headless": check_gamescope_headless(),
                "vulkaninfo": which("vulkaninfo").is_some(),
            });
            println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
            0
        }
        cmd @ ("--export-sunshine" | "--install-sunshine")
            if args.len() >= 3 && valid_slug(&args[1]) =>
        {
            let Ok(raw_slot) = args[2].parse::<i64>() else {
                return 1;
            };
            let slot = raw_slot.clamp(1, 4) as u8;
            if cmd == "--export-sunshine" {
                let entry = make_remote_app_entry(&args[1], slot, 1280, 720);
                println!(
                    "{}",
                    serde_json::to_string_pretty(&entry).unwrap_or_default()
                );
                return 0;
            }
            let home = home_dir();
            let ap = args
                .iter()
                .position(|a| a == "--apps-json")
                .and_then(|i| args.get(i + 1))
                .map(|s| {
                    if let Some(rest) = s.strip_prefix("~/") {
                        home.join(rest)
                    } else {
                        PathBuf::from(s)
                    }
                })
                .unwrap_or_else(|| home.join(".config/sunshine/apps.json"));
            match install_sunshine_app(&args[1], slot, &ap) {
                Ok(name) => {
                    println!("[split-remote] Installed '{name}' into {}", ap.display());
                    0
                }
                Err(e) => {
                    eprintln!("ERROR: {e}");
                    1
                }
            }
        }
        "--mjpeg-preview" => {
            let bind = args
                .iter()
                .position(|a| a == "--bind")
                .and_then(|i| args.get(i + 1))
                .map(String::as_str)
                .unwrap_or("127.0.0.1");
            let port = args
                .iter()
                .position(|a| a == "--port")
                .and_then(|i| args.get(i + 1))
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(8765);
            let fps = args
                .iter()
                .position(|a| a == "--fps")
                .and_then(|i| args.get(i + 1))
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(20);
            let allow_lan = args.iter().any(|a| a == "--allow-lan");
            run_mjpeg(bind, port, fps, allow_lan)
        }
        "--cleanup" if args.len() >= 2 && valid_slug(&args[1]) => {
            let _ = Command::new(audio_bin_path())
                .args(["--cleanup", &args[1]])
                .status();
            0
        }
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_ct_eq_and_loopback_guard_and_apps_upsert() {
        assert!(is_loopback_bind("127.0.0.1"));
        assert!(is_loopback_bind("::1"));
        assert!(is_loopback_bind("localhost"));
        assert!(!is_loopback_bind("0.0.0.0"));
        assert!(!is_loopback_bind("192.168.1.5"));

        let tok = generate_urlsafe_token().expect("token");
        assert_eq!(tok.len(), 32);
        assert!(token_matches_ct(&tok, &tok));
        assert!(!token_matches_ct("wrong", &tok));
        assert_eq!(extract_token_query("/stream?foo=1&token=abc&bar=2"), "abc");

        let dir = tempfile::tempdir().expect("td");
        let ap = dir.path().join("apps.json");
        install_sunshine_app("dead-island-2", 1, &ap).expect("install 1");
        install_sunshine_app("dead-island-2", 1, &ap).expect("install 2");
        let d: Value = serde_json::from_slice(&fs::read(&ap).unwrap()).unwrap();
        assert_eq!(d["apps"].as_array().unwrap().len(), 1);
    }
}

fn valid_pw_target(target: &str) -> bool {
    !target.is_empty()
        && target.len() <= 128
        && target
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b':'))
}

fn gst_has_element(elem: &str) -> bool {
    if which("gst-inspect-1.0").is_none() {
        return false;
    }
    Command::new("gst-inspect-1.0")
        .arg(elem)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn has_pipewire_capture() -> bool {
    which("gst-launch-1.0").is_some()
        && gst_has_element("pipewiresrc")
        && gst_has_element("multipartmux")
        && gst_has_element("jpegenc")
}

fn has_vaapi_encoder() -> bool {
    Path::new("/dev/dri/renderD128").exists() && gst_has_element("vah264enc")
}

fn pipewire_target_present(target: &str) -> bool {
    if !valid_pw_target(target) || which("pw-cli").is_none() {
        return false;
    }
    Command::new("pw-cli")
        .args(["ls", "Node"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .is_some_and(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains(target))
}

const ALLOWED_PW_FORMATS: &[&str] = &["BGRx", "BGRA", "RGBx", "RGBA", "NV12", "I420"];

fn validate_pw_format(fmt: &str) -> Result<&'static str, String> {
    ALLOWED_PW_FORMATS
        .iter()
        .copied()
        .find(|allowed| allowed.eq_ignore_ascii_case(fmt.trim()))
        .ok_or_else(|| format!("Unsupported PipeWire pixel format: {fmt:?}"))
}

fn default_pw_format() -> &'static str {
    crate::pipewire_cfg::RECOMMENDED_CAPTURE_FORMAT
}

fn build_pipewire_mjpeg_args(target: &str, fps: u32) -> Result<Vec<String>, String> {
    let fmt = std::env::var("SPLIT_REMOTE_PW_FORMAT").ok();
    build_pipewire_mjpeg_args_with_format(
        target,
        fps,
        fmt.as_deref().unwrap_or(default_pw_format()),
    )
}

fn build_pipewire_mjpeg_args_with_format(
    target: &str,
    fps: u32,
    pixel_format: &str,
) -> Result<Vec<String>, String> {
    if !valid_pw_target(target) {
        return Err(format!("Invalid PipeWire target-object: {target:?}"));
    }
    let fmt = validate_pw_format(pixel_format)?;
    let fps_c = fps.clamp(1, 60);
    Ok(vec![
        "-q".into(),
        "pipewiresrc".into(),
        "do-timestamp=true".into(),
        format!("target-object={target}"),
        "!".into(),
        "queue".into(),
        "leaky=downstream".into(),
        "max-size-buffers=2".into(),
        "!".into(),
        format!("video/x-raw,format={fmt}"),
        "!".into(),
        "videoconvert".into(),
        "!".into(),
        "videorate".into(),
        "!".into(),
        format!("video/x-raw,framerate={fps_c}/1"),
        "!".into(),
        "jpegenc".into(),
        "quality=75".into(),
        "!".into(),
        "multipartmux".into(),
        "boundary=ffmpeg".into(),
        "!".into(),
        "fdsink".into(),
        "fd=1".into(),
    ])
}

#[allow(dead_code)]
fn build_pipewire_record_args(
    target: &str,
    out_path: &Path,
    use_vaapi: bool,
) -> Result<Vec<String>, String> {
    build_pipewire_record_args_with_format(target, out_path, use_vaapi, default_pw_format())
}

fn build_pipewire_record_args_with_format(
    target: &str,
    out_path: &Path,
    use_vaapi: bool,
    pixel_format: &str,
) -> Result<Vec<String>, String> {
    if !valid_pw_target(target) {
        return Err(format!("Invalid PipeWire target-object: {target:?}"));
    }
    let fmt = validate_pw_format(pixel_format)?;
    let enc = if use_vaapi { "vah264enc" } else { "x264enc" };
    let mut args = vec![
        "-e".into(),
        "pipewiresrc".into(),
        "do-timestamp=true".into(),
        format!("target-object={target}"),
        "!".into(),
        "queue".into(),
        "!".into(),
        format!("video/x-raw,format={fmt}"),
        "!".into(),
        "videoconvert".into(),
        "!".into(),
        enc.into(),
    ];
    if !use_vaapi {
        args.extend(["tune=zerolatency".into(), "speed-preset=veryfast".into()]);
    }
    args.extend([
        "!".into(),
        "h264parse".into(),
        "!".into(),
        "matroskamux".into(),
        "!".into(),
        "filesink".into(),
        format!("location={}", out_path.display()),
    ]);
    Ok(args)
}

fn spawn_preview_capture(
    src_mode: &str,
    pw_target: &str,
    fps: u32,
) -> std::io::Result<std::process::Child> {
    let mode_low = src_mode.to_ascii_lowercase();
    let use_pw = match mode_low.as_str() {
        "pipewire" => true,
        "x11" => false,
        _ => has_pipewire_capture() && pipewire_target_present(pw_target),
    };
    if use_pw {
        match build_pipewire_mjpeg_args(pw_target, fps) {
            Ok(args) => {
                return Command::new("gst-launch-1.0")
                    .args(args)
                    .stdout(Stdio::piped())
                    .stderr(Stdio::null())
                    .spawn();
            }
            Err(e) if mode_low == "pipewire" => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("pipewire capture requested but unavailable: {e}"),
                ));
            }
            Err(_) => {}
        }
    }
    let disp = x11_display()?;
    Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-f",
            "x11grab",
            "-framerate",
            &fps.to_string(),
            "-i",
            &disp,
            "-f",
            "mpjpeg",
            "-q:v",
            "6",
            "-",
        ])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
}

fn x11_display() -> std::io::Result<String> {
    match std::env::var("DISPLAY") {
        Ok(d) if !d.trim().is_empty() => Ok(d),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "x11grab requires DISPLAY (native Wayland sessions have no X11 root window; use PipeWire capture instead)",
        )),
    }
}

#[cfg(test)]
mod pipewire_tests {
    use super::*;

    #[test]
    fn x11_display_requires_display_env() {
        // SAFETY: test-only env manipulation, restored after the check.
        let prev = std::env::var("DISPLAY").ok();
        unsafe { std::env::remove_var("DISPLAY") };
        assert!(x11_display().is_err());
        unsafe { std::env::set_var("DISPLAY", ":0") };
        assert_eq!(x11_display().unwrap(), ":0");
        match prev {
            Some(v) => unsafe { std::env::set_var("DISPLAY", v) },
            None => unsafe { std::env::remove_var("DISPLAY") },
        }
    }

    #[test]
    fn pipewire_target_validation_blocks_pipeline_injection() {
        assert!(valid_pw_target("gamescope"));
        assert!(valid_pw_target("gamescope-0.1:out"));
        assert!(!valid_pw_target(""));
        assert!(!valid_pw_target("gamescope ! filesink location=/tmp/x"));
        assert!(!valid_pw_target("a;rm -rf /"));
    }

    #[test]
    fn builds_pipewire_mjpeg_and_vaapi_record_pipelines() {
        let mj = build_pipewire_mjpeg_args("gamescope", 30).unwrap();
        assert!(mj.contains(&"pipewiresrc".to_string()));
        assert!(mj.contains(&"target-object=gamescope".to_string()));
        assert!(mj.contains(&"boundary=ffmpeg".to_string()));

        assert!(mj.contains(&"video/x-raw,format=BGRx".to_string()));

        let va = build_pipewire_record_args("gamescope", Path::new("/tmp/out.mkv"), true).unwrap();
        assert!(va.contains(&"vah264enc".to_string()));
        assert!(va.contains(&"video/x-raw,format=BGRx".to_string()));
        let sw = build_pipewire_record_args("gamescope", Path::new("/tmp/out.mkv"), false).unwrap();
        assert!(sw.contains(&"x264enc".to_string()));
    }

    #[test]
    fn validates_pipewire_pixel_format_against_injection() {
        assert_eq!(validate_pw_format("bgrx").unwrap(), "BGRx");
        assert!(build_pipewire_mjpeg_args_with_format("gamescope", 30, "BGRx ! fakesink").is_err());
        assert!(
            build_pipewire_record_args_with_format(
                "gamescope",
                Path::new("/tmp/a.mkv"),
                true,
                "YUV!"
            )
            .is_err()
        );
    }

    #[test]
    fn install_sunshine_app_rejects_non_object_apps_json() {
        let dir = tempfile::tempdir().unwrap();
        let apps = dir.path().join("apps.json");
        fs::write(&apps, "[1, 2, 3]\n").unwrap();
        assert!(install_sunshine_app("demo", 1, &apps).is_err());
        assert_eq!(fs::read_to_string(&apps).unwrap(), "[1, 2, 3]\n");
    }
}
