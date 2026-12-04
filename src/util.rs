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

/// Run a command and return its stdout. The deadline covers both the child and its
/// stdout pipe, which a descendant may keep open after the child exits. Output is
/// bounded so a misbehaving command cannot grow the dashboard without limit. The command
/// runs in its own process group, so a timeout also ends the helpers it started (a CLI's
/// subprocesses would otherwise outlive it).
pub fn run(
    cmd: &str,
    args: &[&str],
    timeout: f64,
    env: Option<&[(String, String)]>,
    cwd: Option<&str>,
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
        if left.is_zero() {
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
        if let Ok(group) = libc::pid_t::try_from(child.id())
            && group > 0
        {
            // SAFETY: plain kill(2) on the group the child leads; no memory is involved.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    result
}

/// Runs a line-based server (JSON-RPC over stdio): writes `input`, keeps stdin open, and reads
/// stdout until a line satisfies `done`, which is returned. The process group is killed then,
/// or at `timeout`, or when the output passes 4 MiB; None if no line matched.
pub fn run_session(
    cmd: &str,
    args: &[&str],
    input: &str,
    timeout: f64,
    done: impl Fn(&str) -> bool,
) -> Option<String> {
    use std::io::{BufRead, BufReader, Read, Write};
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};
    const MAX_OUTPUT: u64 = 4 * 1024 * 1024;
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
    let group = libc::pid_t::try_from(child.id()).ok().filter(|g| *g > 0);
    let kill = |child: &mut std::process::Child| {
        if let Some(group) = group {
            // SAFETY: plain kill(2) on the group the child leads; no memory is involved.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        let _ = child.kill();
        let _ = child.wait();
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        kill(&mut child);
        return None;
    };
    if stdin.write_all(input.as_bytes()).and_then(|_| stdin.flush()).is_err() {
        kill(&mut child);
        return None;
    }
    // The reader thread ends when the pipe closes, which killing the group guarantees.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut lines = BufReader::new(stdout.take(MAX_OUTPUT));
        let mut line = String::new();
        loop {
            line.clear();
            match lines.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {
                    if tx.send(line.clone()).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let deadline = Instant::now() + std::time::Duration::from_secs_f64(timeout.min(86_400.0));
    let found = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(line) if done(&line) => break Some(line),
            Ok(_) => continue,
            Err(_) => break None, // timed out, or the server closed its output
        }
    };
    drop(stdin);
    kill(&mut child);
    found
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
    fn a_session_stops_at_the_answer_and_keeps_stdin_open_till_then() {
        // the server answers only after reading its input, then would idle for 30 s
        let started = Instant::now();
        let script = "read a; read b; echo \"noise\"; echo \"$a$b\"; sleep 30";
        let line = run_session("/bin/sh", &["-c", script], "x\ny\n", 5.0, |l| l.contains("xy"));
        assert_eq!(line.as_deref(), Some("xy\n"));
        assert!(started.elapsed().as_secs_f64() < 4.0);
        let none = run_session("/bin/sh", &["-c", "sleep 30"], "", 0.3, |_| true);
        assert!(none.is_none());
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
}
