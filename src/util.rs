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
    let nanos = ((ts - secs) * 1e9) as u32;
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

/// Run a command and return its stdout, or None if it could not start or ran past
/// `timeout` (then it is killed). Stdin is closed.
pub fn run(
    cmd: &str,
    args: &[&str],
    timeout: f64,
    env: Option<&[(String, String)]>,
    cwd: Option<&str>,
) -> Option<(String, i32)> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut c = Command::new(cmd);
    c.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(env) = env {
        c.env_clear().envs(env.iter().map(|(k, v)| (k, v)));
    }
    if let Some(dir) = cwd {
        c.current_dir(dir);
    }
    let mut child = c.spawn().ok()?;
    let mut stdout = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = Vec::new();
        let _ = stdout.read_to_end(&mut s);
        s
    });
    let deadline = Instant::now() + std::time::Duration::from_secs_f64(timeout);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(10))
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    };
    let out = reader.join().ok()?;
    Some((
        String::from_utf8_lossy(&out).to_string(),
        status.code().unwrap_or(-1),
    ))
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
