//! 5-hour / 7-day usage limits for Claude, Codex and Antigravity (Gemini).

use std::any::Any;
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use chrono::{Datelike, NaiveDateTime, TimeDelta, Timelike};

use crate::img::Rgb;
use crate::theme::{self, D, bold, pct_text, px, pyround, regular, size_of};
use crate::util::{from_ts, local_ts, mono, now, run};
use crate::widget::{Opts, Widget, interval};

/// (name, label, command, brand color). Claude needs no command: Claude Code's status line
/// leaves its limits in a file (see `fetch_claude`).
const PROVIDERS: [(&str, &str, &str, Rgb); 3] = [
    ("claude", "Claude", "", [222, 115, 86]),
    ("codex", "Codex", "codex", [116, 170, 156]),
    ("agy", "Antigravity", "agy", [80, 140, 245]),
];
/// Dedicated Argon weekly bar/percentage tint: brighter sky-blue paired with Antigravity blue.
const ARGON_COLOR: Rgb = [135, 185, 255];
const WEEK: f64 = 7.0 * 86400.0;
const NO_WINDOW: &str = "unavailable"; // This provider has no quota for the span.
/// Saved resets beyond this many draw no extra ticks (the column has room for three).
const MAX_RESET_TICKS: u32 = 3;
const RESET_TICK_WIDTH: f64 = 3.0;
const RESET_TICK_STEP: f64 = RESET_TICK_WIDTH + 4.0;
const RESET_CAPTION_GAP: f64 = 8.0;
const RESET_TIMER_COLUMN_GAP: f64 = 10.0;
const RESET_BADGE_COLUMN_GAP: f64 = 8.0;
const DEFAULT_USAGE_INTERVAL: f64 = 60.0;
const RESET_INVENTORY_INTERVAL: f64 = 300.0;
/// A saved-reset reading outlives one failed poll and the slowest fetch that replaces it
/// (Codex's 45 s deadline), so the ticks don't blink while the next poll runs.
const RESET_INVENTORY_MAX_AGE: f64 = 2.0 * RESET_INVENTORY_INTERVAL + 60.0;

fn provider(p: &str) -> (&'static str, &'static str, &'static str, Rgb) {
    *PROVIDERS
        .iter()
        .find(|x| x.0 == p)
        .expect("validated provider")
}

/// A tool's brand color (its usage bars' color), for tinting its agent rows as the phone and
/// watch do.
pub(crate) fn brand_color(tool: &str) -> Option<Rgb> {
    PROVIDERS.iter().find(|x| x.0 == tool).map(|x| x.3)
}

fn window_secs(window: &str) -> f64 {
    if window == "5h" { 5.0 * 3600.0 } else { WEEK }
}

/// Round for display without promoting a nearly full quota to exhausted.
fn quota_percent(used: f64) -> i64 {
    let limit = if used < 100.0 { 99.0 } else { 1000.0 };
    pyround(used).clamp(0.0, limit) as i64
}

fn parse_duration_and_res(text: &str) -> Option<(f64, f64)> {
    let b = text.as_bytes();
    let (mut i, mut total, mut found) = (0, 0.0, false);
    let mut res: f64 = 86400.0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        if i > 0 && b[i - 1] == b'-' {
            return None;
        }
        let mut j = i;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        let unit = match b.get(j) {
            Some(b'd') => 86400.0,
            Some(b'h') => 3600.0,
            Some(b'm') if b.get(j + 1) != Some(&b's') => 60.0,
            Some(b's') => 1.0,
            _ => {
                i = j;
                continue;
            }
        };
        total += text[i..j].parse::<f64>().unwrap_or(0.0) * unit;
        if !total.is_finite() {
            return None;
        }
        res = res.min(unit);
        found = true;
        i = j + 1;
    }
    (found && total.is_finite()).then_some((total, res))
}

/// '4h36m' / '6d04h' / '12m' -> seconds.
pub fn parse_duration(text: &str) -> Option<f64> {
    parse_duration_and_res(text).map(|(secs, _)| secs)
}

/// Normalize the CLI's countdown to at most 5 chars, never seconds: 55m, 4h55m, 6d01h.
pub fn reset_text(reset: &str) -> String {
    let Some(secs) = parse_duration(reset) else {
        return String::new(); // e.g. "not started": the window hasn't begun, so no countdown
    };
    let secs = secs as i64;
    let (days, rem) = (secs / 86400, secs % 86400);
    let (hours, rem) = (rem / 3600, rem % 3600);
    let minutes = rem / 60;
    if days != 0 {
        format!("{days}d{hours:02}h")
    } else if hours >= 10 {
        format!("{hours}h") // "23h", not "23h00m": keeps the 5-char budget
    } else if hours != 0 {
        format!("{hours}h{minutes:02}m")
    } else {
        format!("{minutes}m")
    }
}

fn not_started(reset: &str) -> bool {
    parse_duration(reset).is_none() && reset.trim().to_lowercase().starts_with("not")
}

fn format_expiry_caption(r: f64) -> String {
    let r = r.max(0.0);
    if r <= 59.0 * 60.0 {
        format!("{}m", (r / 60.0).ceil().clamp(1.0, 59.0) as u64)
    } else if r <= 23.0 * 3600.0 {
        format!("{}h", (r / 3600.0).ceil().clamp(1.0, 23.0) as u64)
    } else {
        format!("{}d", (r / 86400.0).ceil().clamp(1.0, 99.0) as u64)
    }
}

/// The countdown to draw: an unused window hasn't started its clock, so it shows the
/// full span it will get (5h00m, 7d00h).
fn shown_reset(reset: &str, window: &str) -> String {
    if not_started(reset) {
        reset_text(window)
    } else {
        reset_text(reset)
    }
}

/// How far through the window we are (0-100), i.e. where even usage would be.
fn pace_pct(reset: &str, window: &str, age: f64) -> Option<f64> {
    let Some(remaining) = parse_duration(reset) else {
        return not_started(reset).then_some(0.0); // window not begun yet: pace is at 0 %
    };
    Some((100.0 * (1.0 - (remaining - age) / window_secs(window))).clamp(0.0, 100.0))
}

const DAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// "9-18" -> (9, 18); the end may pass midnight ("7-25" or "7-1" both mean 7am-1am).
fn hours_span(
    value: Option<&toml::Value>,
    default: &str,
    name: &str,
) -> Result<(i64, i64), String> {
    let text = match value {
        None => default.to_string(),
        Some(toml::Value::String(s)) => s.clone(),
        Some(v) => v.to_string(),
    };
    let err = || format!(r#"{name} must look like "9-18""#);
    let (a, b) = text.split_once('-').ok_or_else(err)?;
    let num = |s: &str| -> Result<i64, String> {
        let s = s.trim();
        if s.is_empty() || s.len() > 2 || !s.bytes().all(|c| c.is_ascii_digit()) {
            return Err(err());
        }
        s.parse().map_err(|_| err())
    };
    let (start, end) = (num(a)?, num(b)?);
    if start >= 24 || end > 36 || start == end || (end > 24 && (end <= start || end - start > 24)) {
        return Err(err());
    }
    Ok((start, if end > start { end } else { end + 24 }))
}

fn within(hour: f64, span: (i64, i64)) -> bool {
    let (start, end) = (span.0 as f64, span.1 as f64);
    (start <= hour && hour < end) || (start <= hour + 24.0 && hour + 24.0 < end)
}

/// Where the 7-day pace tick belongs if work follows a weekly routine: each hour of the
/// week gets a weight (work hours on workdays 1, other waking weekday hours
/// `evening_weight`, waking weekend hours `weekend_weight`, sleep 0), and the pace is the
/// share of the window's total weight already behind us.
struct WorkWeek {
    work: (i64, i64),
    sleep: (i64, i64),
    evening: f64,
    weekend: f64,
    workdays: Vec<u32>,
}

impl WorkWeek {
    fn new(o: &Opts) -> Result<WorkWeek, String> {
        let work = hours_span(o.get("work_hours"), "9-18", "work_hours")?;
        let sleep = hours_span(o.get("sleep_hours"), "1-7", "sleep_hours")?;
        let e = "evening_weight and weekend_weight must be numbers".to_string();
        let evening = o.try_num("evening_weight", 0.25).map_err(|_| e.clone())?;
        let weekend = o.try_num("weekend_weight", 0.15).map_err(|_| e)?;
        if !((0.0..=1.0).contains(&evening) && (0.0..=1.0).contains(&weekend)) {
            return Err("evening_weight and weekend_weight must be between 0 and 1".into());
        }
        let days = match o.get("workdays") {
            None => "mon-fri".to_string(),
            Some(toml::Value::String(s)) => s.to_lowercase(),
            Some(v) => v.to_string().to_lowercase(),
        };
        let (first, last) = days.split_once('-').unwrap_or((&days, ""));
        let pos = |d: &str| DAYS.iter().position(|x| *x == d);
        let (Some(i), Some(j)) = (
            pos(first),
            if last.is_empty() {
                pos(first)
            } else {
                pos(last)
            },
        ) else {
            return Err(r#"workdays must look like "mon-fri""#.into());
        };
        let end = if j >= i { j } else { j + 7 };
        let workdays = (i..=end).map(|d| (d % 7) as u32).collect();
        Ok(WorkWeek {
            work,
            sleep,
            evening,
            weekend,
            workdays,
        })
    }

    fn weight(&self, when: &NaiveDateTime) -> f64 {
        let hour = when.hour() as f64 + when.minute() as f64 / 60.0;
        if within(hour, self.sleep) {
            return 0.0;
        }
        // a day runs from waking to sleeping: 00:30 on Saturday is still Friday night
        let day = (*when - TimeDelta::hours(self.sleep.1 % 24))
            .weekday()
            .num_days_from_monday();
        if !self.workdays.contains(&day) {
            return self.weekend;
        }
        if within(hour, self.work) {
            1.0
        } else {
            self.evening
        }
    }

    /// Percent of the window's weight elapsed at `now` (unix), given seconds to its reset.
    fn pace(&self, now: f64, remaining: f64) -> f64 {
        if !now.is_finite() || !remaining.is_finite() {
            return 0.0;
        }
        if remaining <= 0.0 {
            return 100.0;
        }
        if remaining >= WEEK {
            return 0.0;
        }
        let end = now + remaining;
        if !end.is_finite() {
            return 0.0;
        }
        let start = end - WEEK;
        let (mut done, mut total) = (0.0, 0.0);
        let mut at = start;
        for _ in 0..172 {
            if at >= end {
                break;
            }
            // local-time hour chunks, weighted at their midpoints (DST-safe)
            let local = from_ts(at);
            let next_hour = local
                .date()
                .and_hms_opt(local.hour(), 0, 0)
                .map(|h| local_ts(&(h + TimeDelta::hours(1))))
                .unwrap_or(at + 3600.0);
            let mut nxt = end.min(next_hour);
            if nxt <= at {
                nxt = end.min(at + 3600.0);
            }
            if nxt <= at {
                break;
            }
            let w = self.weight(&from_ts((at + nxt) / 2.0)) * (nxt - at);
            total += w;
            done += w * ((now - at) / (nxt - at)).clamp(0.0, 1.0);
            at = nxt;
        }
        if total != 0.0 {
            100.0 * done / total
        } else {
            100.0 * (1.0 - remaining / WEEK)
        }
    }
}

#[derive(Clone)]
enum Value {
    Text(String),
    Usage(i64, i64, String, String),
}

struct ResetGrant {
    count: u32,
    expires_at: Option<f64>,
}

struct ResetInventory {
    grants: Vec<ResetGrant>,
    observed_at: f64,
}

impl ResetInventory {
    /// `{"observed_at": t, "grants": [{"count": n, "expires_at": t|null}]}`
    fn parse(data: &serde_json::Value) -> Option<Self> {
        let grants = data
            .get("grants")?
            .as_array()?
            .iter()
            .map(|g| {
                let count = u32::try_from(g.get("count")?.as_u64()?).ok()?;
                let value = g.get("expires_at")?;
                let expires_at = if value.is_null() {
                    None
                } else {
                    Some(value.as_f64()?)
                };
                Some(ResetGrant { count, expires_at })
            })
            .collect::<Option<Vec<_>>>()?;
        Some(Self {
            grants,
            observed_at: data.get("observed_at")?.as_f64()?,
        })
    }

    fn status(&self, at: f64) -> Option<(u32, Option<f64>)> {
        if recent_reset_reading(at, self.observed_at) {
            self.active_grants(at)
        } else {
            None
        }
    }

    fn active_grants(&self, at: f64) -> Option<(u32, Option<f64>)> {
        let (mut count, mut expiry): (u32, Option<f64>) = (0, None);
        for g in &self.grants {
            if g.count > 1000 || g.expires_at.is_some_and(|t| !t.is_finite()) {
                return None;
            }
            if g.expires_at.is_none_or(|t| t > at) {
                count = count.checked_add(g.count)?;
                if g.count > 0
                    && let Some(end) = g.expires_at
                {
                    expiry = Some(expiry.map_or(end, |old| old.min(end)));
                }
            }
        }
        (count <= 1000).then_some((count, expiry))
    }
}

fn recent_reset_reading(at: f64, observed_at: f64) -> bool {
    (-5.0..=RESET_INVENTORY_MAX_AGE).contains(&(at - observed_at))
}

struct State {
    agy_argon: Option<(i64, String)>,
    data: HashMap<String, Value>,
    reset_credits: Option<u32>,
    reset_inventory: HashMap<String, ResetInventory>,
    reset_tried: HashMap<String, f64>,
    fetched: HashMap<String, f64>,
    updated_at: HashMap<String, f64>,
    errors: HashSet<String>,
    preview_now: Option<f64>,
    preview_elapsed: Option<f64>,
}

pub struct AiUsage {
    opts: Opts,
    interval: f64,
    providers: Vec<String>,
    workweek: Option<WorkWeek>,
    session_pct: f64,
    state: Mutex<State>,
}

fn json_err(_: serde_json::Error) -> String {
    "JSONDecodeError".into()
}

fn key<'a>(v: &'a serde_json::Value, k: &str) -> Result<&'a serde_json::Value, String> {
    v.get(k).ok_or_else(|| "KeyError".to_string())
}

fn run_cli(
    cmd: &str,
    args: &[&str],
    env: Option<&[(String, String)]>,
    cwd: Option<&str>,
) -> Result<String, String> {
    if crate::util::which(cmd).is_none() {
        return Err("FileNotFoundError".into());
    }
    run(cmd, args, 45.0, env, cwd)
        .map(|(out, _)| out)
        .ok_or_else(|| "TimeoutExpired".to_string())
}

/// What one Codex reading holds: the two windows, the saved-reset count, and (when asked for)
/// each saved reset's expiry.
struct CodexReading {
    usage: Value,
    credits: Option<u32>,
    inventory: Option<ResetInventory>,
}

/// The clocks at the point a provider's reset timestamps become relative durations.
#[derive(Clone, Copy)]
struct ReadingTime {
    wall: f64,
    monotonic: f64,
}

struct Reading<T> {
    value: T,
    at: ReadingTime,
}

type FetchResult<T> = Result<Reading<T>, String>;
type AntigravityUsage = (Value, Option<(i64, String)>);

fn read_at_current_time<T>(parse: impl FnOnce(f64) -> Result<T, String>) -> FetchResult<T> {
    let at = ReadingTime {
        wall: now(),
        monotonic: mono(),
    };
    let value = parse(at.wall)?;
    Ok(Reading { value, at })
}

/// Codex's own app server (`codex app-server`, JSON-RPC over stdio) reports the account's
/// limits and saved resets with the CLI's login; nothing here sees the login itself.
/// `details` asks for each saved reset's expiry too, a separate backend lookup, so it's only
/// asked for every few minutes.
fn fetch_codex(cmd: &str, details: bool) -> FetchResult<CodexReading> {
    let request = |id: u32, method: &str, params: serde_json::Value| {
        serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params})
            .to_string()
    };
    let input = [
        request(
            1,
            "initialize",
            serde_json::json!({
                "clientInfo": {"name": "turzx", "title": null, "version": env!("CARGO_PKG_VERSION")},
                "capabilities": {"experimentalApi": false, "requestAttestation": false},
            }),
        ),
        serde_json::json!({"jsonrpc": "2.0", "method": "initialized"}).to_string(),
        request(
            2,
            "account/rateLimits/read",
            serde_json::json!({"excludeResetCreditDetails": !details}),
        ),
    ]
    .join("\n")
        + "\n";
    if crate::util::which(cmd).is_none() {
        return Err("FileNotFoundError".into());
    }
    let reply = crate::util::run_session(cmd, &["app-server"], &input, 45.0, |line| {
        let reply: serde_json::Value = serde_json::from_str(line).ok()?;
        (reply.get("id").and_then(|id| id.as_u64()) == Some(2)).then_some(reply)
    })
    .ok_or_else(|| "TimeoutExpired".to_string())?;
    if reply.get("error").is_some() {
        return Err("RpcError".into());
    }
    let result = key(&reply, "result")?;
    read_at_current_time(|at| parse_codex_limits(result, at, details))
}

fn parse_codex_limits(
    result: &serde_json::Value,
    at: f64,
    details: bool,
) -> Result<CodexReading, String> {
    let limits = key(result, "rateLimits")?;
    let window = |name: &str, span: f64| -> Result<(i64, String), String> {
        let w = match limits.get(name) {
            None | Some(serde_json::Value::Null) => return Ok((0, NO_WINDOW.into())),
            Some(w) => w,
        };
        let used = key(w, "usedPercent")?.as_f64().ok_or("TypeError")?;
        if !used.is_finite() {
            return Err("ValueError".into());
        }
        let used = quota_percent(used);
        let reset = match w.get("resetsAt").and_then(|r| r.as_f64()) {
            Some(end) if end.is_finite() => {
                let left = end - at;
                // an untouched window's reset just trails the clock
                if used == 0 && left >= span - 120.0 {
                    "not started".to_string()
                } else {
                    format!("{}s", (left as i64).max(0))
                }
            }
            _ => "not started".to_string(),
        };
        Ok((used, reset))
    };
    let (five, r5) = window("primary", 5.0 * 3600.0)?;
    let (seven, r7) = window("secondary", WEEK)?;
    let resets = result.get("rateLimitResetCredits").filter(|c| !c.is_null());
    let credits = resets
        .and_then(|c| c.get("availableCount")?.as_u64())
        .and_then(|n| u32::try_from(n).ok());
    // details: one grant per available credit with its expiry; null rows mean the count alone
    let inventory = resets
        .filter(|_| details)
        .and_then(|c| c.get("credits")?.as_array())
        .map(|rows| ResetInventory {
            grants: rows
                .iter()
                .filter(|r| r.get("status").and_then(|s| s.as_str()) == Some("available"))
                .map(|r| ResetGrant {
                    count: 1,
                    expires_at: r.get("expiresAt").and_then(|t| t.as_f64()),
                })
                .collect(),
            observed_at: at,
        });
    Ok(CodexReading {
        usage: Value::Usage(five, seven, r5, r7),
        credits,
        inventory,
    })
}

/// Where Claude Code's status line (`scripts/claude_statusline.py`) leaves the 5h and 7d
/// limits it is given.
fn claude_limits_path() -> Option<std::path::PathBuf> {
    let cache = std::env::var_os("XDG_CACHE_HOME")
        .filter(|d| !d.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(|| Some(std::path::PathBuf::from(std::env::var_os("HOME")?).join(".cache")))?;
    Some(cache.join("turzx/claude-limits.json"))
}

/// Claude's 5h and 7d limits as Claude Code last saw them. They change only through use, so an
/// old reading stays right until a window resets (then it reads unused), except for use on
/// claude.ai, which shows up at Claude Code's next reply.
fn fetch_claude() -> FetchResult<Value> {
    let path = claude_limits_path().ok_or("KeyError")?;
    let text = std::fs::read_to_string(path).map_err(|_| "no Claude Code reading".to_string())?;
    let data: serde_json::Value = serde_json::from_str(&text).map_err(json_err)?;
    read_at_current_time(|at| parse_claude_limits(&data, at))
}

/// Claude's saved resets from `scripts/claude_resets.py`, which asks claude.ai with the
/// browser's login (Claude Code's status line doesn't carry them). Only counts and expiry
/// times come back; the cookies stay in the helper.
fn fetch_claude_resets() -> Option<ResetInventory> {
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/scripts/claude_resets.py");
    let (out, status) = run("/usr/bin/python3", &[script], 20.0, None, None)?;
    if status != 0 {
        return None;
    }
    let inventory = ResetInventory::parse(&serde_json::from_str(&out).ok()?)?;
    inventory.status(now())?;
    Some(inventory)
}

fn parse_claude_limits(data: &serde_json::Value, at: f64) -> Result<Value, String> {
    let window = |name: &str| -> Result<(i64, String), String> {
        let w = match data.get(name) {
            // Claude Code sends no window until the first message after a reset starts one
            None | Some(serde_json::Value::Null) => return Ok((0, "not started".into())),
            Some(w) => w,
        };
        let used = key(w, "used_percentage")?.as_f64().ok_or("TypeError")?;
        let end = key(w, "resets_at")?.as_f64().ok_or("TypeError")?;
        if !used.is_finite() || !end.is_finite() || end <= 0.0 {
            return Err("ValueError".into());
        }
        if end <= at {
            if name == "seven_day" {
                // The weekly window runs on a fixed weekly schedule (it ended Tue 18:00 and
                // the next one ended Tue 18:00 a week later, though first used hours after):
                // count down to the next boundary instead of freezing at the full week.
                let next = end + WEEK * ((at - end) / WEEK).floor() + WEEK;
                return Ok((0, format!("{}s", (next - at).clamp(0.0, WEEK) as i64)));
            }
            return Ok((0, "not started".into())); // the 5h window starts with the next reply
        }
        Ok((
            quota_percent(used),
            format!("{}s", (end - at) as i64),
        ))
    };
    if data.get("five_hour").is_none_or(|w| w.is_null())
        && data.get("seven_day").is_none_or(|w| w.is_null())
    {
        return Err("ValueError".into());
    }
    let (five, r5) = window("five_hour")?;
    let (seven, r7) = window("seven_day")?;
    Ok(Value::Usage(five, seven, r5, r7))
}

/// Fetch Gemini and Argon quota pools together; third-party model quotas are excluded.
/// Returns `(primary_usage, argon_7d)` where `argon_7d` is `Some((pct, reset))` when both
/// the shared Gemini pool and a weekly Argon pool are reported.
fn fetch_agy(cmd: &str) -> FetchResult<AntigravityUsage> {
    // A lapsed login makes agy open a Google sign-in tab even in print mode; with no
    // display and BROWSER failing, it just errors and the card shows it as stale.
    let mut env: Vec<(String, String)> = std::env::vars()
        .filter(|(k, _)| k != "DISPLAY" && k != "WAYLAND_DISPLAY" && k != "BROWSER")
        .collect();
    env.push(("BROWSER".into(), "false".into()));
    let tmp = std::env::temp_dir();
    let out = run_cli(
        cmd,
        &[
            "-p",
            "/usage",
            "--output-format",
            "json",
            "--log-file",
            "/dev/null",
        ],
        Some(&env),
        tmp.to_str(),
    )?;
    let v: serde_json::Value = serde_json::from_str(&out).map_err(json_err)?;
    read_at_current_time(|at| parse_agy_pools(&v, at))
}

fn parse_agy_pools(v: &serde_json::Value, at: f64) -> Result<AntigravityUsage, String> {
    let groups = key(key(key(v, "command")?, "data")?, "groups")?
        .as_array()
        .ok_or("TypeError")?;
    let gemini = groups
        .iter()
        .find(|g| {
            let name = g.get("name").and_then(|v| v.as_str()).unwrap_or("");
            name.starts_with("Gemini") && !name.contains("Argon")
        })
        .and_then(|g| parse_agy_group(g, at).ok());
    let argon = groups
        .iter()
        .find(|g| {
            let name = g.get("name").and_then(|v| v.as_str()).unwrap_or("");
            name.starts_with("Gemini") && name.contains("Argon")
        })
        .and_then(|g| parse_agy_group(g, at).ok());

    match (gemini, argon) {
        (Some(gemini_usage), Some(Value::Usage(_, argon_seven, _, argon_r7))) => {
            let argon_7d = (argon_r7 != NO_WINDOW).then_some((argon_seven, argon_r7));
            Ok((gemini_usage, argon_7d))
        }
        (Some(gemini_usage), _) => Ok((gemini_usage, None)),
        (None, Some(argon_usage)) => Ok((argon_usage, None)),
        (None, None) => Err("ValueError".into()),
    }
}

fn parse_agy_group(group: &serde_json::Value, at: f64) -> Result<Value, String> {
    let mut found: HashMap<&str, (i64, String)> = HashMap::new();
    for b in key(group, "buckets")?.as_array().ok_or("TypeError")? {
        let win = match b.get("window").and_then(|w| w.as_str()) {
            Some("5h") => "5h",
            Some("weekly") => "7d",
            _ => continue,
        };
        let frac = key(b, "remaining_fraction")?;
        let left = match frac {
            serde_json::Value::Number(n) => n.as_f64().unwrap_or(0.0),
            serde_json::Value::String(s) => s.trim().parse().map_err(|_| "ValueError")?,
            _ => return Err("TypeError".into()),
        };
        if !left.is_finite() {
            return Err("ValueError".into());
        }
        let left = left.clamp(0.0, 1.0);
        let reset = if left >= 1.0 {
            "not started".to_string() // an untouched window's reset just trails the clock
        } else {
            let reset_time = key(b, "reset_time")?.as_str().ok_or("AttributeError")?;
            let ends = chrono::DateTime::parse_from_rfc3339(reset_time).map_err(|_| "ValueError")?;
            let ends = ends.timestamp() as f64 + ends.timestamp_subsec_micros() as f64 / 1e6;
            format!("{}s", ((ends - at) as i64).max(0))
        };
        found.insert(win, (quota_percent(100.0 * (1.0 - left)), reset));
    }
    // A missing bucket is different from an unused bucket whose timer has not started.
    if found.is_empty() {
        return Err("ValueError".into());
    }
    let (five, r5) = found.get("5h").cloned().unwrap_or((0, NO_WINDOW.into()));
    let (seven, r7) = found.get("7d").cloned().unwrap_or((0, NO_WINDOW.into()));
    Ok(Value::Usage(five, seven, r5, r7))
}

impl AiUsage {
    pub(crate) fn provider_names() -> impl Iterator<Item = &'static str> {
        PROVIDERS.iter().map(|entry| entry.0)
    }

    pub(crate) fn providers(&self) -> &[String] {
        &self.providers
    }

    pub(crate) fn phone_usage(&self) -> Vec<serde_json::Value> {
        use serde_json::json;

        let s = self.state.lock().unwrap();
        self.providers
            .iter()
            .map(|p| {
                let updated = s.updated_at.get(p).copied();
                let window = |pct: i64, reset: &str, label: &str| {
                    if reset == NO_WINDOW {
                        return serde_json::Value::Null;
                    }
                    // Use the last whole second below the truncated countdown's upper bound.
                    let reset_at = updated
                        .zip(parse_duration_and_res(reset))
                        .map(|(base, (seconds, resolution))| {
                            base.ceil() + seconds + resolution - 1.0
                        });
                    json!({
                        "used_percent": pct.clamp(0, 100),
                        "reset_at": reset_at,
                        "unstarted": not_started(reset),
                        "pace_percent": self.pace(&s, p, reset, label).map(f64::round),
                    })
                };
                let (short, weekly) = match s.data.get(p) {
                    Some(Value::Usage(five, seven, r5, r7)) => {
                        (window(*five, r5, "5h"), window(*seven, r7, "7d"))
                    }
                    _ => (serde_json::Value::Null, serde_json::Value::Null),
                };
                let argon = if p == "agy" {
                    s.agy_argon
                        .as_ref()
                        .map(|(pct, reset)| window(*pct, reset, "7d"))
                } else {
                    None
                };
                let resets = self.resets(&s, p).map(|(count, expires)| {
                    json!({
                        "available": count,
                        "next_expiry_at": expires,
                    })
                });
                json!({
                    "id": p,
                    "observed_at": updated,
                    "stale": updated.is_none() || self.freshness_text(&s, p).is_some(),
                    "short": short,
                    "weekly": weekly,
                    "argon": argon,
                    "saved_resets": resets,
                })
            })
            .collect()
    }

    pub fn new(opts: Opts) -> Result<AiUsage, String> {
        let interval = interval(&opts, DEFAULT_USAGE_INTERVAL)?;
        let names: Vec<&str> = Self::provider_names().collect();
        let err = || {
            format!(
                "providers must be a nonempty unique list of: {}",
                names.join(", ")
            )
        };
        let mut seen = HashSet::new();
        let providers: Vec<String> = match opts.get("providers") {
            None => names.iter().map(|s| s.to_string()).collect(),
            Some(toml::Value::Array(a)) if !a.is_empty() => a
                .iter()
                .map(|v| {
                    v.as_str()
                        .filter(|s| names.contains(s) && seen.insert(*s))
                        .map(String::from)
                        .ok_or_else(err)
                })
                .collect::<Result<_, _>>()?,
            Some(_) => return Err(err()),
        };
        if opts.is("style", "dense") && providers.len() != 1 {
            return Err("dense usage card requires exactly one provider".into());
        }
        // pace_7d = "workweek": the 7d tick follows a weekly routine instead of the clock
        let workweek = match opts.get("pace_7d") {
            None => None,
            Some(toml::Value::String(s)) if s == "linear" => None,
            Some(toml::Value::String(s)) if s == "workweek" => Some(WorkWeek::new(&opts)?),
            Some(_) => return Err(r#"pace_7d must be "linear" or "workweek""#.into()),
        };
        // session_pct: estimated weekly share of one full 5-hour session. The 7d bar is
        // notched at each multiple; 0 disables the notches.
        let e = || "session_pct must be a number between 0 and 100".to_string();
        let session_pct = opts.try_num("session_pct", 0.0).map_err(|_| e())?;
        if !(0.0..=100.0).contains(&session_pct)
            || matches!(opts.get("session_pct"), Some(toml::Value::Boolean(_)))
        {
            return Err(e());
        }
        let data = providers
            .iter()
            .map(|p| (p.clone(), Value::Text("…".into())))
            .collect();
        Ok(AiUsage {
            opts,
            interval,
            providers,
            workweek,
            session_pct,
            state: Mutex::new(State {
                agy_argon: None,
                data,
                reset_credits: None,
                reset_inventory: HashMap::new(),
                reset_tried: HashMap::new(),
                fetched: HashMap::new(),
                updated_at: HashMap::new(),
                errors: HashSet::new(),
                preview_now: None,
                preview_elapsed: None,
            }),
        })
    }

    /// resets = "soon": the countdown only matters within 1 h (5h window) or 1 day (7d).
    fn show_reset(reset: &str, window: &str) -> bool {
        parse_duration(reset).is_some_and(|r| r <= if window == "5h" { 3600.0 } else { 86400.0 })
    }

    /// Countdown string adjusted for time elapsed since the provider reading was fetched.
    fn remaining_reset<'a>(
        &self,
        s: &State,
        p: &str,
        reset: &'a str,
    ) -> std::borrow::Cow<'a, str> {
        if reset == NO_WINDOW || not_started(reset) {
            return std::borrow::Cow::Borrowed(reset);
        }
        let elapsed = s.preview_elapsed.unwrap_or_else(|| {
            let m = mono();
            (m - s.fetched.get(p).copied().unwrap_or(m)).max(0.0)
        });
        if elapsed <= 0.0 {
            return std::borrow::Cow::Borrowed(reset);
        }
        match parse_duration(reset) {
            Some(rem) => {
                std::borrow::Cow::Owned(format!("{}s", (rem - elapsed).max(0.0).floor() as i64))
            }
            None => std::borrow::Cow::Borrowed(reset),
        }
    }

    fn freshness_text(&self, s: &State, p: &str) -> Option<String> {
        let updated = *s.updated_at.get(p)?;
        let now = s.preview_now.unwrap_or_else(now);
        let age = (now - updated).max(0.0);
        if s.errors.contains(p) || age >= 2.0 * self.interval {
            return Some(format!("updated {} ago", theme::duration_text(age)));
        }
        None
    }

    fn pace(&self, s: &State, p: &str, reset: &str, win: &str) -> Option<f64> {
        let elapsed = s.preview_elapsed.unwrap_or_else(|| {
            let m = mono();
            m - s.fetched.get(p).copied().unwrap_or(m)
        });
        let remaining = parse_duration(reset);
        if let (true, Some(ww), Some(remaining)) = (win == "7d", &self.workweek, remaining) {
            let now = s.preview_now.unwrap_or_else(now);
            return Some(
                ww.pace(now, (remaining - elapsed).max(0.0))
                    .clamp(0.0, 100.0),
            );
        }
        pace_pct(reset, win, elapsed)
    }

    /// Saved resets for the header: how many, and when the nearest one expires.
    ///
    /// Claude's come from the inventory alone. Codex has two sources: each minute's reading
    /// carries the count, and a slower lookup every five minutes lists each reset with its
    /// expiry. The count is fresher, so the list is used only while it accounts for it.
    fn resets(&self, s: &State, provider: &str) -> Option<(u32, Option<f64>)> {
        let at = s.preview_now.unwrap_or_else(now);
        let inventory = s.reset_inventory.get(provider);
        let status = inventory.and_then(|v| v.status(at));
        let (Some(count), Some(&seen)) = (s.reset_credits, s.updated_at.get(provider)) else {
            return status;
        };
        if provider != "codex" || !recent_reset_reading(at, seen) {
            return status;
        }
        // The list agrees with the count: show both.
        if status.is_some_and(|(remaining, _)| remaining == count) {
            return status;
        }
        // The list agreed when the count was read, and resets have expired since: the list
        // is the newer truth. If the list has aged out, keep counting its expiries down but
        // hide the expiry time, which is no longer confirmed.
        if let Some(inv) = inventory
            && inv.active_grants(seen).is_some_and(|(then, _)| then == count)
        {
            return status.or_else(|| inv.active_grants(at).map(|(remaining, _)| (remaining, None)));
        }
        // A reset was used or granted after the list was read: the count, without an expiry.
        Some((count, None))
    }

    fn limit_color(d: &D, pct: i64, available: Rgb) -> Rgb {
        if pct >= 100 {
            d.t.red
        } else {
            available
        }
    }

    fn pct_color(d: &D, pct: i64, pace: Option<f64>) -> Rgb {
        let warning = pct >= 80 || pace.is_some_and(|p| pct as f64 > p + 5.0);
        Self::limit_color(d, pct, if warning { d.t.yellow } else { d.t.text })
    }

    /// No "5h"/"7d" text: the 5-hour row is a thick bar with large type, the 7-day row a
    /// thin bar with small type. Percent and reset columns are fixed-width, right-aligned.
    fn draw_unlabeled(&self, d: &mut D, s: &State, w: f64, h: f64, y: f64) {
        let rows = [
            ("5h", 16.0, bold(22.0), regular(20.0)),
            ("7d", 8.0, bold(16.0), regular(16.0)),
        ];
        let (big_pct_f, big_reset_f) = (&rows[0].2, &rows[0].3);
        let soon_mode = self.opts.str_or("resets", "always") == "soon";
        let pad = d.t.pad as f64;
        let (text, muted) = (d.t.text, d.t.muted);
        let reset_right = w - pad;
        let pct_right = reset_right - big_reset_f.length("6d23h") - 12.0;
        let logo = 40.0;
        let bx = pad + logo + 12.0;
        let bw = pct_right - big_pct_f.length("99%") - 10.0 - bx;
        let block = (h - 2.0 * y) / self.providers.len() as f64;
        for (i, p) in self.providers.iter().enumerate() {
            let color = provider(p).3;
            let by = y + i as f64 * block;
            d.icon(
                pad,
                px(by + block / 2.0 - logo / 2.0) as f64,
                p,
                logo as i32,
                1.0,
            );
            let Value::Usage(five, seven, r5, r7) = &s.data[p] else {
                let Value::Text(t) = &s.data[p] else {
                    unreachable!()
                };
                d.text(bx, by + block / 2.0 - 12.0, t, &regular(18.0), muted);
                continue;
            };
            let centers = [by + block / 2.0 - 13.0, by + block / 2.0 + 15.0]; // each row's centre
            for (((win, bar_h, pct_f, reset_f), (pct, reset)), cy) in
                rows.iter().zip([(*five, r5), (*seven, r7)]).zip(centers)
            {
                if reset == NO_WINDOW {
                    d.text_right(pct_right, cy - size_of(pct_f) * 0.62, "n/a", pct_f, muted);
                    continue;
                }
                d.bar(
                    bx,
                    cy - bar_h / 2.0,
                    bw,
                    *bar_h,
                    pct as f64,
                    Some(color),
                    1.0,
                );
                let pace = self.pace(s, p, reset, win);
                if let Some(pace) = pace {
                    // usage target at this point in the window
                    let mx = pyround(bx + bw * pace / 100.0);
                    d.rectangle(
                        mx - 1.0,
                        px(cy - bar_h / 2.0 - 4.0) as f64,
                        mx,
                        px(cy + bar_h / 2.0 + 4.0) as f64,
                        text,
                    );
                }
                let ty = cy - size_of(pct_f) * 0.62;
                let c = Self::pct_color(d, pct, pace);
                d.text_right(pct_right, ty, &pct_text(pct as f64), pct_f, c);
                let live_reset = self.remaining_reset(s, p, reset);
                if !soon_mode || Self::show_reset(&live_reset, win) {
                    d.text_right(
                        reset_right,
                        cy - size_of(reset_f) * 0.62,
                        &shown_reset(&live_reset, win),
                        reset_f,
                        muted,
                    );
                }
            }
            if let Some(age) = self.freshness_text(s, p) {
                if self.opts.is("stale", "icon") {
                    // clock-alert on the logo's corner, no text
                    d.stale_mark(pad + logo - 12.0, by + block / 2.0 - logo / 2.0 - 8.0, 20.0);
                } else {
                    d.text(bx, by + block - 13.0, &age, &regular(12.0), muted);
                }
            }
        }
    }

    /// Per provider: a large logo spanning "5h 43%   7d 31%" and the bars under it, a thick
    /// 5h bar and a thin 7d bar (plus a second thin 7d bar for Antigravity's Argon pool when
    /// present), each with its reset countdown in the right-hand column. All bars share one
    /// scale.
    fn draw_stacked(&self, d: &mut D, s: &State, w: f64, h: f64, y: f64) {
        let small = regular(18.0);
        let pad = d.t.pad as f64;
        let (text, muted, card) = (d.t.text, d.t.muted, d.t.card);
        let right = w - pad;
        let timer_w = small.length("6d23h").max(small.length("4h59m"));
        let mut reset_w = timer_w;
        if self.providers.iter().any(|p| matches!(p.as_str(), "claude" | "codex")) {
            let caption_w = small.length("99m")
                .max(small.length("99d"))
                .max(small.length("99h"));
            let ticks_w = RESET_TICK_WIDTH + f64::from(MAX_RESET_TICKS - 1) * RESET_TICK_STEP;
            reset_w = reset_w.max(ticks_w + RESET_CAPTION_GAP + caption_w);
        }
        let column_w = (timer_w + RESET_TIMER_COLUMN_GAP).max(reset_w + RESET_BADGE_COLUMN_GAP);
        let bar_right = right - column_w;
        let (_, y0, _, y1) = bold(25.0).bbox("0%"); // the header's height, before its size is fitted
        let (_, sy0, _, sy1) = small.bbox("0");
        let n = self.providers.len();
        let block = (h - 2.0 * y) / n as f64;
        let has_three_bars = |p: &str| {
            p == "agy"
                && s.agy_argon.is_some()
                && matches!(s.data.get(p), Some(Value::Usage(..)))
        };
        let any_three_bars = self.providers.iter().any(|p| has_three_bars(p));
        let bar5_px: f64 = if any_three_bars { 12.0 } else { 14.0 };
        let bar7_px: f64 = if any_three_bars { 8.0 } else { 9.0 };
        let head_h = y1 - y0;
        let bar5_h = bar5_px.max(sy1 - sy0);
        let bar7_h = bar7_px.max(sy1 - sy0);
        // Line centres per provider: header, 5h bar, 7d bar(s).
        let centres: Vec<Vec<f64>> = if d.t.margin.is_some() {
            let groups: Vec<Vec<f64>> = self
                .providers
                .iter()
                .map(|p| {
                    if has_three_bars(p) {
                        vec![head_h, bar5_h, bar7_h, bar7_h]
                    } else {
                        vec![head_h, bar5_h, bar7_h]
                    }
                })
                .collect();
            let inside = if any_three_bars { 5.0 } else { 6.0 };
            let tops = theme::spread(pad, h - pad, &groups, Some(inside), 2.0, None);
            tops.iter()
                .zip(&groups)
                .map(|(g, hs)| {
                    g.iter()
                        .zip(hs)
                        .map(|(top, hh)| *top as f64 + hh / 2.0)
                        .collect()
                })
                .collect()
        } else {
            self.providers
                .iter()
                .enumerate()
                .map(|(i, p)| {
                    let top = y + i as f64 * block;
                    let at: &[f64] = if has_three_bars(p) {
                        &[0.18, 0.46, 0.70, 0.88]
                    } else {
                        &[0.22, 0.56, 0.82]
                    };
                    at.iter().map(|k| top + block * k).collect()
                })
                .collect()
        };
        let span = |c: &[f64], last: usize| (c[0] - head_h / 2.0, c[last] + bar7_px / 2.0);
        // one logo size for all: a little under the height of a header and its two bars
        let logo = (centres
            .iter()
            .map(|c| {
                let (a, b) = span(c, 2);
                b - a
            })
            .fold(f64::INFINITY, f64::min)
            * 0.82)
            .floor()
            .max(1.0);
        let x = pad + logo + 8.0;
        let bw = bar_right - x;
        // "5h 99%" over the bars' start and "7d 99%" over their end: bold percents up to
        // 26 px, their labels a size smaller on the same baseline, half a space between
        // them and at least a space between the groups
        let fonts = |size: f64| (bold(size), regular((size * 0.85).round()));
        let group_w =
            |f: &crate::text::Font, lf: &crate::text::Font| lf.length("5h") + f.length(" ") * 0.5 + f.length("99%");
        let (f, lf) = (16..=26)
            .rev()
            .map(|size| fonts(size as f64))
            .find(|(f, lf)| 2.0 * group_w(f, lf) + f.length(" ") <= bw)
            .unwrap_or_else(|| fonts(16.0));
        let (_, y0, _, y1) = f.bbox("0%");
        let (_, _, _, ly1) = lf.bbox("0");
        // a label left-aligned on the percents' baseline (header centred on cy); returns its end
        let label = |d: &mut D, x: f64, cy: f64, t: &str, fill: Rgb| -> f64 {
            d.text(x, cy - (y0 + y1) / 2.0 + y1 - ly1, t, &lf, fill);
            x + lf.length(t)
        };
        for (i, p) in self.providers.iter().enumerate() {
            let color = provider(p).3;
            let three_bars = has_three_bars(p);
            let head = centres[i][0];
            let (logo_top, logo_bottom) = span(&centres[i], centres[i].len() - 1);
            let logo_y = px((logo_top + logo_bottom - logo) / 2.0) as f64;
            d.icon(pad, logo_y, p, logo as i32, 1.0);
            let Value::Usage(five, seven, r5, r7) = &s.data[p] else {
                let Value::Text(t) = &s.data[p] else {
                    unreachable!()
                };
                label(d, x, head, t, muted);
                continue;
            };
            let (pace5, pace7) = (self.pace(s, p, r5, "5h"), self.pace(s, p, r7, "7d"));
            // "5h 43%   7d 31%" over the bars: the 5h group after the logo, the 7d group
            // ending where the bars end; percents right-aligned in 2-digit slots so nothing
            // moves. Red marks exhausted quotas; the pace ticks show how usage is tracking.
            let (space, pct_w) = (f.length(" ") * 0.5, f.length("99%"));
            let ty = head - (y0 + y1) / 2.0;
            let end5 = label(d, x, head, "5h", muted) + space + pct_w;
            let five_text = if r5 == NO_WINDOW {
                "n/a".to_string()
            } else {
                pct_text(*five as f64)
            };
            d.text_right(
                end5,
                ty,
                &five_text,
                &f,
                if r5 == NO_WINDOW {
                    muted
                } else {
                    Self::limit_color(d, *five, text)
                },
            );
            let end7 = x + bw;
            label(d, end7 - pct_w - space - lf.length("7d"), head, "7d", muted);
            let seven_text = if r7 == NO_WINDOW {
                "n/a".to_string()
            } else {
                pct_text(*seven as f64)
            };
            d.text_right(
                end7,
                ty,
                &seven_text,
                &f,
                if r7 == NO_WINDOW {
                    muted
                } else {
                    Self::limit_color(d, *seven, text)
                },
            );
            if three_bars && let Some((argon_pct, _)) = &s.agy_argon {
                d.text_right(
                    right,
                    ty,
                    &pct_text(*argon_pct as f64),
                    &f,
                    Self::limit_color(d, *argon_pct, ARGON_COLOR),
                );
            }
            if let Some((count, expiry)) = self.resets(s, p)
                && count > 0
            {
                let seconds = expiry.map(|t| (t - s.preview_now.unwrap_or_else(now)).max(0.0));
                // The group stays right-aligned as the number of ticks changes.
                let shown = count.min(MAX_RESET_TICKS);
                let tick_height = px(sy1 - sy0).max(1) as f64;
                let tick_top = px(head - tick_height / 2.0) as f64;
                let tick_x = |j| px(right - RESET_TICK_WIDTH - f64::from(j) * RESET_TICK_STEP) as f64;
                for j in 0..shown {
                    let tx = tick_x(j);
                    d.rectangle(
                        tx,
                        tick_top,
                        tx + RESET_TICK_WIDTH - 1.0,
                        tick_top + tick_height - 1.0,
                        d.t.green,
                    );
                }
                if let Some(r) = seconds {
                    let caption = format_expiry_caption(r);
                    d.text_right(
                        tick_x(shown - 1) - RESET_CAPTION_GAP,
                        head - (sy0 + sy1) / 2.0,
                        &caption,
                        &small,
                        if r <= 86400.0 { d.t.yellow } else { muted },
                    );
                }
            }
            struct BarRow<'a> {
                win: &'a str,
                cy: f64,
                bh: f64,
                pct: i64,
                pace: Option<f64>,
                reset: &'a str,
                color: Rgb,
            }
            let (row5, row7) = (centres[i][1], centres[i][2]);
            let mut bar_rows: Vec<BarRow<'_>> = vec![
                BarRow {
                    win: "5h",
                    cy: row5,
                    bh: bar5_px,
                    pct: *five,
                    pace: pace5,
                    reset: r5.as_str(),
                    color,
                },
                BarRow {
                    win: "7d",
                    cy: row7,
                    bh: bar7_px,
                    pct: *seven,
                    pace: pace7,
                    reset: r7.as_str(),
                    color,
                },
            ];
            if three_bars && let Some((argon_pct, argon_reset)) = &s.agy_argon {
                let row_argon = centres[i][3];
                bar_rows.push(BarRow {
                    win: "7d",
                    cy: row_argon,
                    bh: bar7_px,
                    pct: *argon_pct,
                    pace: self.pace(s, p, argon_reset, "7d"),
                    reset: argon_reset.as_str(),
                    color: ARGON_COLOR,
                });
            }
            for BarRow {
                win,
                cy,
                bh,
                pct,
                pace,
                reset,
                color: bar_color,
            } in bar_rows
            {
                if reset == NO_WINDOW {
                    continue;
                }
                let by = px(cy - bh / 2.0) as f64;
                d.bar(x, by, bw, bh, pct as f64, Some(bar_color), 1.0);
                if win == "7d" && self.session_pct != 0.0 && bw * self.session_pct / 100.0 >= 2.0 {
                    // Skip notches too close to distinguish on this bar.
                    for k in 1..(100.0 / self.session_pct).ceil() as i64 {
                        let nx = x + pyround(bw * k as f64 * self.session_pct / 100.0);
                        d.line(&[(nx, by), (nx, by + bh - 1.0)], card, 1);
                    }
                }
                if let Some(pace) = pace {
                    // usage target at this point in the window
                    let mx = pyround(x + bw * pace / 100.0);
                    d.rectangle(mx - 1.0, by - 2.0, mx, by + bh + 1.0, text);
                }
                // an unused window hasn't started its clock: show the full span it will get
                let live_reset = self.remaining_reset(s, p, reset);
                if not_started(&live_reset)
                    || self.opts.str_or("resets", "always") != "soon"
                    || Self::show_reset(&live_reset, win)
                {
                    let countdown = shown_reset(&live_reset, win);
                    let width = small.length(&countdown);
                    let text_y = cy - (sy0 + sy1) / 2.0;
                    if width <= reset_w {
                        d.text(right - width, text_y, &countdown, &small, muted);
                    } else {
                        let fitted = theme::fit_text(&countdown, &small, reset_w);
                        d.text_right(right, text_y, &fitted, &small, muted);
                    }
                }
            }
            if self.freshness_text(s, p).is_some() {
                d.stale_mark(pad + logo - 12.0, logo_y - 6.0, 18.0);
            }
        }
    }

    /// One provider in an 80 px card, with two named usage rows.
    fn draw_dense(&self, d: &mut D, s: &State, w: f64, h: f64) {
        let p = &self.providers[0];
        let pad = d.t.pad as f64;
        let (text, muted, yellow) = (d.t.text, d.t.muted, d.t.yellow);
        d.icon(pad, 24.0, p, 31, 1.0);
        let Value::Usage(five, seven, r5, r7) = &s.data[p] else {
            let Value::Text(t) = &s.data[p] else {
                unreachable!()
            };
            let f = regular(16.0);
            d.text(82.0, 29.0, &theme::fit_text(t, &f, w - 96.0), &f, muted);
            return;
        };
        let color = provider(p).3;
        for (label, pct, reset, y, bar_h) in
            [("5h", *five, r5, 16.0, 13.0), ("7d", *seven, r7, 47.0, 8.0)]
        {
            d.text(51.0, y, label, &bold(13.0), muted);
            if reset == NO_WINDOW {
                d.text_right(w - 77.0, y - 2.0, "n/a", &bold(17.0), muted);
                continue;
            }
            d.bar(82.0, y + 5.0, 177.0, bar_h, pct as f64, Some(color), 1.0);
            let pace = self.pace(s, p, reset, label);
            if let Some(pace) = pace {
                let mx = pyround(82.0 + 177.0 * pace / 100.0);
                d.rectangle(mx - 1.0, y + 1.0, mx, y + bar_h + 9.0, text);
            }
            let c = Self::pct_color(d, pct, pace);
            d.text_right(w - 77.0, y - 2.0, &pct_text(pct as f64), &bold(17.0), c);
            let live_reset = self.remaining_reset(s, p, reset);
            if self.opts.str_or("resets", "always") != "soon"
                || Self::show_reset(&live_reset, label)
            {
                d.text_right(
                    w - 13.0,
                    y,
                    &shown_reset(&live_reset, label),
                    &regular(12.0),
                    muted,
                );
            }
        }
        if let Some(age) = self.freshness_text(s, p) {
            d.text(82.0, h - 17.0, &age, &regular(11.0), yellow);
        }
    }
    fn refresh(
        &self,
        read_codex: impl FnOnce(&str, bool) -> FetchResult<CodexReading>,
        read_agy: impl FnOnce(&str) -> FetchResult<AntigravityUsage> + Send,
    ) {
        let (claude_due, codex_due) = {
            let at = mono();
            let s = self.state.lock().unwrap();
            let details_due = |p: &str| {
                s.reset_tried
                    .get(p)
                    .is_none_or(|t| at - t >= RESET_INVENTORY_INTERVAL)
            };
            (details_due("claude"), details_due("codex"))
        };
        let has = |p: &str| self.providers.iter().any(|name| name == p);
        let (claude, agy, codex) = std::thread::scope(|scope| {
            let claude = has("claude").then(|| {
                scope.spawn(|| {
                    let resets = claude_due.then(fetch_claude_resets).flatten();
                    (claude_due, resets, fetch_claude())
                })
            });
            let agy = has("agy").then(|| scope.spawn(|| read_agy(provider("agy").2)));
            let codex = has("codex").then(|| read_codex(provider("codex").2, codex_due));
            let claude = claude.map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| (false, None, Err("worker panicked".into())))
            });
            let agy = agy.map(|worker| {
                worker
                    .join()
                    .unwrap_or_else(|_| Err("worker panicked".into()))
            });
            (claude, agy, codex)
        });

        let apply_result = |s: &mut State, p: &str, result: FetchResult<Value>| {
            match result {
                Ok(Reading { value, at }) => {
                    s.data.insert(p.to_string(), value);
                    s.fetched.insert(p.to_string(), at.monotonic);
                    s.updated_at.insert(p.to_string(), at.wall);
                    s.errors.remove(p);
                }
                Err(e) => {
                    // keep the last good value visible on transient failures
                    if !matches!(s.data.get(p), Some(Value::Usage(..))) {
                        s.data
                            .insert(p.to_string(), Value::Text(format!("error: {e}")));
                    }
                    s.errors.insert(p.to_string());
                }
            }
        };

        let attempt_mono = mono();
        let mut s = self.state.lock().unwrap();
        if let Some((due, resets, usage)) = claude {
            if due {
                s.reset_tried.insert("claude".into(), attempt_mono);
            }
            if let Some(inventory) = resets {
                s.reset_inventory.insert("claude".into(), inventory);
            }
            apply_result(&mut s, "claude", usage);
        }
        if let Some(outcome) = agy {
            let result = outcome.map(
                |Reading {
                     value: (usage, argon),
                     at,
                 }| {
                    s.agy_argon = argon;
                    Reading { value: usage, at }
                },
            );
            apply_result(&mut s, "agy", result);
        }
        if let Some(reading) = codex {
            let result = reading.map(|Reading { value: codex, at }| {
                if codex_due {
                    s.reset_tried.insert("codex".into(), attempt_mono);
                }
                s.reset_credits = codex.credits;
                if let Some(inventory) = codex.inventory {
                    s.reset_inventory.insert("codex".into(), inventory);
                } else if codex.credits.is_none_or(|c| c == 0) {
                    s.reset_inventory.remove("codex");
                } else if let Some(c) = codex.credits
                    && s.reset_inventory
                        .get("codex")
                        .and_then(|inv| inv.active_grants(at.wall))
                        .is_none_or(|(rem, _)| rem != c)
                {
                    s.reset_tried.remove("codex");
                }
                Reading {
                    value: codex.usage,
                    at,
                }
            });
            apply_result(&mut s, "codex", result);
        }
    }
}

impl Widget for AiUsage {
    fn kind(&self) -> &'static str {
        "ai_usage"
    }

    fn interval(&self) -> f64 {
        self.interval
    }

    fn update(&self) {
        self.refresh(fetch_codex, fetch_agy);
    }

    fn sample(&self) {
        let mut s = self.state.lock().unwrap();
        let examples = [
            ("claude", 43, 31, "2h42m", "4d06h"),
            ("codex", 26, 54, "1h17m", "2d12h"),
            ("agy", 18, 26, "3h12m", "2d04h"),
        ];
        let at = crate::sample::now();
        s.agy_argon = self
            .providers
            .iter()
            .any(|p| p == "agy")
            .then(|| (22, "5d02h".into()));
        s.reset_credits = self.providers.iter().any(|p| p == "codex").then_some(3);
        s.reset_inventory.insert(
            "claude".into(),
            ResetInventory {
                grants: vec![],
                observed_at: at,
            },
        );
        s.reset_inventory.insert(
            "codex".into(),
            ResetInventory {
                grants: [3540.0, 2073600.0, 2160000.0]
                    .into_iter()
                    .map(|seconds| ResetGrant {
                        count: 1,
                        expires_at: Some(at + seconds),
                    })
                    .collect(),
                observed_at: at,
            },
        );
        for p in &self.providers {
            let (_, a, b, c, e) = *examples.iter().find(|x| x.0 == p).unwrap();
            s.data
                .insert(p.clone(), Value::Usage(a, b, c.into(), e.into()));
            s.updated_at.insert(p.clone(), at - 60.0);
        }
        s.preview_now = Some(at);
        s.preview_elapsed = Some(0.0);
        s.errors.clear();
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, h: i32) {
        let y = d.card(w, h, None);
        let s = self.state.lock().unwrap();
        let (w, h) = (w as f64, h as f64);
        if self.opts.is("arrangement", "stacked") {
            self.draw_stacked(d, &s, w, h, y);
            return;
        }
        if self.opts.is("style", "dense") {
            self.draw_dense(d, &s, w, h);
            return;
        }
        if !self.opts.truthy("window_labels", true) {
            self.draw_unlabeled(d, &s, w, h, y);
            return;
        }
        let (f, fb) = (regular(22.0), bold(22.0));
        let pad = d.t.pad as f64;
        let (text, muted, yellow) = (d.t.text, d.t.muted, d.t.yellow);
        // fixed columns sized for the widest values ("99%", "6d23h") so bars use all the rest
        let soon_mode = self.opts.str_or("resets", "always") == "soon";
        // "soon" mode has no reset column: countdowns go small under the bar instead
        let reset_w = if soon_mode {
            0.0
        } else {
            f.length("6d23h") + 12.0
        };
        let pct_right = w - pad - reset_w;
        let bx = 112.0;
        let bw = pct_right - fb.length("99%") - 10.0 - bx;
        let block = (h - 2.0 * y) / self.providers.len() as f64;
        for (i, p) in self.providers.iter().enumerate() {
            let color = provider(p).3;
            let by = y + i as f64 * block;
            d.icon(pad, px(by + block / 2.0 - 24.0) as f64, p, 48, 1.0);
            let Value::Usage(five, seven, r5, r7) = &s.data[p] else {
                let Value::Text(t) = &s.data[p] else {
                    unreachable!()
                };
                d.text(76.0, by + block / 2.0 - 12.0, t, &f, muted);
                continue;
            };
            for (j, (win, pct, reset)) in [("5h", *five, r5), ("7d", *seven, r7)]
                .into_iter()
                .enumerate()
            {
                let ry = by + block / 2.0 - 36.0 + j as f64 * 38.0;
                d.text(74.0, ry, win, &fb, muted);
                if reset == NO_WINDOW {
                    d.text_right(pct_right, ry, "n/a", &fb, muted);
                    continue;
                }
                d.bar(bx, ry + 8.0, bw, 14.0, pct as f64, Some(color), 1.0);
                let pace = self.pace(&s, p, reset, win);
                if let Some(pace) = pace {
                    // usage target at this point in the window
                    let mx = pyround(bx + bw * pace / 100.0);
                    d.rectangle(mx - 1.0, ry + 3.0, mx, ry + 26.0, text);
                }
                let c = Self::pct_color(d, pct, pace);
                d.text_right(pct_right, ry, &pct_text(pct as f64), &fb, c);
                let live_reset = self.remaining_reset(&s, p, reset);
                if !soon_mode {
                    d.text_right(w - pad, ry, &shown_reset(&live_reset, win), &f, muted);
                } else if Self::show_reset(&live_reset, win) {
                    d.text_right(
                        bx + bw,
                        ry + 22.0,
                        &format!("resets {}", reset_text(&live_reset)),
                        &bold(13.0),
                        yellow,
                    );
                }
            }
            if let Some(age) = self.freshness_text(&s, p) {
                d.text(74.0, by + block - 15.0, &age, &regular(12.0), muted);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refresh_codex(
        usage: &AiUsage,
        read: impl FnOnce(&str, bool) -> Result<CodexReading, String>,
    ) {
        usage.refresh(
            |cmd, details| read_at_current_time(|_| read(cmd, details)),
            |_| unreachable!("test uses only Codex"),
        );
    }

    #[test]
    fn parallel_refresh_keeps_each_providers_reset_deadline() {
        use serde_json::json;
        use std::sync::mpsc;
        use std::time::Duration;

        let usage = AiUsage::new(Opts("providers = ['codex', 'agy']".parse().unwrap())).unwrap();
        let slow = ReadingTime {
            wall: 1_800_000_000.25,
            monotonic: mono(),
        };
        let fast = ReadingTime {
            wall: slow.wall - 42.0,
            monotonic: slow.monotonic - 42.0,
        };
        let deadline = fast.wall as i64 + 3620;
        let reset_time = chrono::DateTime::from_timestamp(deadline, 0)
            .unwrap()
            .to_rfc3339();
        let (codex_ready, wait_for_codex) = mpsc::channel();
        usage.refresh(
            |_, details| {
                let value = parse_codex_limits(
                    &json!({"rateLimits": {"primary": {"usedPercent": 25, "resetsAt": deadline}}}),
                    fast.wall,
                    details,
                )?;
                codex_ready.send(()).unwrap();
                Ok(Reading { value, at: fast })
            },
            move |_| {
                // Advance the slower provider's clock without sleeping in the test.
                wait_for_codex.recv_timeout(Duration::from_secs(5)).unwrap();
                let value = parse_agy_pools(&json!({"command": {"data": {"groups": [
                    {"name": "Gemini Models", "buckets": [
                        {"window": "5h", "remaining_fraction": 0.75, "reset_time": reset_time}
                    ]},
                    {"name": "Gemini 4 Argon", "buckets": [
                        {"window": "weekly", "remaining_fraction": 0.75, "reset_time": reset_time}
                    ]}
                ]}}}), slow.wall)?;
                Ok(Reading { value, at: slow })
            },
        );

        let rows = usage.phone_usage();
        assert_eq!(rows[0]["observed_at"].as_f64(), Some(fast.wall));
        assert_eq!(rows[1]["observed_at"].as_f64(), Some(slow.wall));
        for reset in [&rows[0]["short"], &rows[1]["short"], &rows[1]["argon"]] {
            assert_eq!(reset["reset_at"].as_f64(), Some(deadline as f64));
        }
        let state = usage.state.lock().unwrap();
        assert_eq!(state.fetched["codex"], fast.monotonic);
        assert_eq!(state.fetched["agy"], slow.monotonic);
        let Value::Usage(_, _, reset, _) = &state.data["codex"] else {
            panic!("expected Codex usage");
        };
        assert!(parse_duration(&usage.remaining_reset(&state, "codex", reset)).unwrap() <= 3578.0);
    }

    #[test]
    fn provider_rounding_preserves_the_exhaustion_boundary() {
        let short_used = |reading| {
            let Value::Usage(used, ..) = reading else {
                panic!("usage expected");
            };
            used
        };
        for (used, expected) in [(99.8, 99), (100.0, 100)] {
            let claude = serde_json::json!({
                "five_hour": {"used_percentage": used, "resets_at": 4600.0},
            });
            assert_eq!(
                short_used(parse_claude_limits(&claude, 1000.0).unwrap()),
                expected
            );

            let mut codex = codex_result(false);
            codex["rateLimits"]["primary"]["usedPercent"] = serde_json::json!(used);
            assert_eq!(
                short_used(parse_codex_limits(&codex, 1000.0, false).unwrap().usage),
                expected
            );

            let agy = serde_json::json!({"buckets": [{
                "window": "5h", "remaining_fraction": 1.0 - used / 100.0,
                "reset_time": "2099-01-01T00:00:00Z"
            }]});
            assert_eq!(short_used(parse_agy_group(&agy, 1000.0).unwrap()), expected);
        }
    }

    #[test]
    fn quota_renders_the_same_digits_in_red_only_when_exhausted() {
        let _font = theme::TEST_FONT_LOCK.lock().unwrap();
        let mut palette = theme::current();
        palette.red = [255, 0, 0];
        palette.pad = 14;
        palette.margin = Some(14);
        for (options, w, h, available_colors) in [
            (
                "arrangement = 'stacked'",
                315,
                260,
                vec![palette.text, palette.text, ARGON_COLOR],
            ),
            ("window_labels = false", 400, 120, vec![palette.yellow; 2]),
            ("style = 'dense'", 400, 80, vec![palette.yellow; 2]),
            ("", 400, 120, vec![palette.yellow; 2]),
        ] {
            let mut opts: toml::Table = options.parse().unwrap();
            if options != "arrangement = 'stacked'" {
                opts.insert("providers".into(), toml::Value::Array(vec!["agy".into()]));
            }
            let usage = AiUsage::new(Opts(opts)).unwrap();
            usage.sample();
            for (window, available_color) in available_colors.into_iter().enumerate() {
                let render = |pct| {
                    let mut values = [18, 26, 22];
                    values[window] = pct;
                    {
                        let mut state = usage.state.lock().unwrap();
                        state.data.insert(
                            "agy".into(),
                            Value::Usage(values[0], values[1], "3h12m".into(), "2d04h".into()),
                        );
                        state.agy_argon = Some((values[2], "5d02h".into()));
                    }
                    let mut im = crate::img::Image::rgb(w, h, palette.bg);
                    usage.draw(
                        &mut D {
                            im: &mut im,
                            t: palette.clone(),
                            frameless: false,
                        },
                        w,
                        h,
                    );
                    im
                };
                let almost = render(99);
                let full = render(100);
                let (almost, _) = almost.data.as_chunks::<3>();
                let (full, _) = full.data.as_chunks::<3>();
                assert!(!almost.contains(&palette.red));
                let mut pixels = 0;
                for (before, after) in almost.iter().zip(full) {
                    if *after == palette.red {
                        assert_eq!(*before, available_color, "{options}, window {window}");
                        pixels += 1;
                    }
                }
                assert!(
                    pixels > 0,
                    "exhausted quota should be red in {options}, window {window}"
                );
            }
        }
    }

    #[test]
    fn a_started_window_counts_down_from_just_under_its_length() {
        assert_eq!(reset_text("17999s"), "4h59m");
        assert_eq!(reset_text("604799s"), "6d23h");
        assert_eq!(shown_reset("not started", "5h"), "5h00m");
        assert_eq!(shown_reset("not started", "7d"), "7d00h");
        // The feed's reset time is the latest the truncated text allows, so rounding down
        // reproduces the text.
        for (text, resolution) in [("4h59m", 60.0), ("6d23h", 3600.0), ("12m30s", 1.0), ("17999s", 1.0)] {
            let (seconds, actual_resolution) = parse_duration_and_res(text).unwrap();
            assert_eq!(actual_resolution, resolution, "{text}");
            let latest = seconds + resolution - 1.0;
            assert_eq!(reset_text(&format!("{latest}s")), reset_text(text), "{text}");
        }
    }

    #[test]
    fn the_workweek_tick_follows_working_hours() {
        // defaults: work 9-18 Mon-Fri (1), other waking weekday hours 0.25, waking weekend
        // hours 0.15, asleep 1-7. A window from Monday 09:00 to the next Monday 09:00 holds
        // Monday 9-1 (10.75), Tue-Fri 7-1 (4 x 11.25), Sat and Sun 7-1 (2 x 2.7) and next
        // Monday 7-9 (0.5): 61.65 in all.
        let ww = WorkWeek::new(&Opts::default()).unwrap();
        let at = |d: u32, h: u32| {
            let day = chrono::NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
            local_ts(&day.and_hms_opt(h, 0, 0).unwrap())
        };
        let end = at(14, 9); // Monday
        let pace = |t: f64| ww.pace(t, end - t);
        let total = 61.65;
        for (when, behind, what) in [
            (at(7, 9), 0.0, "Monday 09:00, the window opens"),
            (at(7, 18), 9.0, "Monday's work day"),
            (at(8, 1), 10.75, "Monday evening, to bed"),
            (at(8, 7), 10.75, "asleep: the tick stands still"),
            (at(11, 18), 54.0, "Friday 18:00"),
            (at(12, 1), 55.75, "Friday night"),
            (at(14, 1), 61.15, "the weekend is light"),
            (end, total, "Monday 09:00, the reset"),
        ] {
            let want = 100.0 * behind / total;
            assert!((pace(when) - want).abs() < 0.01, "{what}: {} vs {want}", pace(when));
        }
        // a work hour moves the tick 4x an evening hour and ~6.7x a weekend hour
        let step = |t: f64| pace(t + 3600.0) - pace(t);
        assert!((step(at(9, 10)) / step(at(9, 20)) - 4.0).abs() < 1e-6);
        assert!((step(at(9, 10)) / step(at(12, 12)) - 1.0 / 0.15).abs() < 1e-6);
    }

    #[test]
    fn every_provider_uses_the_default_minute_for_quota_freshness() {
        let usage = AiUsage::new(Opts::default()).unwrap();
        assert_eq!(usage.interval(), 60.0);
        let mut state = usage.state.lock().unwrap();
        for provider in AiUsage::provider_names() {
            state.updated_at.insert(provider.into(), 100.0);
            state.preview_now = Some(219.0);
            assert!(usage.freshness_text(&state, provider).is_none(), "{provider}");
            state.preview_now = Some(220.0);
            assert!(usage.freshness_text(&state, provider).is_some(), "{provider}");
        }
    }

    #[test]
    fn quota_pools_keep_valid_windows_when_another_pool_is_malformed() {
        let response = serde_json::json!({"command": {"data": {"groups": [
            {"name": "Gemini Models", "buckets": [
                {"window": "5h", "remaining_fraction": 1.0}
            ]},
            {"name": "Gemini 4 Argon", "buckets": [
                {"window": "weekly", "remaining_fraction": "NaN"}
            ]},
            {"name": "Claude and GPT models", "buckets": [
                {"window": "weekly", "remaining_fraction": 1.0}
            ]}
        ]}}});
        let (usage, argon) = parse_agy_pools(&response, 1000.0).unwrap();
        let Value::Usage(_, _, _, r7) = usage else {
            panic!("usage expected")
        };
        assert_eq!(r7, NO_WINDOW);
        assert!(argon.is_none());
    }

    #[test]
    fn codex_refresh_preserves_expiries_until_a_successful_read_removes_credits() {
        let usage = AiUsage::new(Opts("providers = ['codex']".parse().unwrap())).unwrap();
        let expiry = now() + 3600.0;
        let quota = || Value::Usage(12, 34, "1h17m".into(), "2d12h".into());
        let inventory = || ResetInventory {
            observed_at: now(),
            grants: vec![ResetGrant {
                count: 1,
                expires_at: Some(expiry),
            }],
        };
        let snapshot = || usage.phone_usage().remove(0);
        let saved = serde_json::json!({"available": 1, "next_expiry_at": expiry});

        refresh_codex(&usage, |_, details| {
            assert!(details);
            Ok(CodexReading {
                usage: quota(),
                credits: Some(1),
                inventory: Some(inventory()),
            })
        });
        let first = snapshot();
        assert_eq!(first["saved_resets"], saved);
        assert_eq!(first["stale"], false);

        refresh_codex(&usage, |_, details| {
            assert!(!details);
            Err("RpcError".into())
        });
        let stale = snapshot();
        assert_eq!(stale["stale"], true);
        assert_eq!(stale["short"]["used_percent"], 12);
        assert_eq!(stale["short"]["reset_at"], first["short"]["reset_at"]);
        assert_eq!(stale["observed_at"], first["observed_at"]);
        assert_eq!(stale["saved_resets"], saved);

        refresh_codex(&usage, |_, details| {
            assert!(!details);
            Ok(CodexReading {
                usage: quota(),
                credits: Some(1),
                inventory: None,
            })
        });
        assert_eq!(snapshot()["stale"], false);
        assert_eq!(snapshot()["saved_resets"], saved);

        refresh_codex(&usage, |_, _| {
            Ok(CodexReading {
                usage: quota(),
                credits: None,
                inventory: None,
            })
        });
        assert!(snapshot()["saved_resets"].is_null());
    }

    #[test]
    fn compact_reset_expiry_and_three_ticks_clear_the_weekly_label() {
        let _font = theme::TEST_FONT_LOCK.lock().unwrap();
        let opts = Opts("arrangement = 'stacked'".parse().unwrap());
        let usage = AiUsage::new(opts).unwrap();
        usage.sample();
        {
            let mut state = usage.state.lock().unwrap();
            let (count, expiry) = usage.resets(&state, "codex").unwrap();
            assert_eq!(count, 3);
            assert_eq!(expiry.unwrap() - state.preview_now.unwrap(), 59.0 * 60.0);
            let Some(Value::Usage(_, weekly, ..)) = state.data.get_mut("codex") else {
                panic!("Codex usage fixture expected");
            };
            *weekly = 99;
        }
        let mut palette = theme::current();
        palette.pad = 16;
        palette.margin = Some(14);
        palette.green = [0, 255, 0];
        let render = || {
            let mut im = crate::img::Image::rgb(315, 260, palette.bg);
            usage.draw(
                &mut D {
                    im: &mut im,
                    t: palette.clone(),
                    frameless: false,
                },
                315,
                260,
            );
            im
        };
        let with_resets = render();
        {
            let mut state = usage.state.lock().unwrap();
            state.reset_inventory.remove("codex");
            state.reset_credits = None;
        }
        let without_resets = render();
        let (left, top, right, bottom) = with_resets.diff_bbox(&without_resets).unwrap();
        let tick_columns: Vec<_> = (left..right)
            .filter(|&x| {
                (top..bottom).any(|y| {
                    let i = with_resets.idx(x, y);
                    with_resets.data[i..i + 3] == palette.green
                })
            })
            .collect();
        assert_eq!(tick_columns.len(), 9, "three 3 px ticks");
        for pair in [
            (tick_columns[2], tick_columns[3]),
            (tick_columns[5], tick_columns[6]),
        ] {
            let gap = pair.1 - pair.0 - 1;
            assert_eq!(gap, 4, "clear pixels between 3 px ticks");
        }
        let caption_right = (left..tick_columns[0])
            .rfind(|&x| {
                (top..bottom).any(|y| {
                    let i = with_resets.idx(x, y);
                    with_resets.data[i..i + 3] != without_resets.data[i..i + 3]
                })
            })
            .expect("the 59m expiry is visible");
        let caption_gap = tick_columns[0] - caption_right - 1;
        assert!(caption_gap >= 7, "expiry-to-tick gap was {caption_gap} px");

        let weekly_right = (palette.pad..left)
            .rfind(|&x| {
                (top..bottom).any(|y| {
                    let i = without_resets.idx(x, y);
                    without_resets.data[i..i + 3] != palette.card
                })
            })
            .expect("the weekly percentage is visible");
        let weekly_gap = left - weekly_right - 1;
        assert!(weekly_gap >= 8, "expiry-to-percentage gap was {weekly_gap} px");
        assert!(right <= 315 - palette.pad, "the badge stays in the card");
    }

    #[test]
    fn codex_resets_use_recent_details_then_fall_back_to_a_recent_count() {
        let usage = AiUsage::new(Opts::default()).unwrap();
        let mut state = usage.state.lock().unwrap();
        state.errors.insert("codex".into());
        state.reset_credits = Some(2);
        state.updated_at.insert("codex".into(), 200.0);
        state.reset_inventory.insert(
            "codex".into(),
            ResetInventory {
                observed_at: 100.0,
                grants: vec![
                    ResetGrant { count: 1, expires_at: Some(250.0) },
                    ResetGrant { count: 1, expires_at: Some(900.0) },
                ],
            },
        );
        for (at, expected) in [
            (249.0, Some((2, Some(250.0)))),
            (250.0, Some((1, Some(900.0)))),
            (761.0, Some((1, None))),
            (861.0, None),
        ] {
            state.preview_now = Some(at);
            assert_eq!(usage.resets(&state, "codex"), expected, "at {at}");
        }
        state.updated_at.insert("codex".into(), 800.0);
        assert_eq!(usage.resets(&state, "codex"), Some((2, None)));
    }

    /// `account/rateLimits/read` from `codex app-server`, trimmed to what is read.
    fn codex_result(details: bool) -> serde_json::Value {
        serde_json::json!({
            "rateLimits": {
                "primary": {"usedPercent": 5, "windowDurationMins": 300, "resetsAt": 1000.0 + 4.0 * 3600.0},
                "secondary": {"usedPercent": 0, "windowDurationMins": 10080, "resetsAt": 1000.0 + WEEK},
                "credits": {"hasCredits": false, "balance": "0"}
            },
            "rateLimitResetCredits": {
                "availableCount": 2,
                "credits": details.then(|| serde_json::json!([
                    {"status": "available", "expiresAt": 9000.0},
                    {"status": "redeemed", "expiresAt": 5000.0},
                    {"status": "available", "expiresAt": 7000.0}
                ]))
            }
        })
    }

    #[test]
    fn codex_app_server_receives_the_handshake_and_requested_detail_level() {
        use std::fs::{self, OpenOptions};
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;

        let executable =
            std::env::temp_dir().join(format!("turzx-codex-fixture-{}", std::process::id()));
        let script = r#"#!/usr/bin/python3
import json
import sys

assert sys.argv[1:] == ["app-server"]
def read():
    return json.loads(sys.stdin.readline())

init = read()
assert init["method"] == "initialize" and "id" in init
print(json.dumps({"id": init["id"], "result": {}}), flush=True)
initialized = read()
assert initialized["method"] == "initialized" and "id" not in initialized
request = read()
assert request["method"] == "account/rateLimits/read"
exclude = request["params"]["excludeResetCreditDetails"]
assert isinstance(exclude, bool)
print(json.dumps({"id": request["id"], "result": {
    "rateLimits": {},
    "rateLimitResetCredits": {"availableCount": 1 if exclude else 2}
}}), flush=True)
"#;
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .mode(0o700)
            .open(&executable)
            .unwrap()
            .write_all(script.as_bytes())
            .unwrap();

        let command = executable.to_str().unwrap();
        let count_only = fetch_codex(command, false);
        let with_details = fetch_codex(command, true);
        fs::remove_file(executable).unwrap();
        assert_eq!(count_only.unwrap().value.credits, Some(1));
        assert_eq!(with_details.unwrap().value.credits, Some(2));
    }

    #[test]
    fn codex_limits_and_saved_resets_come_from_its_app_server() {
        let reading = parse_codex_limits(&codex_result(true), 1000.0, true).unwrap();
        let Value::Usage(five, seven, r5, r7) = reading.usage else {
            panic!("usage expected")
        };
        assert_eq!((five, seven), (5, 0));
        assert_eq!(r5, "14400s");
        assert_eq!(r7, "not started", "an unused window's reset trails the clock");
        assert_eq!(reading.credits, Some(2));
        let inventory = reading.inventory.expect("details asked for");
        assert_eq!(inventory.status(1000.0), Some((2, Some(7000.0))), "redeemed ones don't count");

        let reading = parse_codex_limits(&codex_result(false), 1000.0, false).unwrap();
        assert_eq!(reading.credits, Some(2));
        assert!(reading.inventory.is_none(), "the count alone keeps the last expiry");

        let mut no_resets = codex_result(false);
        no_resets["rateLimitResetCredits"] = serde_json::Value::Null;
        no_resets["rateLimits"]["secondary"] = serde_json::Value::Null;
        let reading = parse_codex_limits(&no_resets, 1000.0, false).unwrap();
        assert_eq!(reading.credits, None);
        let Value::Usage(_, _, _, r7) = reading.usage else {
            panic!("usage expected")
        };
        assert_eq!(r7, NO_WINDOW);
    }

    #[test]
    fn claude_saved_resets_come_from_the_browser_login_helper() {
        let data = serde_json::json!({"observed_at": 1000.0, "grants": [
            {"count": 1, "expires_at": 5000.0}, {"count": 2, "expires_at": null},
            {"count": 1, "expires_at": 1100.0}]});
        let inventory = ResetInventory::parse(&data).unwrap();
        assert_eq!(inventory.status(1050.0), Some((4, Some(1100.0))));
        assert_eq!(inventory.status(1100.0), Some((3, Some(5000.0))), "gone at its expiry");
        // one failed poll (at 1300), then a slow one (at 1600, back at 1620): no blink
        assert_eq!(inventory.status(1620.0), Some((3, Some(5000.0))));
        assert_eq!(inventory.status(1700.0), None, "older than eleven minutes");
        assert!(ResetInventory::parse(&serde_json::json!({"grants": []})).is_none());
    }

    #[test]
    fn claude_limits_come_from_claude_codes_status_line() {
        let data = serde_json::json!({
            "observed_at": 900.0,
            "five_hour": {"used_percentage": 12.6, "resets_at": 1000.0 + 3600.0},
            "seven_day": {"used_percentage": 41.0, "resets_at": 500.0}
        });
        let Ok(Value::Usage(five, seven, r5, r7)) = parse_claude_limits(&data, 1000.0) else {
            panic!("usage expected")
        };
        assert_eq!((five, r5.as_str()), (13, "3600s"));
        let left = 500.0 + WEEK - 1000.0;
        assert_eq!((seven, r7), (0, format!("{left}s")), "next weekly boundary, still moving");
        let Ok(Value::Usage(_, _, _, later)) = parse_claude_limits(&data, 1000.0 + 3600.0) else {
            panic!("usage expected")
        };
        assert_eq!(later, format!("{}s", left - 3600.0), "the countdown runs without new readings");
        let Ok(Value::Usage(_, _, _, two_weeks)) = parse_claude_limits(&data, 500.0 + WEEK + 10.0)
        else {
            panic!("usage expected")
        };
        assert_eq!(two_weeks, format!("{}s", WEEK - 10.0), "a missed boundary rolls on a week");
        let mut lapsed = data.clone();
        lapsed["five_hour"]["resets_at"] = serde_json::json!(900.0);
        let Ok(Value::Usage(_, _, r5, _)) = parse_claude_limits(&lapsed, 1000.0) else {
            panic!("usage expected")
        };
        assert_eq!(r5, "not started", "the 5h window waits for the next reply");
        let mut partial = data;
        partial["seven_day"] = serde_json::Value::Null;
        let Ok(Value::Usage(_, _, _, r7)) = parse_claude_limits(&partial, 1000.0) else {
            panic!("partial usage expected");
        };
        assert_eq!(r7, "not started", "no window yet: unused, not unavailable");
        assert!(parse_claude_limits(&serde_json::json!({"observed_at": 1.0}), 1000.0).is_err());
        let bad = serde_json::json!({"five_hour": {"used_percentage": "x", "resets_at": 2000.0}});
        assert!(parse_claude_limits(&bad, 1000.0).is_err());
    }

    #[test]
    fn both_gemini_and_argon_pools_produce_primary_and_argon_7d() {
        let response = serde_json::json!({"command": {"data": {"groups": [
            {"name": "Gemini Models", "buckets": [
                {"window": "weekly", "remaining_fraction": 0.74, "reset_time": "2099-01-02T00:00:00Z"},
                {"window": "5h", "remaining_fraction": 0.82, "reset_time": "2099-01-01T00:00:00Z"}
            ]},
            {"name": "Gemini 4 Argon", "buckets": [
                {"window": "weekly", "remaining_fraction": 0.78, "reset_time": "2099-01-03T00:00:00Z"}
            ]}
        ]}}});
        let (usage, argon) = parse_agy_pools(&response, 1000.0).unwrap();
        let Value::Usage(five, seven, r5, r7) = usage else {
            panic!("expected usage");
        };
        assert_eq!((five, seven), (18, 26));
        assert!(r5.ends_with('s'));
        assert!(r7.ends_with('s'));
        let (argon_pct, argon_reset) = argon.expect("argon 7d expected");
        assert_eq!(argon_pct, 22);
        assert!(argon_reset.ends_with('s'));
    }

    #[test]
    fn argon_only_quota_has_no_five_hour_window() {
        let response = serde_json::json!({"command": {"data": {"groups": [
            {"name": "Gemini 4 Argon", "buckets": [
                {"window": "weekly", "remaining_fraction": 0.7, "reset_time": "2099-01-01T00:00:00Z"}
            ]}
        ]}}});
        let (usage, argon) = parse_agy_pools(&response, 1000.0).unwrap();
        let Value::Usage(five, seven, r5, r7) = usage else {
            panic!("expected usage");
        };
        assert_eq!((five, seven, r5.as_str()), (0, 30, NO_WINDOW));
        assert_eq!(shown_reset(&r5, "5h"), "");
        assert_eq!(pace_pct(&r5, "5h", 0.0), None);
        assert!(r7.ends_with('s'));
        assert!(argon.is_none());
    }

    #[test]
    fn gemini_fallback_keeps_its_five_hour_window() {
        let response = serde_json::json!({"command": {"data": {"groups": [
            {"name": "Gemini Models", "buckets": [
                {"window": "weekly", "remaining_fraction": 1.0},
                {"window": "5h", "remaining_fraction": 0.8, "reset_time": "2099-01-01T00:00:00Z"}
            ]}
        ]}}});
        let (usage, argon) = parse_agy_pools(&response, 1000.0).unwrap();
        let Value::Usage(five, _, r5, _) = usage else {
            panic!("expected usage");
        };
        assert_eq!(five, 20);
        assert_ne!(r5, NO_WINDOW);
        assert!(argon.is_none());
    }

    #[test]
    fn parse_duration_ignores_milliseconds_and_handles_overnight_workweek_spans() {
        assert_eq!(parse_duration("500ms"), None);
        assert_eq!(parse_duration("4h36m"), Some(4.0 * 3600.0 + 36.0 * 60.0));
        assert_eq!(
            hours_span(Some(&toml::Value::String("7-25".into())), "9-18", "work_hours").unwrap(),
            (7, 25)
        );
        assert_eq!(
            hours_span(Some(&toml::Value::String("22-6".into())), "9-18", "work_hours").unwrap(),
            (22, 30)
        );
        assert!(hours_span(Some(&toml::Value::String("5-5".into())), "9-18", "work_hours").is_err());
    }

    #[test]
    fn reset_text_formats_ten_plus_days_cleanly() {
        assert_eq!(reset_text("10d5h"), "10d05h");
        assert_eq!(reset_text("0m"), "0m");
    }

    #[test]
    fn audit_hardening_guards_pace_loop_negatives_rollover_countdowns_and_codex_retries() {
        assert_eq!(parse_duration("-5m"), None);
        assert_eq!(parse_duration("4h-5m"), None);
        assert!(hours_span(Some(&toml::Value::String("24-6".into())), "9-18", "work_hours").is_err());

        let dup_opts = Opts("providers = ['claude', 'claude']".parse().unwrap());
        assert!(AiUsage::new(dup_opts).is_err());

        let zero_end = serde_json::json!({
            "seven_day": {"used_percentage": 10.0, "resets_at": 0.0}
        });
        assert!(parse_claude_limits(&zero_end, 1000.0).is_err());

        let ww = WorkWeek::new(&Opts(Default::default())).unwrap();
        assert_eq!(ww.pace(f64::NAN, 3600.0), 0.0);
        assert_eq!(ww.pace(1_700_000_000.0, f64::INFINITY), 0.0);
        assert_eq!(ww.pace(1_700_000_000.0, -10.0), 100.0);
        assert_eq!(ww.pace(1_700_000_000.0, WEEK * 10.0), 0.0);

        assert_eq!(format_expiry_caption(59.0 * 60.0), "59m");
        assert_eq!(format_expiry_caption(59.0 * 60.0 + 1.0), "1h");
        assert_eq!(format_expiry_caption(23.0 * 3600.0), "23h");
        assert_eq!(format_expiry_caption(23.0 * 3600.0 + 1.0), "1d");

        let usage = AiUsage::new(Opts("providers = ['codex']".parse().unwrap())).unwrap();
        usage.sample();
        {
            let mut state = usage.state.lock().unwrap();
            state.preview_elapsed = Some(120.0);
            let live = usage.remaining_reset(&state, "codex", "1h17m");
            assert_eq!(shown_reset(&live, "5h"), "1h15m");
            assert_eq!(usage.remaining_reset(&state, "codex", "not started").as_ref(), "not started");
        }

        // Failed Codex detail poll must retry details=true on the next poll, and reconcile on mismatch.
        let retry_usage = AiUsage::new(Opts("providers = ['codex']".parse().unwrap())).unwrap();
        refresh_codex(&retry_usage, |_, details| {
            assert!(details);
            Err("RpcError".into())
        });
        refresh_codex(&retry_usage, |_, details| {
            assert!(details, "failed detail poll must retry details=true");
            Ok(CodexReading {
                usage: Value::Usage(10, 20, "4h00m".into(), "6d00h".into()),
                credits: Some(1),
                inventory: Some(ResetInventory {
                    observed_at: now(),
                    grants: vec![ResetGrant {
                        count: 1,
                        expires_at: Some(now() + 3600.0),
                    }],
                }),
            })
        });
        // Credit count jumped 1 -> 2 without inline inventory: marks reset_tried stale for next poll.
        refresh_codex(&retry_usage, |_, details| {
            assert!(!details);
            Ok(CodexReading {
                usage: Value::Usage(10, 20, "4h00m".into(), "6d00h".into()),
                credits: Some(2),
                inventory: None,
            })
        });
        assert!(!retry_usage.state.lock().unwrap().reset_tried.contains_key("codex"));
        refresh_codex(&retry_usage, |_, details| {
            assert!(details, "count mismatch must trigger expiry reconciliation");
            Ok(CodexReading {
                usage: Value::Usage(10, 20, "4h00m".into(), "6d00h".into()),
                credits: Some(2),
                inventory: Some(ResetInventory {
                    observed_at: now(),
                    grants: vec![ResetGrant {
                        count: 2,
                        expires_at: Some(now() + 3600.0),
                    }],
                }),
            })
        });
    }
}
