//! 5-hour / 7-day usage limits for Claude, Codex and Antigravity (Gemini).

use std::any::Any;
use std::collections::HashMap;
use std::sync::Mutex;

use chrono::{Datelike, NaiveDateTime, TimeDelta, Timelike};

use crate::img::Rgb;
use crate::theme::{self, D, bold, pct_text, px, pyround, regular, size_of};
use crate::util::{from_ts, local_ts, mono, now, run};
use crate::widget::{Opts, Widget, interval};

/// (name, label, command, brand color): the same CLIs the Omarchy bar widgets use.
const PROVIDERS: [(&str, &str, &str, Rgb); 3] = [
    ("claude", "Claude", "claude-usage", [222, 115, 86]),
    ("codex", "Codex", "codex-usage", [116, 170, 156]),
    ("agy", "Antigravity", "agy", [80, 140, 245]), // Gemini models' shared quota
];
const FORMAT: &str = "{5h_pct}|{7d_pct}|{5h_reset}|{7d_reset}";
const WEEK: f64 = 7.0 * 86400.0;

fn provider(p: &str) -> (&'static str, &'static str, &'static str, Rgb) {
    *PROVIDERS
        .iter()
        .find(|x| x.0 == p)
        .expect("validated provider")
}

/// Seconds between fetches where a provider's CLI is slow to start (agy takes ~4 s).
fn fetch_every(p: &str) -> f64 {
    if p == "agy" { 300.0 } else { 0.0 }
}

fn window_secs(window: &str) -> f64 {
    if window == "5h" { 5.0 * 3600.0 } else { WEEK }
}

/// '4h36m' / '6d04h' / '12m' -> seconds.
pub fn parse_duration(text: &str) -> Option<f64> {
    let b = text.as_bytes();
    let (mut i, mut total, mut found) = (0, 0.0, false);
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j < b.len() && b[j].is_ascii_digit() {
            j += 1;
        }
        let unit = match b.get(j) {
            Some(b'd') => 86400.0,
            Some(b'h') => 3600.0,
            Some(b'm') => 60.0,
            Some(b's') => 1.0,
            _ => {
                i = j;
                continue;
            }
        };
        total += text[i..j].parse::<f64>().unwrap_or(0.0) * unit;
        found = true;
        i = j + 1;
    }
    found.then_some(total)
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
    if start > 24 || end > 24 {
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
        let end = now + remaining;
        let start = end - WEEK;
        let (mut done, mut total) = (0.0, 0.0);
        let mut at = start;
        while at < end {
            // local-time hour chunks, weighted at their midpoints (DST-safe)
            let local = from_ts(at);
            let hour = local.date().and_hms_opt(local.hour(), 0, 0).unwrap() + TimeDelta::hours(1);
            let mut nxt = end.min(local_ts(&hour));
            if nxt <= at {
                nxt = at + 3600.0;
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

struct State {
    data: HashMap<String, Value>,
    fetched: HashMap<String, f64>,
    tried: HashMap<String, f64>,
    updated_at: HashMap<String, f64>,
    errors: HashMap<String, String>,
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

/// Antigravity's `/usage`, answered in print mode without a model turn or quota. Its Gemini
/// group (Flash and Pro share one quota) has a 5-hour and a weekly bucket, each a remaining
/// fraction and a reset time; the Claude/GPT group is ignored.
fn fetch_agy(cmd: &str) -> Result<Value, String> {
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
    let groups = key(key(key(&v, "command")?, "data")?, "groups")?
        .as_array()
        .ok_or("TypeError")?;
    let group = groups
        .iter()
        .find(|g| {
            g.get("name")
                .map(|n| {
                    n.as_str()
                        .map(String::from)
                        .unwrap_or_else(|| n.to_string())
                })
                .unwrap_or_default()
                .starts_with("Gemini")
        })
        .ok_or("StopIteration")?;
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
        }
        .clamp(0.0, 1.0);
        let reset = if left >= 1.0 {
            "not started".to_string() // an untouched window's reset just trails the clock
        } else {
            let at = key(b, "reset_time")?.as_str().ok_or("AttributeError")?;
            let ends = chrono::DateTime::parse_from_rfc3339(at).map_err(|_| "ValueError")?;
            let ends = ends.timestamp() as f64 + ends.timestamp_subsec_micros() as f64 / 1e6;
            format!("{}s", ((ends - now()) as i64).max(0))
        };
        found.insert(win, (pyround(100.0 * (1.0 - left)) as i64, reset));
    }
    let (five, r5) = found.get("5h").cloned().ok_or("KeyError")?;
    let (seven, r7) = found.get("7d").cloned().ok_or("KeyError")?;
    Ok(Value::Usage(five, seven, r5, r7))
}

fn fetch(cmd: &str) -> Result<Value, String> {
    let out = run_cli(
        cmd,
        &["--waybar", "--show-5h", "--format", FORMAT],
        None,
        None,
    )?;
    let v: serde_json::Value = serde_json::from_str(&out).map_err(json_err)?;
    let text = key(&v, "text")?.as_str().ok_or("AttributeError")?;
    let parts: Vec<&str> = text.split('|').collect();
    let [five, seven, r5, r7] = parts[..] else {
        return Err("ValueError".into());
    };
    let int = |s: &str| {
        s.trim()
            .parse::<i64>()
            .map_err(|_| "ValueError".to_string())
    };
    Ok(Value::Usage(int(five)?, int(seven)?, r5.into(), r7.into()))
}

impl AiUsage {
    pub fn new(opts: Opts) -> Result<AiUsage, String> {
        let interval = interval(&opts, 60.0)?;
        let names: Vec<&str> = PROVIDERS.iter().map(|p| p.0).collect();
        let err = || format!("providers must be a nonempty list of: {}", names.join(", "));
        let providers: Vec<String> = match opts.get("providers") {
            None => names.iter().map(|s| s.to_string()).collect(),
            Some(toml::Value::Array(a)) if !a.is_empty() => a
                .iter()
                .map(|v| {
                    v.as_str()
                        .filter(|s| names.contains(s))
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
                data,
                fetched: HashMap::new(),
                tried: HashMap::new(),
                updated_at: HashMap::new(),
                errors: HashMap::new(),
                preview_now: None,
                preview_elapsed: None,
            }),
        })
    }

    /// resets = "soon": the countdown only matters within 1 h (5h window) or 1 day (7d).
    fn show_reset(reset: &str, window: &str) -> bool {
        parse_duration(reset).is_some_and(|r| r <= if window == "5h" { 3600.0 } else { 86400.0 })
    }

    fn freshness_text(&self, s: &State, p: &str) -> Option<String> {
        let updated = *s.updated_at.get(p)?;
        let now = s.preview_now.unwrap_or_else(now);
        let age = (now - updated).max(0.0);
        if s.errors.contains_key(p) || age >= 2.0 * self.interval.max(fetch_every(p)) {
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

    fn pct_color(d: &D, pct: i64, pace: Option<f64>) -> Rgb {
        let ahead = pace.is_some_and(|p| pct as f64 > p + 5.0);
        if pct >= 80 {
            d.t.red
        } else if ahead {
            d.t.yellow
        } else {
            d.t.text
        }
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
                if !soon_mode || Self::show_reset(reset, win) {
                    d.text_right(
                        reset_right,
                        cy - size_of(reset_f) * 0.62,
                        &shown_reset(reset, win),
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

    /// Per provider: logo with "5h 43%   7d 31%" over the bars, then a thick 5h bar and a
    /// thin 7d bar, each with its reset countdown in a right-hand column. The bars share one
    /// width (one scale, so the pace ticks line up) and fill the rest of the card.
    fn draw_stacked(&self, d: &mut D, s: &State, w: f64, h: f64, y: f64) {
        let (f, small) = (bold(22.0), regular(17.0));
        let logo = 24.0;
        let pad = d.t.pad as f64;
        let (text, muted, card) = (d.t.text, d.t.muted, d.t.card);
        let right = w - pad;
        let bw = right - small.length("6d23h") - 12.0 - pad;
        let (_, y0, _, y1) = f.bbox("0%");
        let (_, sy0, _, sy1) = small.bbox("0");
        // left-aligned header text centred on cy; returns its end
        let label = |d: &mut D, x: f64, cy: f64, t: &str, fill: Rgb| -> f64 {
            d.text(x, cy - (y0 + y1) / 2.0, t, &f, fill);
            x + f.length(t)
        };
        let n = self.providers.len();
        let block = (h - 2.0 * y) / n as f64;
        let mut rows = None;
        if d.t.margin.is_some() {
            // per provider: header (logo), the 5h bar, the 7d bar with its reset text; 6 px
            // apart, the spare height between providers, the first and last on the margins
            let heights = vec![(logo as f64).max(y1 - y0), 16.0, 8f64.max(sy1 - sy0)];
            let groups = vec![heights.clone(); n];
            let tops = theme::spread(pad, h - pad, &groups, Some(6.0), 2.0, None);
            rows = Some(
                tops.iter()
                    .map(|g| {
                        g.iter()
                            .zip(&heights)
                            .map(|(top, hh)| *top as f64 + hh / 2.0)
                            .collect::<Vec<f64>>()
                    })
                    .collect::<Vec<_>>(),
            );
        }
        for (i, p) in self.providers.iter().enumerate() {
            let color = provider(p).3;
            let top = y + i as f64 * block;
            let (head, row5, row7) = match &rows {
                Some(r) => (r[i][0], r[i][1], r[i][2]),
                None => (top + block * 0.22, top + block * 0.56, top + block * 0.82), // row centres
            };
            d.icon(pad, px(head - logo / 2.0) as f64, p, logo as i32, 1.0);
            let x = pad + logo + 12.0;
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
            // moves, in plain text: the bars and their pace ticks show how usage is tracking.
            let (space, pct_w) = (f.length(" "), f.length("99%"));
            let ty = head - (y0 + y1) / 2.0;
            let end5 = label(d, x, head, "5h", muted) + space + pct_w;
            d.text_right(end5, ty, &pct_text(*five as f64), &f, text);
            let end7 = pad + bw;
            label(d, end7 - pct_w - space - f.length("7d"), head, "7d", muted);
            d.text_right(end7, ty, &pct_text(*seven as f64), &f, text);
            for (win, cy, bh, pct, pace, reset) in [
                ("5h", row5, 16.0, *five, pace5, r5),
                ("7d", row7, 8.0, *seven, pace7, r7),
            ] {
                let by = px(cy - bh / 2.0) as f64;
                d.bar(pad, by, bw, bh, pct as f64, Some(color), 1.0);
                if win == "7d" && self.session_pct != 0.0 && bw * self.session_pct / 100.0 >= 2.0 {
                    // Skip notches too close to distinguish on this bar.
                    for k in 1..(100.0 / self.session_pct).ceil() as i64 {
                        let nx = pad + pyround(bw * k as f64 * self.session_pct / 100.0);
                        d.line(&[(nx, by), (nx, by + bh - 1.0)], card, 1);
                    }
                }
                if let Some(pace) = pace {
                    // usage target at this point in the window
                    let mx = pyround(pad + bw * pace / 100.0);
                    d.rectangle(mx - 1.0, by - 2.0, mx, by + bh + 1.0, text);
                }
                // an unused window hasn't started its clock: show the full span it will get
                if not_started(reset)
                    || self.opts.str_or("resets", "always") != "soon"
                    || Self::show_reset(reset, win)
                {
                    d.text_right(
                        right,
                        cy - (sy0 + sy1) / 2.0,
                        &shown_reset(reset, win),
                        &small,
                        muted,
                    );
                }
            }
            if self.freshness_text(s, p).is_some() {
                d.stale_mark(pad + logo - 12.0, (px(head - logo / 2.0) - 6) as f64, 18.0);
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
            d.bar(82.0, y + 5.0, 177.0, bar_h, pct as f64, Some(color), 1.0);
            let pace = self.pace(s, p, reset, label);
            if let Some(pace) = pace {
                let mx = pyround(82.0 + 177.0 * pace / 100.0);
                d.rectangle(mx - 1.0, y + 1.0, mx, y + bar_h + 9.0, text);
            }
            let c = Self::pct_color(d, pct, pace);
            d.text_right(w - 77.0, y - 2.0, &format!("{pct}%"), &bold(17.0), c);
            if self.opts.str_or("resets", "always") != "soon" || Self::show_reset(reset, label) {
                d.text_right(
                    w - 13.0,
                    y,
                    &shown_reset(reset, label),
                    &regular(12.0),
                    muted,
                );
            }
        }
        if let Some(age) = self.freshness_text(s, p) {
            d.text(82.0, h - 17.0, &age, &regular(11.0), yellow);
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
        for p in &self.providers {
            {
                let mut s = self.state.lock().unwrap();
                if s.tried.get(p).is_some_and(|t| mono() - t < fetch_every(p)) {
                    continue;
                }
                s.tried.insert(p.clone(), mono()); // failures wait out fetch_every too
            }
            let cmd = provider(p).2;
            let result = if p == "agy" {
                fetch_agy(cmd)
            } else {
                fetch(cmd)
            };
            let mut s = self.state.lock().unwrap();
            match result {
                Ok(v) => {
                    s.data.insert(p.clone(), v);
                    s.fetched.insert(p.clone(), mono());
                    s.updated_at.insert(p.clone(), now());
                    s.errors.remove(p);
                }
                Err(e) => {
                    // keep the last good value visible on transient failures
                    if !matches!(s.data.get(p), Some(Value::Usage(..))) {
                        s.data.insert(p.clone(), Value::Text(format!("error: {e}")));
                    }
                    s.errors.insert(p.clone(), e);
                }
            }
        }
    }

    fn sample(&self) {
        let mut s = self.state.lock().unwrap();
        let examples = [
            ("claude", 43, 31, "2h42m", "4d06h"),
            ("codex", 26, 54, "1h17m", "2d12h"),
            ("agy", 18, 22, "3h12m", "5d02h"),
        ];
        let at = crate::sample::now();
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
                d.bar(bx, ry + 8.0, bw, 14.0, pct as f64, Some(color), 1.0);
                let pace = self.pace(&s, p, reset, win);
                if let Some(pace) = pace {
                    // usage target at this point in the window
                    let mx = pyround(bx + bw * pace / 100.0);
                    d.rectangle(mx - 1.0, ry + 3.0, mx, ry + 26.0, text);
                }
                let c = Self::pct_color(d, pct, pace);
                d.text_right(pct_right, ry, &pct_text(pct as f64), &fb, c);
                if !soon_mode {
                    d.text_right(w - pad, ry, &shown_reset(reset, win), &f, muted);
                } else if Self::show_reset(reset, win) {
                    d.text_right(
                        bx + bw,
                        ry + 22.0,
                        &format!("resets {}", reset_text(reset)),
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
