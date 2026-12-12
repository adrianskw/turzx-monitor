//! Clocks and formatting helpers.

use std::fmt::Write;
use std::sync::OnceLock;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use chrono::{Local, NaiveDateTime, TimeZone};

/// Unix time in seconds (Python time.time()).
pub fn now() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Seconds on a monotonic clock (Python time.monotonic()).
pub fn mono() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    // offset so values are positive and never start at 0 (0 means "never" in schedules)
    START.get_or_init(Instant::now).elapsed().as_secs_f64() + 1e6
}

/// Local wall-clock time now, without a zone (Python datetime.now()).
pub fn local_now() -> NaiveDateTime {
    Local::now().naive_local()
}

/// Unix time of a local wall-clock time (Python datetime.timestamp()).
pub fn local_ts(dt: &NaiveDateTime) -> f64 {
    let ts = |t: chrono::DateTime<Local>| {
        t.timestamp() as f64 + t.timestamp_subsec_micros() as f64 / 1e6
    };
    match Local.from_local_datetime(dt).earliest() {
        Some(t) => ts(t),
        // a time skipped by a DST change: Python reads it with the offset from before the
        // change, i.e. an hour after the same time an hour earlier
        None => match Local
            .from_local_datetime(&(*dt - chrono::TimeDelta::hours(1)))
            .earliest()
        {
            Some(t) => ts(t) + 3600.0,
            None => dt.and_utc().timestamp() as f64,
        },
    }
}

/// Local wall-clock time of a unix time (Python datetime.fromtimestamp()).
pub fn from_ts(ts: f64) -> NaiveDateTime {
    let secs = ts.floor();
    let nanos = (((ts - secs) * 1e9).clamp(0.0, 999_999_999.0)) as u32;
    Local
        .timestamp_opt(secs as i64, nanos)
        .single()
        .map(|t| t.naive_local())
        .unwrap_or_default()
}

/// strftime that never panics on a bad layout format (it renders "?" instead).
pub fn strftime(dt: &NaiveDateTime, fmt: &str) -> String {
    let mut s = String::new();
    if write!(s, "{}", dt.format(fmt)).is_err() {
        return "?".into();
    }
    s
}

/// True once the dashboard is shutting down, so a helper gives up instead of holding up the
/// exit (a usage fetch can take 45 s).
fn stopping() -> bool {
    !crate::app::RUNNING.load(std::sync::atomic::Ordering::Relaxed)
}

/// Run a command and return its stdout. The deadline covers both the child and its
/// stdout pipe, which a descendant may keep open after the child exits. Output is
/// bounded so a misbehaving command cannot grow the dashboard without limit. The command
/// runs in its own process group, so a timeout also ends the helpers it started (a CLI's
/// subprocesses would otherwise outlive it). Shutting down ends it the same way.
pub fn run(
    cmd: &str,
    args: &[&str],
    timeout: f64,
    env: Option<&[(String, String)]>,
    cwd: Option<&str>,
) -> Option<(String, i32)> {
    run_until(cmd, args, timeout, env, cwd, &stopping)
}

fn run_until(
    cmd: &str,
    args: &[&str],
    timeout: f64,
    env: Option<&[(String, String)]>,
    cwd: Option<&str>,
    stop: &dyn Fn() -> bool,
) -> Option<(String, i32)> {
    use std::io::Read;
    use std::os::fd::AsRawFd;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    const MAX_OUTPUT: usize = 4 * 1024 * 1024;
    if !timeout.is_finite() || timeout <= 0.0 {
        return None;
    }
    let mut c = Command::new(cmd);
    c.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0);
    if let Some(env) = env {
        c.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
    }
    if let Some(dir) = cwd {
        c.current_dir(dir);
    }
    let mut child = c.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let deadline = Instant::now() + std::time::Duration::from_secs_f64(timeout.min(86_400.0));
    let mut out = Vec::new();
    let mut eof = false;
    let mut status = None;
    let result = loop {
        if status.is_none() {
            match child.try_wait() {
                Ok(s) => status = s,
                Err(_) => break None,
            }
        }
        if eof && let Some(status) = status {
            break Some((
                String::from_utf8_lossy(&out).to_string(),
                status.code().unwrap_or(-1),
            ));
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stop() {
            break None;
        }
        if eof {
            std::thread::sleep(left.min(std::time::Duration::from_millis(50)));
            continue;
        }
        // Wake periodically to reap a child that exits while a descendant holds
        // the pipe open without writing anything.
        let mut pfd = libc::pollfd {
            fd: stdout.as_raw_fd(),
            events: libc::POLLIN | libc::POLLHUP,
            revents: 0,
        };
        let wait_ms = left.as_millis().clamp(1, 50) as i32;
        let ready = unsafe { libc::poll(&mut pfd, 1, wait_ms) };
        if ready < 0 {
            if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            break None;
        }
        if ready == 0 {
            continue;
        }
        if pfd.revents & libc::POLLNVAL != 0 {
            break None;
        }
        if pfd.revents & (libc::POLLIN | libc::POLLHUP) == 0 {
            break None;
        }
        let mut buf = [0u8; 8192];
        match stdout.read(&mut buf) {
            Ok(0) => eof = true,
            Ok(n) if out.len() + n <= MAX_OUTPUT => out.extend_from_slice(&buf[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Ok(_) | Err(_) => break None,
        }
    };
    if result.is_none() {
        terminate(&mut child);
    }
    result
}

/// Run a line-based server over stdio and return the first response selected by `parse`.
/// The same deadline covers writing the request and reading the response. Stdin stays
/// open until the exchange ends. On return, the group is stopped and the child is reaped.
/// Shutting down ends the exchange early.
pub fn run_session<T>(
    cmd: &str,
    args: &[&str],
    input: &str,
    timeout: f64,
    parse: impl FnMut(&str) -> Option<T>,
) -> Option<T> {
    run_session_until(cmd, args, input, timeout, parse, &stopping)
}

fn run_session_until<T>(
    cmd: &str,
    args: &[&str],
    input: &str,
    timeout: f64,
    parse: impl FnMut(&str) -> Option<T>,
    stop: &dyn Fn() -> bool,
) -> Option<T> {
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    if !timeout.is_finite() || timeout <= 0.0 {
        return None;
    }
    let mut child = Command::new(cmd)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let deadline = Instant::now() + std::time::Duration::from_secs_f64(timeout.min(86_400.0));
    let found = match (child.stdin.take(), child.stdout.take()) {
        (Some(stdin), Some(stdout)) => {
            exchange_lines(stdin, stdout, input.as_bytes(), deadline, parse, stop)
        }
        _ => None,
    };
    terminate(&mut child);
    found
}

fn exchange_lines<T>(
    mut stdin: std::process::ChildStdin,
    mut stdout: std::process::ChildStdout,
    mut input: &[u8],
    deadline: Instant,
    mut parse: impl FnMut(&str) -> Option<T>,
    stop: &dyn Fn() -> bool,
) -> Option<T> {
    use std::io::{ErrorKind, Read, Write};
    use std::os::fd::AsRawFd;

    const MAX_OUTPUT: usize = 4 * 1024 * 1024;
    let mut line = Vec::new();
    let mut bytes_left = MAX_OUTPUT;
    let mut buffer = [0; 8192];
    while bytes_left > 0 {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() || stop() {
            return None;
        }
        let mut fds = [
            libc::pollfd {
                fd: stdout.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: if input.is_empty() { -1 } else { stdin.as_raw_fd() },
                events: libc::POLLOUT,
                revents: 0,
            },
        ];
        // SAFETY: the array and its two pipe descriptors are valid for the duration of poll.
        // Wake every 50 ms to notice a shutdown; the deadline is checked at the top.
        let wait_ms = left.as_millis().clamp(1, 50) as i32;
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, wait_ms) };
        if ready < 0 && std::io::Error::last_os_error().kind() == ErrorKind::Interrupted {
            continue;
        }
        if ready < 0 {
            return None;
        }
        if ready == 0 {
            continue;
        }
        if fds[0].revents != 0 {
            let size = buffer.len().min(bytes_left);
            let n = match stdout.read(&mut buffer[..size]) {
                Ok(0) if !line.is_empty() => return parse(std::str::from_utf8(&line).ok()?),
                Ok(0) => return None,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return None,
            };
            bytes_left -= n;
            for part in buffer[..n].split_inclusive(|&b| b == b'\n') {
                line.extend_from_slice(part);
                if part.ends_with(b"\n") {
                    if let Ok(text) = std::str::from_utf8(&line)
                        && let Some(found) = parse(text)
                    {
                        return Some(found);
                    }
                    line.clear();
                }
            }
        }
        if fds[1].revents != 0 {
            // After POLLOUT, a write of at most PIPE_BUF fits without blocking. We are
            // the only writer to this freshly created pipe.
            match stdin.write(&input[..input.len().min(libc::PIPE_BUF)]) {
                Ok(n) if n > 0 => input = &input[n..],
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) if e.kind() == ErrorKind::BrokenPipe => input = &[],
                _ => return None,
            }
        }
    }
    None
}

fn terminate(child: &mut std::process::Child) {
    if let Ok(group) = libc::pid_t::try_from(child.id())
        && group > 0
    {
        // SAFETY: plain kill(2) on the group the child leads; no memory is involved.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// The path of an executable on $PATH, like shutil.which().
pub fn which(cmd: &str) -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let ok = |p: &std::path::Path| {
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    };
    if cmd.contains('/') {
        let p = std::path::PathBuf::from(cmd);
        return ok(&p).then_some(p);
    }
    std::env::split_paths(&std::env::var_os("PATH")?)
        .map(|d| d.join(cmd))
        .find(|p| ok(p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shutting_down_ends_a_running_helper_early() {
        // Regression: a restart waited out a 45 s usage fetch with the screen dark.
        let soon = |ms| {
            let at = Instant::now() + std::time::Duration::from_millis(ms);
            move || Instant::now() >= at
        };
        let started = Instant::now();
        assert_eq!(run_until("sleep", &["30"], 60.0, None, None, &soon(100)), None);
        let reply = run_session_until("sleep", &["30"], "request\n", 60.0, |_| Some(()), &soon(100));
        assert_eq!(reply, None);
        let took = started.elapsed();
        assert!(took < std::time::Duration::from_secs(5), "waited out the helpers: {took:?}");
    }

    #[test]
    fn a_session_reads_the_full_selected_reply_and_returns_before_server_exit() {
        // Skip a notification and return a reply longer than the pipe read buffer.
        let started = Instant::now();
        let script = r#"read a; read b; echo noise; printf '%s' "$a$b"; head -c 20000 /dev/zero; printf '\n'; sleep 30"#;
        let length = run_session("/bin/sh", &["-c", script], "x\ny\n", 5.0, |line| {
            line.starts_with("xy").then_some(line.len())
        });
        assert_eq!(length, Some(20_003));
        assert!(started.elapsed().as_secs_f64() < 4.0);
    }

    #[test]
    fn a_session_deadline_covers_an_idle_read_and_a_blocked_write() {
        for (phase, input) in [("read", String::new()), ("write", "x".repeat(1024 * 1024))] {
            let start = Instant::now();
            let result = run_session("/bin/sh", &["-c", "sleep 30"], &input, 0.1, |_| Some(()));
            assert_eq!(result, None, "{phase}");
            assert!(start.elapsed().as_secs_f64() < 1.0, "{phase}");
        }
    }

    #[test]
    fn session_output_limit_does_not_deliver_a_truncated_reply() {
        let command = "printf 'reply:'; head -c 4194304 /dev/zero; printf '\\n'";
        let response = run_session("/bin/sh", &["-c", command], "", 2.0, |line| {
            line.starts_with("reply:").then_some(())
        });
        assert_eq!(response, None);
    }

    #[test]
    fn command_output_and_exit_status() {
        assert_eq!(
            run("/bin/sh", &["-c", "printf ok"], 1.0, None, None),
            Some(("ok".into(), 0))
        );
    }

    #[test]
    fn inherited_stdout_cannot_outlive_deadline() {
        let start = Instant::now();
        let result = run("/bin/sh", &["-c", "sleep 1 & printf ok"], 0.15, None, None);
        assert_eq!(result, None);
        assert!(start.elapsed().as_secs_f64() < 0.8);
    }

    #[test]
    fn a_timeout_ends_the_command_s_helpers_too() {
        let dir = std::env::temp_dir().join(format!("turzx-run-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let pid_file = dir.join("pid");
        let script = format!("sleep 30 & echo $! > '{}'; wait", pid_file.display());
        assert_eq!(run("/bin/sh", &["-c", &script], 0.3, None, None), None);
        let pid = std::fs::read_to_string(&pid_file).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        // Gone, or a zombie until its new parent reaps it.
        let stat = format!("/proc/{}/stat", pid.trim());
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        loop {
            let state = std::fs::read_to_string(&stat).ok().and_then(|s| {
                s.rsplit(')').next().and_then(|rest| rest.trim_start().chars().next())
            });
            if matches!(state, None | Some('Z' | 'X')) {
                break;
            }
            assert!(Instant::now() < deadline, "helper still running: {state:?}");
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }

    #[test]
    fn command_output_is_bounded() {
        assert_eq!(
            run(
                "/bin/sh",
                &["-c", "head -c 5000000 /dev/zero"],
                5.0,
                None,
                None
            ),
            None
        );
    }

    #[test]
    fn strftime_returns_question_mark_on_invalid_specifier_without_panicking() {
        let dt = NaiveDateTime::parse_from_str("2026-12-06 09:05:00", "%Y-%m-%d %H:%M:%S").unwrap();
        assert_eq!(strftime(&dt, "%Y-%m-%d"), "2026-12-06");
        assert_eq!(strftime(&dt, "%Q"), "?");
        assert_eq!(strftime(&dt, "%"), "?");
    }

    #[test]
    fn from_ts_and_local_ts_handle_subseconds_and_nan_safely() {
        let dt = from_ts(1_700_000_000.999_999_99);
        assert!(dt.and_utc().timestamp() > 0);
        let rt = local_ts(&dt);
        assert!((rt - 1_700_000_000.0).abs() < 2.0);
        let _ = from_ts(f64::NAN);
    }

    #[test]
    fn which_checks_executable_bit_and_rejects_directories() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("turzx-which-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sub = dir.join("subdir");
        std::fs::create_dir_all(&sub).unwrap();
        let nonexec = dir.join("noexec");
        let exec = dir.join("runme");
        std::fs::write(&nonexec, "").unwrap();
        std::fs::write(&exec, "").unwrap();
        std::fs::set_permissions(&nonexec, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::set_permissions(&exec, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(which(sub.to_str().unwrap()), None);
        assert_eq!(which(nonexec.to_str().unwrap()), None);
        assert_eq!(which(exec.to_str().unwrap()), Some(exec));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn run_session_drains_buffered_stdout_reply_even_if_server_closes_stdin_early() {
        let big_in = "x".repeat(512 * 1024);
        let res = run_session(
            "/bin/sh",
            &["-c", "printf 'ok\\n'; exec 0<&-"],
            &big_in,
            2.0,
            |line| (line.trim() == "ok").then_some("ok".to_string()),
        );
        assert_eq!(res.as_deref(), Some("ok"));
    }
}
