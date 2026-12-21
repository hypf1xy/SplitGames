use crate::bridge::qobject;
use cxx_qt::CxxQtThread;
use cxx_qt_lib::QString;
use split_core::status::clean_env;
use std::io::{BufRead, BufReader, Read};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::thread;

pub fn spawn_cli(
    qt_thread: CxxQtThread<qobject::SplitApp>,
    active_counter: Arc<AtomicI32>,
    label: String,
    cmd: Vec<String>,
    extra_env: Vec<(String, String)>,
    kind: String,
) {
    if cmd.is_empty() {
        return;
    }
    let count = active_counter.fetch_add(1, Ordering::AcqRel) + 1;
    let qt_start = qt_thread.clone();
    let start_label = format!("{label} running...");
    let _ = qt_start.queue(move |mut q| {
        q.as_mut().set_active_tasks(count);
        q.as_mut()
            .set_status_message(QString::from(start_label.as_str()));
    });

    struct ActiveGuard {
        counter: Arc<AtomicI32>,
        released: bool,
    }
    impl ActiveGuard {
        fn release(&mut self) -> i32 {
            self.released = true;
            self.counter.fetch_sub(1, Ordering::AcqRel) - 1
        }
    }
    impl Drop for ActiveGuard {
        fn drop(&mut self) {
            if !self.released {
                self.counter.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }

    thread::spawn(move || {
        let mut active_guard = ActiveGuard {
            counter: active_counter,
            released: false,
        };
        let mut command = Command::new(&cmd[0]);
        if cmd.len() > 1 {
            command.args(&cmd[1..]);
        }
        command
            .env_clear()
            .envs(clean_env())
            .envs(extra_env)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let code = match command.spawn() {
            Err(err) => {
                let msg = format!("[{label}] failed to start: {} ({err})", cmd[0]);
                let _ = qt_thread.queue(move |mut q| {
                    q.as_mut().append_gui_log_line(&QString::from(msg.as_str()));
                });
                -1
            }
            Ok(mut child) => {
                let h_out = child.stdout.take().map(|out| {
                    let qt = qt_thread.clone();
                    let lbl = label.clone();
                    thread::spawn(move || pipe_lines(out, lbl, qt))
                });
                let h_err = child.stderr.take().map(|err| {
                    let qt = qt_thread.clone();
                    let lbl = label.clone();
                    thread::spawn(move || pipe_lines(err, lbl, qt))
                });

                let exit_code = child
                    .wait()
                    .ok()
                    .and_then(|st| st.code())
                    .unwrap_or(-1);

                if let Some(h) = h_out {
                    let _ = h.join();
                }
                if let Some(h) = h_err {
                    let _ = h.join();
                }
                exit_code
            }
        };

        let left = active_guard.release();
        let fin_line = format!("[{label}] finished (code={code})");
        let st_msg = if code == 0 {
            format!("{label} done.")
        } else {
            format!("{label} failed (code={code}).")
        };
        let _ = qt_thread.queue(move |mut q| {
            q.as_mut().set_active_tasks(left.max(0));
            q.as_mut()
                .append_gui_log_line(&QString::from(fin_line.as_str()));
            q.as_mut().set_status_message(QString::from(st_msg.as_str()));
            q.as_mut().on_cli_done_refresh(kind.as_str(), code);
            q.as_mut()
                .cli_task_finished(QString::from(kind.as_str()), code);
        });
    });
}

fn pipe_lines<R: Read>(reader: R, label: String, qt_thread: CxxQtThread<qobject::SplitApp>) {
    const MAX_LINE_BYTES: usize = 64 * 1024;
    let mut br = BufReader::new(reader);
    let mut buf = Vec::with_capacity(512);
    loop {
        buf.clear();
        match br
            .by_ref()
            .take((MAX_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut buf)
        {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let truncated = buf.len() > MAX_LINE_BYTES && !buf.ends_with(b"\n");
                if truncated {
                    buf.truncate(MAX_LINE_BYTES);
                    while let Ok(avail) = br.fill_buf() {
                        if avail.is_empty() {
                            break;
                        }
                        if let Some(pos) = avail.iter().position(|&b| b == b'\n') {
                            br.consume(pos + 1);
                            break;
                        }
                        let len = avail.len();
                        br.consume(len);
                    }
                }
                let s = String::from_utf8_lossy(&buf);
                let trimmed = s.trim_end_matches(['\r', '\n']);
                if !trimmed.is_empty() {
                    let line = if truncated {
                        format!("[{label}] {trimmed} ... [truncated]")
                    } else {
                        format!("[{label}] {trimmed}")
                    };
                    let _ = qt_thread.queue(move |mut q| {
                        q.as_mut()
                            .append_gui_log_line(&QString::from(line.as_str()));
                    });
                }
            }
        }
    }
}
