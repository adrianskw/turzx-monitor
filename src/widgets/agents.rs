//! Active Claude Code / Codex / Antigravity sessions and token burn (data from agentlog).

use std::any::Any;
use std::f64::consts::PI;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::agentlog::{self, MAX_RATE_MINUTES, Session};
use crate::img::Rgb;
use crate::text::Font;
use crate::theme::{
    self, D, WEIGHTS, blend, bold, duration_text, fit_text, font, human_count, pct_text, px,
    regular, size_of, spread,
};
use crate::util;
use crate::widget::{Opts, Widget, interval};
use crate::widgets::burn::{FIRE, SIGMA, minutes};

const DOT: &str = "\u{f444}";
const BELL: &str = "\u{F009E}"; // nf-md-bell_ring
/// The largest logo of the one- and two-session blocks (it spans the name and model lines).
const BIG_ICON: i32 = 56;
const CONTEXT_BAR_W: f64 = 48.0; // `context_bar`: fill bar width on single rows

fn claude_settings() -> PathBuf {
    // autoCompactWindow: Claude's usable context
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".claude/settings.json")
}

/// Short forms for the detail line; others fit as logged.
fn effort_text(effort: &str) -> &str {
    if effort == "medium" { "med" } else { effort }
}

/// Context size in whole thousands (60K, 170K); a decimal only from a million (1.0M).
fn context_text(n: i64) -> String {
    if n == 0 {
        return "—".into();
    }
    if n >= 999_500 {
        return human_count(n as f64);
    }
    format!("{:.0}K", n as f64 / 1e3)
}

/// Return at most `n` leading elements (`n <= 0` returns empty).
fn head<T>(v: &[T], n: i64) -> &[T] {
    let end = n.max(0).min(v.len() as i64) as usize;
    &v[..end]
}

/// Digits' ink (top, bottom) relative to the drawing origin.
fn ink(f: &Font) -> (f64, f64) {
    theme::ink(f, "0")
}

fn model_name(s: &Session) -> &str {
    let m = s.model.strip_prefix("claude-").unwrap_or(&s.model);
    if m.is_empty() { "?" } else { m }
}

/// The model as the phone and watch show it, without the vendor: "Opus 5.5", "6.6 Astra",
/// "4 Hydrogen", "3.8 Flash". The phone feed keeps the id (`model_name`) and labels it itself.
fn model_label(s: &Session) -> String {
    let m = model_name(s);
    let words = |text: &str| {
        text.split('-')
            .filter(|w| !w.is_empty())
            .map(|w| {
                let mut c = w.chars();
                c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    // Claude: "opus-5-5" or "opus-5-5-20260101" or "opus-4-20250514" -> "Opus 5.5" / "Opus 4"
    let base_model = m
        .strip_suffix("[1m]")
        .or_else(|| m.strip_suffix("[1M]"))
        .unwrap_or(m);
    let parts: Vec<&str> = base_model.split('-').collect();
    let digits = |p: &str| !p.is_empty() && p.bytes().all(|c| c.is_ascii_digit());
    if !parts.is_empty() && matches!(parts[0], "opus" | "sonnet" | "haiku") {
        if parts.len() == 2 && digits(parts[1]) {
            return format!("{} {}", words(parts[0]), parts[1]);
        }
        if parts.len() >= 3
            && digits(parts[1])
            && digits(parts[2])
            && parts[2].len() != 8
            && (parts.len() == 3 || (parts.len() == 4 && parts[3].len() == 8 && digits(parts[3])))
        {
            return format!("{} {}.{}", words(parts[0]), parts[1], parts[2]);
        }
        if parts.len() == 3 && digits(parts[1]) && parts[2].len() == 8 && digits(parts[2]) {
            return format!("{} {}", words(parts[0]), parts[1]);
        }
    }
    match ["gpt-", "gemini-"]
        .iter()
        .find_map(|p| base_model.strip_prefix(p))
    {
        Some(rest) => words(rest),
        None => base_model.into(),
    }
}

/// Antigravity's orchestrator mode is marked with a fork: Octicons' repo-forked in the Nerd Font
/// (the phone and watch draw the same shape from a vector).
const FORK: &str = "\u{f402}";

/// The UI font sized so the fork stands as tall as `f`'s capitals.
fn fork_font(f: &Font) -> Arc<Font> {
    let (_, top, _, bottom) = f.bbox(FORK);
    let (cap_top, cap_bottom) = theme::ink(f, "H");
    let scale = if bottom > top { (cap_bottom - cap_top) / (bottom - top) } else { 1.0 };
    font(size_of(f) * scale, "regular")
}

/// The dot between the model and its effort: a bullet a little larger than the text's, centred on
/// the lowercase letters (JetBrains Mono's is small; the phone and watch set Roboto's smaller).
const EFFORT_DOT: &str = "\u{2022}";

/// What follows the model, as on the phone and watch: the fork for Antigravity's orchestrator
/// mode, then the dot and the effort ("4 Neon ⑂ • high", "Opus 5.5 • high").
struct Tail {
    fork: Option<Arc<Font>>,
    effort: String,
    dot: Arc<Font>,
}

impl Tail {
    fn of(s: &Session, f: &Font) -> Tail {
        Tail {
            fork: s.orchestrator.then(|| fork_font(f)),
            effort: effort_text(&s.effort).into(),
            dot: font(size_of(f) * 1.1, "regular"),
        }
    }

    /// The space before the fork and either side of the dot: less than a monospace cell.
    fn gap(f: &Font) -> f64 {
        f.length(" ") * 0.5
    }

    /// Ink extents of `text` in `f`, left to right.
    fn ink_x(f: &Font, text: &str) -> (f64, f64) {
        let (x0, _, x1, _) = f.bbox(text);
        (x0, x1)
    }

    fn width(&self, f: &Font) -> f64 {
        let gap = Self::gap(f);
        let mut w = 0.0;
        if let Some(fork) = &self.fork {
            let (x0, x1) = Self::ink_x(fork, FORK);
            w += gap + (x1 - x0);
        }
        if !self.effort.is_empty() {
            let (x0, x1) = Self::ink_x(&self.dot, EFFORT_DOT);
            w += gap + (x1 - x0) + gap + f.length(&self.effort);
        }
        w
    }

    /// Draws from `x` (the model's end) on the baseline at `y`.
    fn draw(&self, d: &mut D, x: f64, y: f64, f: &Font, dot: Rgb, effort_color: Rgb) {
        let gap = Self::gap(f);
        let mut x = x;
        let (cap_top, _) = theme::ink(f, "H");
        if let Some(fork) = &self.fork {
            // stands on the baseline, its left ink a gap after the model
            let (x0, top, x1, _) = fork.bbox(FORK);
            d.text(x + gap - x0, y + cap_top - top, FORK, fork, effort_color);
            x += gap + (x1 - x0);
        }
        if !self.effort.is_empty() {
            // the smaller bullet keeps the text bullet's centre
            let (x0, x1) = Self::ink_x(&self.dot, EFFORT_DOT);
            let (t0, t1) = theme::ink(f, EFFORT_DOT);
            let (b0, b1) = theme::ink(&self.dot, EFFORT_DOT);
            d.text(x + gap - x0, y + (t0 + t1) / 2.0 - (b0 + b1) / 2.0, EFFORT_DOT, &self.dot, dot);
            d.text(x + gap + (x1 - x0) + gap, y, &self.effort, f, effort_color);
        }
    }
}

/// Returns the Claude Remote Control bridge id if well-formed and safe to place in a URL path.
fn claude_bridge_id(agent: &Session) -> Option<&str> {
    (agent.tool == "claude")
        .then_some(agent.bridge_session_id.as_deref())
        .flatten()
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 128
                && id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AgentFeedState {
    pub(crate) waiting: Vec<PathBuf>,
    pub(crate) states: Vec<(PathBuf, &'static str)>,
    pub(crate) bridges: Vec<(PathBuf, String)>,
}

#[derive(Default)]
struct State {
    rate: f64,
    total_today: i64,
    cache_hit: Option<f64>,
    active: Vec<Session>,
    observed_at: Option<f64>,
    preview_now: Option<f64>,
    solo_since: Option<f64>, // when the session count last became one
}

pub struct Agents {
    opts: Opts,
    interval: f64,
    active_minutes: f64,
    working_seconds: f64,
    rate_minutes: f64,
    detail_rows: i64,
    claude_window: Option<i64>, // None: "auto"
    name_weight: String,
    sleepy: bool, // no sessions: the tool icons doze, z's drifting up
    nudge: bool,  // one session (`grow`): a vine creeps along under it
    nudge_minutes: f64,
    pulse: f64,
    frame_interval: Option<f64>,
    settings: Mutex<(Option<i128>, Option<i64>, f64)>, // (mtime_ns, autoCompactWindow, next_retry_mono)
    history_sources: Mutex<Vec<(String, Arc<dyn Widget>)>>,
    state: Mutex<State>,
}

impl Agents {
    pub(crate) fn phone_state(&self) -> AgentFeedState {
        let s = self.state.lock().unwrap();
        let now = self.now(&s);
        let mut waiting = Vec::new();
        let mut states = Vec::with_capacity(s.active.len());
        let mut bridges = Vec::new();
        for agent in &s.active {
            let status = if self.session_waiting(&s, agent) {
                waiting.push(agent.path.clone());
                "possibly_waiting"
            } else if now - agent.mtime >= self.working_seconds {
                "idle"
            } else {
                "working"
            };
            states.push((agent.path.clone(), status));
            if let Some(id) = claude_bridge_id(agent) {
                bridges.push((agent.path.clone(), id.to_owned()));
            }
        }
        waiting.sort();
        states.sort();
        bridges.sort();
        AgentFeedState {
            waiting,
            states,
            bridges,
        }
    }

    pub(crate) fn phone_agents(&self) -> serde_json::Value {
        use serde_json::json;

        let s = self.state.lock().unwrap();
        let now = self.now(&s);
        let home = std::env::var("HOME").unwrap_or_default();
        let mut sessions = Vec::new();
        let mut working = 0;
        let mut waiting = Vec::new();
        let mut idle = 0;
        for agent in &s.active {
            let (status, since) = if self.session_waiting(&s, agent) {
                waiting.push(&agent.path);
                ("possibly_waiting", agent.mtime)
            } else if now - agent.mtime >= self.working_seconds {
                idle += 1;
                ("idle", agent.mtime)
            } else {
                working += 1;
                (
                    "working",
                    if agent.turn_start > 0.0 {
                        agent.turn_start
                    } else {
                        agent.mtime
                    },
                )
            };
            if sessions.len() >= 50 {
                continue;
            }
            let context = (agent.context > 0).then_some(agent.context);
            let context_pct = context
                .zip(self.context_window(agent))
                .map(|(used, window)| {
                    ((100.0 * used as f64 / window as f64)
                        .clamp(0.0, 100.0)
                        .round()) as u8
                });
            let model = model_name(agent);
            let model = (model.len() <= 64
                && model
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b" ._+-[]".contains(&c)))
            .then_some(model);
            let effort = effort_text(&agent.effort);
            let effort = matches!(
                effort,
                "none" | "minimal" | "low" | "med" | "high" | "xhigh" | "max" | "ultra"
            )
            .then_some(effort);
            // Use the same label as the display. A session started in the home directory
            // without a title has no useful project label.
            let topic = if agent.title.is_empty() && Path::new(&agent.cwd) == Path::new(&home) {
                None
            } else {
                let label = agent.label();
                (label != "?").then(|| {
                    label
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .filter(|c| !c.is_control())
                        .take(96)
                        .collect::<String>()
                })
            };
            let remote_id = agent.codex_thread_id().or_else(|| claude_bridge_id(agent));
            sessions.push(json!({
                "tool": agent.tool,
                "topic": topic,
                "status": status,
                "since": since,
                "model": model,
                "effort": effort,
                "orchestrator": agent.orchestrator,
                "context_tokens": context,
                "context_percent": context_pct,
                "remote_id": remote_id,
            }));
        }
        // Give the phone a stable per-process identity for the waiting set, even when two
        // sessions share a label or fall beyond the row limit. Keep session paths on the desktop.
        use std::hash::{BuildHasher, RandomState};
        static WAITING_HASH: std::sync::OnceLock<RandomState> = std::sync::OnceLock::new();
        waiting.sort_unstable();
        let waiting_key = (!waiting.is_empty()).then(|| {
            format!("{:016x}", WAITING_HASH.get_or_init(RandomState::new).hash_one(&waiting))
        });
        json!({
            "observed_at": s.observed_at,
            "stale": s.observed_at.is_none_or(|at| now - at > 60.0f64.max(3.0 * self.interval)),
            "session_count": s.active.len(),
            "working": working,
            "possibly_waiting": waiting.len(),
            "waiting_key": waiting_key,
            "idle": idle,
            "sessions": sessions,
        })
    }

    pub fn new(opts: Opts) -> Result<Agents, String> {
        let active_minutes = minutes(&opts, "active_minutes", 30.0);
        let rate_minutes = minutes(&opts, "rate_minutes", 5.0);
        let working_seconds = opts
            .try_num("working_seconds", 60.0)
            .ok()
            .filter(|v| v.is_finite() && *v >= 0.0);
        let (Some(active_minutes), Some(rate_minutes), Some(working_seconds)) =
            (active_minutes, rate_minutes, working_seconds)
        else {
            return Err(format!(
                "active_minutes and rate_minutes must be between 0 and {MAX_RATE_MINUTES}; working_seconds cannot be negative"
            ));
        };
        let detail_rows = match opts.get("detail_rows") {
            None => 0,
            Some(toml::Value::Integer(n)) if *n >= 0 => *n,
            Some(_) => return Err("detail_rows must be a nonnegative integer".into()),
        };
        if matches!(opts.get("row_height"), Some(v) if !matches!(v, toml::Value::Integer(n) if *n > 0))
        {
            return Err("row_height must be a positive integer".into());
        }
        if matches!(opts.get("max_rows"), Some(v) if !matches!(v, toml::Value::Integer(n) if *n > 0))
        {
            return Err("max_rows must be a positive integer".into());
        }
        // "auto": Claude Code's autoCompactWindow from ~/.claude/settings.json (compaction
        // fires there, so that is the usable window), else 1M
        let claude_window = match opts.get("claude_window") {
            None => None,
            Some(toml::Value::String(s)) if s == "auto" => None,
            Some(toml::Value::Integer(n)) if *n > 0 => Some(*n),
            Some(_) => return Err(r#"claude_window must be "auto" or a positive integer"#.into()),
        };
        let name_weight = match opts.get("name_weight") {
            None => "regular".to_string(),
            Some(toml::Value::String(s)) if WEIGHTS.contains(&s.as_str()) => s.clone(),
            Some(_) => {
                return Err(format!(
                    "name_weight must be one of: {}",
                    WEIGHTS.join(", ")
                ));
            }
        };
        let nudge_minutes = opts
            .try_num("nudge_minutes", 30.0)
            .ok()
            .filter(|v| v.is_finite() && *v > 0.0);
        let nudge_minutes =
            nudge_minutes.ok_or("nudge_minutes must be a positive finite number")?;
        let (sleepy, nudge) = (opts.truthy("sleepy", false), opts.truthy("nudge", false));
        let (mut pulse, mut frame_interval) = (10.0, None);
        if opts.is("status", "dot") || opts.truthy("waiting", false) || sleepy || nudge {
            // The working dot and waiting bell breathe every `pulse` seconds,
            // redrawn every `pulse_step` seconds (a tiny region, so cheap to send).
            let positive = |name: &str, default: f64| -> Result<f64, String> {
                let err = || format!("{name} must be a positive finite number");
                if matches!(opts.get(name), Some(toml::Value::Boolean(_))) {
                    return Err(err());
                }
                opts.try_num(name, default)
                    .ok()
                    .filter(|v| v.is_finite() && *v > 0.0)
                    .ok_or_else(err)
            };
            pulse = positive("pulse", 10.0)?;
            frame_interval = Some(positive("pulse_step", 1.0)?);
        }
        Ok(Agents {
            interval: interval(&opts, 5.0)?,
            opts,
            active_minutes,
            working_seconds,
            rate_minutes,
            detail_rows,
            claude_window,
            name_weight,
            sleepy,
            nudge,
            nudge_minutes,
            pulse,
            frame_interval,
            settings: Mutex::new((None, None, 0.0)),
            history_sources: Mutex::new(Vec::new()),
            state: Mutex::new(State::default()),
        })
    }

    /// Use the CPU/GPU widgets' already collected samples for the dense view.
    pub fn bind_history_sources(&self, sources: &[(String, Arc<dyn Widget>)]) {
        *self.history_sources.lock().unwrap() = sources.to_vec();
    }

    fn now(&self, st: &State) -> f64 {
        st.preview_now.unwrap_or_else(util::now)
    }

    fn status_text(&self) -> &'static str {
        if self.opts.is("status", "dot") {
            "59m"
        } else {
            "working"
        }
    }

    /// Right-aligned status: pulsing dot while working, else idle age. With `time_colors`,
    /// the dot goes green -> yellow -> red with how long the job has run, and the idle timer
    /// does the same with how long the session has sat idle.
    fn status(&self, d: &mut D, st: &State, right: f64, y: f64, s: &Session, f: &Font) {
        let now = self.now(st);
        let idle = now - s.mtime;
        let ramp = self.opts.truthy("time_colors", false);
        let t = d.t.clone();
        if self.waiting(st, s) {
            // stopped on a permission prompt or question: bell + wait time
            let timer = duration_text(idle);
            let timer = timer.trim();
            d.text_right(right, y, timer, f, t.magenta);
            let (y0, y1) = ink(f);
            let bx = px(size_of(f) * 0.8) as f64; // sized by its ink: the glyph overhangs its advance
            let fill = blend(t.card, t.magenta, self.pulse_level(now));
            d.glyph_icon(
                right - f.length(timer) - 6.0 - bx,
                y + (y0 + y1) / 2.0,
                BELL,
                bx,
                Some(fill),
                false,
            );
        } else if idle >= self.working_seconds {
            let color = if ramp {
                self.time_color(&t, idle)
            } else {
                t.muted
            };
            d.text_right(right, y, &duration_text(idle), f, color);
        } else if self.opts.is("status", "dot") {
            let running = if s.turn_start != 0.0 {
                now - s.turn_start
            } else {
                0.0
            };
            let color = blend(
                t.card,
                if ramp {
                    self.time_color(&t, running)
                } else {
                    t.green
                },
                self.pulse_level(now),
            );
            // centre the dot on the middle character of the 3-char idle timer column ("12m")
            let cx = right - f.length("59m") / 2.0;
            let (x0, _, x1, _) = f.bbox(DOT);
            d.text(cx - (x0 + x1) / 2.0, y, DOT, f, color);
        } else {
            d.text_right(right, y, "working", f, t.green);
        }
    }

    /// True when the session needs you: its turn is open and stalled on a tool call with no
    /// result. A question or plan approval counts at once; any other call after `working_seconds`
    /// of silence (a permission prompt, or a long-running command, which the logs can't tell
    /// apart). Pending subagents are work, not waiting.
    fn session_waiting(&self, st: &State, s: &Session) -> bool {
        if !s.turn_open || s.pending.is_empty() {
            return false;
        }
        let names = || s.pending.iter().map(|(_, name)| name.as_str());
        if names().any(|n| n == "AskUserQuestion" || n == "ExitPlanMode") {
            return true;
        }
        if names().all(|n| n == "Task" || n == "Agent") {
            return false;
        }
        self.now(st) - s.mtime >= self.working_seconds
    }

    /// Desktop card waiting indicator: honors the layout's `waiting` option.
    fn waiting(&self, st: &State, s: &Session) -> bool {
        self.opts.truthy("waiting", false) && self.session_waiting(st, s)
    }

    /// Width to reserve for the timer, plus the bell when this session waits.
    fn status_width(&self, st: &State, s: &Session, f: &Font) -> f64 {
        let base = f.length(self.status_text());
        if !self.waiting(st, s) {
            return base;
        }
        let timer = duration_text(self.now(st) - s.mtime);
        base.max(f.length(timer.trim()) + px(size_of(f) * 0.8) as f64 + 6.0)
    }

    fn max_status_width(&self, st: &State, shown: &[Session], f: &Font, default: f64) -> f64 {
        shown
            .iter()
            .map(|s| self.status_width(st, s, f))
            .fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))))
            .unwrap_or(default)
    }

    fn draw_stats_top(&self, d: &mut D, st: &State, y: f64, w: f64, h: f64) {
        let t = d.t.clone();
        let pad = t.pad as f64;
        let (big, small) = (bold(30.0), bold(18.0));
        // headline: burn rate (left) and today's total (right)
        let rate = human_count(st.rate);
        d.text(pad, y - 2.0, &rate, &big, t.text);
        d.text(
            pad + big.length(&rate) + 6.0,
            y + 10.0,
            "tok/min",
            &small,
            t.muted,
        );
        let total = human_count(st.total_today as f64);
        d.text_right(w - pad, y - 2.0, &total, &big, t.text);
        d.text_right(
            w - pad - big.length(&total) - 6.0,
            y + 10.0,
            "today",
            &small,
            t.muted,
        );

        let rows = (((h - y - 50.0) / 32.0).floor() as i64).max(1);
        let f = regular(20.0);
        if st.active.is_empty() {
            d.text(pad, y + 50.0, "no active agents", &f, t.muted);
            return;
        }
        let shown = if st.active.len() as i64 <= rows {
            head(&st.active, rows)
        } else {
            head(&st.active, rows - 1)
        };
        let state_w = self.max_status_width(st, shown, &f, f.length(self.status_text()));
        for (i, s) in shown.iter().enumerate() {
            let ry = y + 48.0 + i as f64 * 32.0;
            d.icon(pad, px(ry) as f64, &s.tool, 24, 1.0);
            self.status(d, st, w - pad, ry, s, &f);
            let tok_right = w - pad - state_w - 12.0;
            d.text_right(tok_right, ry, &human_count(s.today as f64), &f, t.muted);
            let name_room = tok_right - f.length("999.9M") - 10.0 - (pad + 32.0);
            d.text(
                pad + 32.0,
                ry,
                &fit_text(&s.label(), &f, name_room),
                &f,
                t.text,
            );
        }
        if shown.len() < st.active.len() {
            let more = format!("+{} more", st.active.len() - shown.len());
            d.text(
                pad + 32.0,
                y + 48.0 + shown.len() as f64 * 32.0,
                &more,
                &f,
                t.muted,
            );
        }
    }

    /// Burn rate and today's total stacked in a narrow left column; the session list gets
    /// the rest.
    fn draw_stats_left(&self, d: &mut D, st: &State, y: f64, w: f64, h: f64) {
        let t = d.t.clone();
        let pad = t.pad as f64;
        let (big, icon_f) = (bold(30.0), regular(26.0));
        let col_w = big.length("999.9K") + 34.0;
        let mid = h / 2.0;
        for (glyph, value, color, cy) in [
            (FIRE, st.rate, t.orange, mid - 38.0),
            (SIGMA, st.total_today as f64, t.magenta, mid + 4.0),
        ] {
            d.text(pad, cy + 2.0, glyph, &icon_f, color);
            d.text_right(pad + col_w, cy, &human_count(value), &big, t.text);
        }
        self.draw_list(d, st, pad + col_w + 18.0, y, w, h);
    }

    /// One session per two-line row: project name over its tokens today.
    /// rows = "single": one line per session (full-width name, tokens and status on the right).
    fn draw_list(&self, d: &mut D, st: &State, left: f64, y: f64, w: f64, h: f64) {
        if self.opts.is("rows", "single") {
            self.draw_list_single(d, st, left, y, w, h);
            return;
        }
        let t = d.t.clone();
        let pad = t.pad as f64;
        let mid = h / 2.0;
        let (name_f, sub_f) = (bold(18.0), regular(14.0));
        let rings = self.opts.truthy("cache_ring", false);
        let row_h = 36.0;
        let rows = (((h - 2.0 * y + 4.0) / row_h).floor() as i64).max(1);
        if st.active.is_empty() {
            d.text(
                left,
                mid - 12.0,
                "no active agents",
                &regular(20.0),
                t.muted,
            );
            return;
        }
        let shown = if st.active.len() as i64 <= rows {
            head(&st.active, rows)
        } else {
            head(&st.active, rows - 1)
        };
        let status_w = self.max_status_width(st, shown, &name_f, name_f.length(self.status_text()));
        for (i, s) in shown.iter().enumerate() {
            let ry = y + i as f64 * row_h;
            d.icon(left, px(ry + 4.0) as f64, &s.tool, 26, 1.0);
            self.status(d, st, w - pad, ry + 4.0, s, &name_f);
            let text_x = left + 34.0;
            let mut right = w - pad - status_w - 10.0;
            if rings {
                // today's cache hit rate for this session
                d.ring(
                    right - 11.0,
                    ry + 16.0,
                    11.0,
                    4.0,
                    s.cache_hit(),
                    t.cache_color(s.cache_hit()),
                );
                right -= 32.0;
            }
            let room = right - text_x;
            d.text(
                text_x,
                ry - 1.0,
                &fit_text(&s.label(), &name_f, room),
                &name_f,
                t.text,
            );
            d.text(
                text_x,
                ry + 20.0,
                &human_count(s.today as f64),
                &sub_f,
                t.muted,
            );
        }
        if shown.len() < st.active.len() {
            let more = format!("+{} more", st.active.len() - shown.len());
            d.text(
                left + 34.0,
                y + shown.len() as f64 * row_h + 4.0,
                &more,
                &regular(18.0),
                t.muted,
            );
        }
    }

    /// Full-width one-line session list with a compact burn header.
    fn draw_dense(&self, d: &mut D, st: &State, w: f64, h: f64) {
        let t = d.t.clone();
        let pad = t.pad as f64;
        let rings = self.opts.truthy("cache_ring", false);
        let (big, small) = (bold(25.0), regular(13.0));
        d.text(pad, 7.0, FIRE, &regular(25.0), t.orange);
        let rate = human_count(st.rate);
        d.text(44.0, 7.0, &rate, &big, t.text);
        let unit_x = 44.0 + big.length(&rate) + 7.0;
        d.text(unit_x, 17.0, "/min", &small, t.muted);
        let ring_x = unit_x + small.length("/min") + 70.0;
        if rings {
            d.ring(
                ring_x,
                23.0,
                10.0,
                3.0,
                st.cache_hit,
                t.cache_color(st.cache_hit),
            );
        }
        let sigma_x = ring_x + 22.0;
        d.text(sigma_x, 7.0, SIGMA, &regular(25.0), t.magenta);
        d.text(
            sigma_x + 30.0,
            7.0,
            &human_count(st.total_today as f64),
            &big,
            t.text,
        );
        d.text_right(
            w - pad,
            16.0,
            &format!("{} sessions", st.active.len()),
            &regular(14.0),
            t.muted,
        );
        d.line(&[(pad, 45.0), (w - pad, 45.0)], t.track, 1);

        let capacity = (((h - 52.0) / 22.0).floor() as i64).max(1);
        let shown = if st.active.len() as i64 <= capacity {
            head(&st.active, capacity)
        } else {
            head(&st.active, capacity - 1)
        };
        let (name_f, token_f, state_f) = (bold(18.0), regular(16.0), regular(15.0));
        let status_w = self.max_status_width(st, shown, &state_f, 0.0);
        // Existing spacing leaves 69 px beside a cache ring, or 117 px beside tokens.
        let status_extra = (status_w - if rings { 69.0 } else { 117.0 }).max(0.0);
        for (i, s) in shown.iter().enumerate() {
            let y = 49.0 + i as f64 * 22.0;
            d.icon(15.0, y + 1.0, &s.tool, 19, 1.0);
            let name = fit_text(&s.label(), &name_f, w - 255.0 - status_extra);
            d.text(43.0, y, &name, &name_f, t.text);
            d.text_right(
                w - 141.0 - status_extra,
                y,
                &human_count(s.today as f64),
                &token_f,
                t.muted,
            );
            if rings {
                d.ring(
                    w - 101.0 - status_extra,
                    y + 10.0,
                    8.0,
                    3.0,
                    s.cache_hit(),
                    t.cache_color(s.cache_hit()),
                );
            }
            self.status(d, st, w - pad, y, s, &state_f);
        }
        if shown.len() < st.active.len() {
            let more = format!("+{} more", st.active.len() - shown.len());
            d.text(
                43.0,
                49.0 + shown.len() as f64 * 22.0,
                &more,
                &regular(16.0),
                t.muted,
            );
        }
        if self.opts.truthy("show_history", false) && st.active.len() <= 3 {
            self.draw_dense_history(d, w as i32, h);
        }
    }

    /// Fill spare session space with the existing CPU/GPU histories.
    fn draw_dense_history(&self, d: &mut D, w: i32, h: f64) {
        let sources = self.history_sources.lock().unwrap().clone();
        if sources.is_empty() {
            return;
        }
        let t = d.t.clone();
        let pad = t.pad as f64;
        let top = h - 86.0;
        let half = (w / 2) as f64;
        d.line(&[(pad, top), (w as f64 - pad, top)], t.track, 1);
        d.line(&[(half, top + 5.0), (half, h - 12.0)], t.track, 1);
        for (kind, left, color) in [("cpu", 16.0, t.accent), ("gpu", half + 16.0, t.magenta)] {
            let Some((_, source)) = sources.iter().rev().find(|(k, _)| k == kind) else {
                continue;
            };
            d.text(
                left,
                top + 4.0,
                &format!("{} · 60s", kind.to_uppercase()),
                &bold(13.0),
                t.muted,
            );
            let values = source.history().unwrap_or_default();
            d.sparkline(
                left,
                top + 27.0,
                half - 32.0,
                43.0,
                &values,
                100.0,
                Some(color),
                true,
            );
        }
    }

    /// Green, fading to yellow by `time_warn` minutes (10) and to red by `time_crit` (20).
    fn time_color(&self, t: &theme::Theme, seconds: f64) -> Rgb {
        let o = &self.opts;
        t.ramp(
            seconds / 60.0,
            o.num("time_warn", 10.0),
            o.num("time_crit", 20.0),
            Some(t.green),
            Some(0.0),
        )
    }

    /// Name color by context size: normal, then yellow, then red as the context grows.
    /// Uses % of the window when it is known (logged by Codex; Claude's autoCompactWindow
    /// or `claude_window`), else token counts.
    fn context_color(&self, t: &theme::Theme, s: &Session) -> Rgb {
        let o = &self.opts;
        match self.context_window(s) {
            Some(window) => {
                let pct = 100.0 * s.context as f64 / window as f64;
                t.ramp(
                    pct,
                    o.num("context_warn_pct", 60.0),
                    o.num("context_crit_pct", 85.0),
                    None,
                    None,
                )
            }
            None => t.ramp(
                s.context as f64,
                o.num("context_warn", 200_000.0),
                o.num("context_crit", 400_000.0),
                None,
                None,
            ),
        }
    }

    /// Claude's context window when configured: `claude_window`, else Claude Code's
    /// autoCompactWindow setting (re-read when the settings file changes).
    fn known_claude_window(&self) -> Option<i64> {
        if self.claude_window.is_some() {
            return self.claude_window;
        }
        let now_mono = util::mono();
        let mut cached = self.settings.lock().unwrap();
        if now_mono < cached.2 {
            return cached.1;
        }
        let path = claude_settings();
        let read = || -> Option<(i128, Option<i64>)> {
            let m = std::fs::metadata(&path).ok()?;
            let mtime = m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128;
            if Some(mtime) == cached.0 {
                return Some((mtime, cached.1));
            }
            let text = std::fs::read_to_string(&path).ok()?;
            let value: serde_json::Value = serde_json::from_str(&text).ok()?;
            let window = value
                .as_object()?
                .get("autoCompactWindow")
                .and_then(|v| v.as_i64())
                .filter(|v| *v > 0);
            Some((mtime, window))
        };
        *cached = match read() {
            Some((mtime, window)) => (Some(mtime), window, now_mono + 5.0),
            None => (None, None, now_mono + 5.0),
        };
        cached.1
    }

    /// Every `pulse_step` while a dot or bell is on screen; otherwise only when an idle
    /// timer next ticks over ('1m' -> '2m', '1h' -> '2h'), and at least once a minute.
    fn nudging(&self) -> bool {
        self.nudge && self.opts.truthy("grow", false) && self.opts.is("rows", "single")
    }

    /// No sessions (`sleepy`): Claude, Codex and agy doze in a row, each breathing out of
    /// step, with z's drifting up and fading off to their upper right.
    fn draw_sleeping(&self, d: &mut D, st: &State, w: f64, h: f64) {
        let t = d.t.clone();
        let now = self.now(st);
        let (size, step) = (44.0, 104.0);
        let cap_f = regular(17.0);
        let (c0, c1) = ink(&cap_f);
        let block = 40.0 + size + 16.0 + (c1 - c0); // z's, icons, caption
        let top = (h - block) / 2.0 + 40.0;
        let x0 = (w - (2.0 * step + size)) / 2.0;
        for (i, tool) in ["claude", "codex", "agy"].into_iter().enumerate() {
            let i = i as f64;
            let ix = x0 + i * step;
            let breath = 0.5 + 0.5 * (2.0 * PI * (now / 8.0 + i / 3.0)).cos();
            d.icon(ix, top, tool, size as i32, 0.3 + 0.25 * breath);
            for p in 0..2 {
                // two z's per icon, half a cycle apart
                let age = ((now + 2.0 * i) / 6.0 + p as f64 / 2.0).rem_euclid(1.0);
                let zf = bold(px(12.0 + 10.0 * age) as f64);
                let color = blend(t.card, t.text, 0.8 * (PI * age).sin());
                d.text(
                    ix + size * 0.8 + 14.0 * age,
                    top - 2.0 - 40.0 * age,
                    "z",
                    &zf,
                    color,
                );
            }
        }
        let caption = "no agents running";
        d.text(
            (w - cap_f.length(caption)) / 2.0,
            top + size + 16.0 - c0,
            caption,
            &cap_f,
            t.muted,
        );
    }

    /// One session (`nudge`): a vine creeps from the left for as long as only one agent runs,
    /// reaching the caption after `nudge_minutes`. Its leaves sway; past that it's overgrown:
    /// the leaves yellow and the caption, in yellow, says how long it has been solo.
    fn draw_vine(&self, d: &mut D, st: &State, left: f64, right: f64, top: f64, height: f64) {
        let t = d.t.clone();
        let now = self.now(st);
        let solo = (now - st.solo_since.unwrap_or(now)).max(0.0);
        let grown = solo / (self.nudge_minutes * 60.0);
        let cap_f = regular(17.0);
        let (c0, c1) = ink(&cap_f);
        let cy = top + height / 2.0;
        let (caption, cap_color) = if grown >= 1.0 {
            (format!("{} solo", duration_text(solo)), t.yellow)
        } else {
            let c = if grown < 0.25 {
                "just one agent"
            } else if grown < 0.5 {
                "room for more"
            } else {
                "spin up another?"
            };
            (c.to_string(), t.muted)
        };
        d.text_right(right, cy - (c0 + c1) / 2.0, &caption, &cap_f, cap_color);
        let cap_w = cap_f.length(&caption).max(cap_f.length("spin up another?"));
        let end = right - cap_w - 16.0;
        let span = (end - left - 14.0).max(0.0);
        let length = 14.0 + span * grown.min(1.0);
        let leaf = blend(t.green, t.yellow, (grown - 1.0).clamp(0.0, 1.0)); // yellows over its 2nd stint
        let stem = blend(t.card, leaf, 0.7);
        let wave = |x: f64| cy + 3.0 * ((x - left) / 17.0).sin();
        let (l0, l1) = (left as i64, (left + length) as i64);
        let pts: Vec<(f64, f64)> = (l0..=l1)
            .step_by(2)
            .map(|x| (x as f64, wave(x as f64)))
            .collect();
        d.line(&pts, stem, 3);
        for (i, x) in (l0 + 16..l1 - 6).step_by(24).enumerate() {
            let side = if i % 2 == 1 { -1.0 } else { 1.0 }; // alternate above (1) and below the stem
            let sway = 0.25 * (2.0 * PI * now / 4.0 + i as f64 * 1.3).sin();
            let a: f64 = 0.9 + sway; // tilted forward off the stem, up or down
            let (ux, uy) = (a.cos(), -side * a.sin());
            let (nx, ny) = (-uy, ux);
            let (bx, by) = (x as f64, wave(x as f64));
            let pts = [
                (bx, by),
                (bx + 7.0 * ux + 4.0 * nx, by + 7.0 * uy + 4.0 * ny),
                (bx + 15.0 * ux, by + 15.0 * uy),
                (bx + 7.0 * ux - 4.0 * nx, by + 7.0 * uy - 4.0 * ny),
            ];
            d.polygon(&pts, leaf);
        }
        let tip = left + length;
        d.ellipse(
            tip - 3.0,
            wave(tip) - 3.0,
            tip + 3.0,
            wave(tip) + 3.0,
            blend(leaf, t.text, 0.4),
        );
    }

    fn pulse_level(&self, now: f64) -> f64 {
        let phase = now.rem_euclid(self.pulse) / self.pulse;
        0.3 + 0.7 * (0.5 + 0.5 * (2.0 * PI * phase).cos()) // 1 -> 0.3 -> 1
    }

    fn context_window(&self, s: &Session) -> Option<i64> {
        match s.window {
            Some(w) if w > 0 => Some(w),
            _ if s.tool == "claude" => self.known_claude_window(),
            _ => None,
        }
    }

    /// Context window: logged by Codex; Claude doesn't log it, so autoCompactWindow or
    /// `claude_window`, else 1M.
    fn window(&self, s: &Session) -> i64 {
        self.context_window(s).unwrap_or(1_000_000)
    }

    /// Context fill, % of the window.
    fn fill(&self, s: &Session) -> f64 {
        (100.0 * s.context as f64 / self.window(s) as f64).clamp(0.0, 100.0)
    }

    /// Few sessions (<= `detail_rows`): two lines each. Name + status, then model, a
    /// context-fill bar and context tokens. Names follow `context_colors` when enabled.
    #[allow(clippy::too_many_arguments)]
    fn draw_detailed(&self, d: &mut D, st: &State, left: f64, y: f64, w: f64, h: f64, k: f64) {
        let t = d.t.clone();
        let pad = t.pad as f64;
        let n = st.active.len();
        let slot = ((h - 2.0 * y) / n as f64).min(90.0 * k);
        // Five detail rows keep a readable 20 px name in this card's 48 px slots.
        let name_size = px(23.0 * k).min(px(slot * (if n == 5 { 0.42 } else { 0.36 }))) as f64;
        let content = name_size + 29.0 * k; // name line to the bottom of the detail line
        let gap = ((slot - content) / 2.0).max(2.0); // centred in its slot: few sessions spread out
        let name_f = font(name_size, &self.name_weight);
        let small = regular(16.0 * k);
        let count_f = bold(px(20.0 * k) as f64); // context tokens, larger than the model line
        let status_right = w - pad;
        let model_w = small.length("4 Hydrogen Y · xhigh"); // longest expected model + effort
        let num_w = count_f.length("999K");
        let bar_h = px(8.0 * k) as f64;
        let (n0, n1) = ink(&name_f);
        let (s0, s1) = ink(&small);
        let (c0, c1) = ink(&count_f);
        let lines = vec![n1 - n0, (s1 - s0).max(c1 - c0).max(bar_h)]; // ink heights: name line, detail line
        let tops = t
            .margin
            .map(|_| spread(pad, h - pad, &vec![lines.clone(); n], None, 2.0, Some(12.0)));
        // the logo spans both lines, from the name's top to the detail line's bottom
        let span = match &tops {
            Some(tops) => tops[0][1] as f64 + lines[1] - tops[0][0] as f64,
            None => name_size + 21.0 * k + lines[1] / 2.0 - n0,
        };
        let icon = px(span).max(1);
        let text_x = left + icon as f64 + px(12.0 * k) as f64;
        for (i, s) in st.active.iter().enumerate() {
            let ry = match &tops {
                Some(tops) => {
                    let ry = tops[i][0] as f64 - n0;
                    let mid = (tops[i][0] as f64 + tops[i][1] as f64 + lines[1]) / 2.0;
                    d.icon(left, px(mid - icon as f64 / 2.0) as f64, &s.tool, icon, 1.0);
                    ry
                }
                None => {
                    let ry = y + i as f64 * slot + gap;
                    d.icon(left, px(ry + n0) as f64, &s.tool, icon, 1.0);
                    ry
                }
            };
            self.status(d, st, status_right, ry, s, &name_f);
            let name_right = status_right - self.status_width(st, s, &name_f) - 12.0;
            let name_color = if self.opts.truthy("context_colors", false) {
                self.context_color(&t, s)
            } else {
                t.text
            };
            d.text(
                text_x,
                ry,
                &fit_text(&s.label(), &name_f, name_right - text_x),
                &name_f,
                name_color,
            );
            // detail line centre
            let cy = match &tops {
                Some(tops) => tops[i][1] as f64 + lines[1] / 2.0,
                None => ry + name_size + 21.0 * k,
            };
            let ty = cy - (s0 + s1) / 2.0;
            // left to right: model + effort under the name, context tokens in a column after
            // the longest model, then the fill bar out to the right edge
            let tail = Tail::of(s, &small);
            let model = fit_text(&model_label(s), &small, model_w - tail.width(&small));
            let model_right = text_x + model_w;
            let (model_ink, effort_ink, brand) = vendor_colors(&t, &s.tool);
            d.text(text_x, ty, &model, &small, model_ink);
            // effort a step brighter than the model so it stands apart
            tail.draw(d, text_x + small.length(&model), ty, &small, model_ink, effort_ink);
            let count_right = model_right + 14.0 + num_w;
            let count_y = cy - (c0 + c1) / 2.0;
            d.text_right(count_right, count_y, &context_text(s.context), &count_f, t.text);
            let bar_left = count_right + 12.0;
            if s.context != 0 {
                // unknown (agy doesn't report it): no empty bar
                d.bar(
                    bar_left,
                    px(cy - bar_h / 2.0) as f64,
                    status_right - bar_left,
                    bar_h,
                    self.fill(s),
                    Some(brand),
                    1.0,
                );
            }
        }
    }

    /// One or two sessions (`grow`): each gets a large block (see draw_big); two share the
    /// card, a size down. One alone gets the `nudge` vine under it. `inset` widens the right
    /// margin beyond the rows' (without a [display] margin); status, % and bar end together.
    /// With a margin, the lines run from the top margin to the bottom one, evenly spaced
    /// (two sessions: twice the gap between them).
    #[allow(clippy::too_many_arguments)]
    fn draw_hero(&self, d: &mut D, st: &State, left: f64, y: f64, w: f64, h: f64, inset: f64) {
        let pad = d.t.pad as f64;
        let right = w - pad - inset;
        let n = st.active.len().min(2);
        let k = if n == 1 { 1.0 } else { 0.8 };
        let heights = self.big_heights(k);
        let vine = self.nudging() && n == 1;
        let vine_h = 26.0;
        if d.t.margin.is_some() {
            let groups = if n == 1 {
                let mut g = heights.to_vec();
                if vine {
                    g.push(vine_h);
                }
                vec![g]
            } else {
                vec![heights.to_vec(); 2]
            };
            let tops = spread(pad, h - pad, &groups, None, 2.0, None);
            if vine {
                let span = tops[0][1] as f64 + heights[1] - tops[0][0] as f64;
                let vine_x = Self::big_text_x(left, span, k);
                self.draw_vine(d, st, vine_x, right, tops[0][3] as f64, vine_h);
            }
            for (s, g) in st.active[..n].iter().zip(&tops) {
                let g: Vec<f64> = g[..3].iter().map(|v| *v as f64).collect();
                self.draw_big(d, st, s, left, right, k, &g);
            }
            return;
        }
        let mut bottom = h - y;
        if n == 1 {
            let vine_y = if vine {
                // the vine's row, last
                let gap = (h - 2.0 * y - vine_h) / 5.0; // as if a fourth line of the block
                let vy = bottom - gap - vine_h;
                bottom = vy;
                Some(vy)
            } else {
                None
            };
            let block_tops = even(y, bottom, &heights);
            if let Some(vy) = vine_y {
                let span = block_tops[1] + heights[1] - block_tops[0];
                let vine_x = Self::big_text_x(left, span, k);
                self.draw_vine(d, st, vine_x, right, vy, vine_h);
            }
            self.draw_big(
                d,
                st,
                &st.active[0],
                left,
                right,
                k,
                &block_tops,
            );
            return;
        }
        let half = (bottom - y) / 2.0;
        for (i, s) in st.active[..2].iter().enumerate() {
            let i = i as f64;
            self.draw_big(
                d,
                st,
                s,
                left,
                right,
                k,
                &even(y + i * half, y + (i + 1.0) * half, &heights),
            );
        }
    }

    fn big_text_x(left: f64, span: f64, k: f64) -> f64 {
        left + (px(span).clamp(1, BIG_ICON) + px(14.0 * k)) as f64
    }

    /// (name, mid, mid bold, bar, bar gap) for draw_big at scale k.
    fn big_fonts(&self, k: f64) -> (Arc<Font>, Arc<Font>, Arc<Font>, f64, f64) {
        (
            font(px(30.0 * k) as f64, &self.name_weight),
            regular(px(21.0 * k) as f64),
            bold(px(21.0 * k) as f64),
            px(14.0 * k) as f64,
            px(10.0 * k) as f64,
        )
    }

    /// Ink heights of draw_big's lines: name, model, context + bar.
    fn big_heights(&self, k: f64) -> [f64; 3] {
        let (name_f, mid_f, _, bar_h, bar_gap) = self.big_fonts(k);
        let (n0, n1) = ink(&name_f);
        let (m0, m1) = ink(&mid_f);
        [n1 - n0, m1 - m0, m1 - m0 + bar_gap + bar_h]
    }

    /// A large name and status, the model and effort, then its context as "60K of 258K",
    /// the fill % and a bar on a line of its own, the lines' ink starting at `tops`. `k`
    /// scales it (1: one session).
    #[allow(clippy::too_many_arguments)]
    fn draw_big(
        &self,
        d: &mut D,
        st: &State,
        s: &Session,
        left: f64,
        right: f64,
        k: f64,
        tops: &[f64],
    ) {
        let t = d.t.clone();
        let (name_f, mid_f, mid_b, bar_h, bar_gap) = self.big_fonts(k);
        let (n0, _) = ink(&name_f);
        let (m0, m1) = ink(&mid_f);
        let (model_ink, effort_ink, brand) = vendor_colors(&t, &s.tool);
        // line 1: name and status, the logo spanning it and the model line
        let ny = tops[0] - n0;
        let span = tops[1] + (m1 - m0) - tops[0];
        let icon = px(span).clamp(1, BIG_ICON);
        d.icon(left, px(tops[0] + (span - icon as f64) / 2.0) as f64, &s.tool, icon, 1.0);
        self.status(d, st, right, ny, s, &name_f);
        let text_x = Self::big_text_x(left, span, k);
        let name_right = right - self.status_width(st, s, &name_f) - 14.0;
        let name_color = if self.opts.truthy("context_colors", false) {
            self.context_color(&t, s)
        } else {
            t.text
        };
        d.text(
            text_x,
            ny,
            &fit_text(&s.label(), &name_f, name_right - text_x),
            &name_f,
            name_color,
        );
        // line 2: model, then effort a step brighter
        let top = tops[1];
        let tail = Tail::of(s, &mid_f);
        let model = fit_text(&model_label(s), &mid_f, right - text_x - tail.width(&mid_f));
        d.text(text_x, top - m0, &model, &mid_f, model_ink);
        tail.draw(d, text_x + mid_f.length(&model), top - m0, &mid_f, model_ink, effort_ink);
        // line 3: context used of the window, fill % at the right, the bar under both
        let top = tops[2];
        if s.context == 0 {
            // unknown (agy doesn't report it)
            d.text(text_x, top - m0, "context —", &mid_f, t.muted);
            return;
        }
        let used = context_text(s.context);
        d.text(text_x, top - m0, &used, &mid_b, t.text);
        let of = format!(" of {}", context_text(self.window(s)));
        d.text(text_x + mid_b.length(&used), top - m0, &of, &mid_f, t.muted);
        let pct = self.fill(s);
        d.text_right(right, top - m0, &pct_text(pct), &mid_b, t.text);
        d.bar(
            text_x,
            px(top + (m1 - m0) + bar_gap) as f64,
            right - text_x,
            bar_h,
            pct,
            Some(brand),
            1.0,
        );
    }

    fn draw_list_single(&self, d: &mut D, st: &State, left: f64, y: f64, w: f64, h: f64) {
        let t = d.t.clone();
        let pad = t.pad as f64;
        let o = &self.opts;
        let n = st.active.len();
        if n == 0 && self.sleepy {
            self.draw_sleeping(d, st, w, h);
            return;
        }
        if o.truthy("grow", false) && (n == 1 || n == 2) {
            self.draw_hero(
                d,
                st,
                left,
                y,
                w,
                h,
                if t.margin.is_some() { 0.0 } else { 24.0 },
            );
            return;
        }
        let detail_slot = if n == 0 {
            0.0
        } else {
            (h - 2.0 * y) / n as f64
        };
        let min_slot = if self.detail_rows >= 5 && t.margin.is_some() {
            48.0
        } else {
            60.0
        };
        if n > 0 && n as i64 <= self.detail_rows && detail_slot >= min_slot {
            let k = if n == 3 && detail_slot >= 75.0 {
                1.15
            } else {
                1.0
            };
            self.draw_detailed(d, st, left, y, w, h, k);
            return;
        }
        let base_h = o.int("row_height", 28);
        let mut row_h = base_h as f64;
        let name_f = font(px(row_h * 0.64) as f64, &self.name_weight);
        let tok_f = regular(px(row_h * 0.57) as f64);
        let rows = (((h - 2.0 * y + 6.0) / row_h).floor() as i64).max(1);
        if n == 0 {
            d.text(
                left,
                h / 2.0 - 12.0,
                "no active agents",
                &regular(20.0),
                t.muted,
            );
            return;
        }
        let cap = o.int("max_rows", rows).clamp(1, rows); // e.g. 5: at most 5 sessions, or 4 + "+N more"
        let shown = if n as i64 <= cap {
            &st.active[..]
        } else {
            head(&st.active, cap - 1)
        };
        let more_row = (shown.len() < n) as usize;
        if o.truthy("spread", false) {
            // rows share out the card's height
            row_h = row_h.max((h - 2.0 * y + 6.0) / (shown.len() + more_row) as f64);
        }
        let mut row_y: Vec<f64> = (0..=shown.len())
            .map(|i| y + i as f64 * row_h + (row_h - base_h as f64) / 2.0)
            .collect();
        if t.margin.is_some() {
            // first row on the top margin, last on the bottom, even gaps
            let (n0, n1) = ink(&name_f);
            let (top_off, bot_off) = (n0.min(-1.0), n1.max(25.0)); // the icon (-1..25) or the name's digits
            let count = shown.len() + more_row;
            row_y = spread(
                pad,
                h - pad,
                &vec![vec![bot_off - top_off]; count],
                None,
                2.0,
                None,
            )
            .iter()
            .map(|g| g[0] as f64 - top_off)
            .collect();
            row_y.push(*row_y.last().unwrap());
        }
        let status_right = w - pad;
        let status_w = self.max_status_width(st, shown, &name_f, name_f.length(self.status_text()));
        let tok_right = status_right - status_w - 12.0;
        let context = o.truthy("context_bar", false); // context tokens + fill bar mid-row
        let ctx_w = if context {
            tok_f.length("999K") + 8.0 + CONTEXT_BAR_W
        } else {
            0.0
        };
        let tokens = o.truthy("tokens", true); // false: no per-session token column
        let rings = o.truthy("cache_ring", false);
        let ring_x = tok_right
            - if tokens {
                tok_f.length("99.9M") + 18.0
            } else {
                0.0
            };
        let name_right = if rings {
            ring_x - 16.0
        } else {
            tok_right - if tokens { tok_f.length("99.9M") } else { 0.0 }
        } - 10.0;
        let (ctx_right, name_right) = (
            name_right,
            name_right - if context { ctx_w + 12.0 } else { 0.0 },
        );
        for (i, s) in shown.iter().enumerate() {
            let ry = row_y[i];
            d.icon(left, px(ry - 1.0) as f64, &s.tool, 26, 1.0);
            self.status(d, st, status_right, ry, s, &name_f);
            if tokens {
                d.text_right(
                    tok_right,
                    ry + 2.0,
                    &human_count(s.today as f64),
                    &tok_f,
                    t.muted,
                );
            }
            if rings {
                d.ring(
                    ring_x,
                    ry + 12.0,
                    9.0,
                    3.0,
                    s.cache_hit(),
                    t.cache_color(s.cache_hit()),
                );
            }
            let text_x = left + 36.0;
            if context {
                let (y0, y1) = ink(&name_f);
                let cy = ry + (y0 + y1) / 2.0;
                if s.context != 0 {
                    // unknown (agy doesn't report it): no empty bar
                    d.bar(
                        ctx_right - CONTEXT_BAR_W,
                        px(cy - 3.0) as f64,
                        CONTEXT_BAR_W,
                        6.0,
                        self.fill(s),
                        Some(vendor_colors(&t, &s.tool).2),
                        1.0,
                    );
                }
                let (c0, c1) = ink(&tok_f);
                d.text_right(
                    ctx_right - CONTEXT_BAR_W - 8.0,
                    cy - (c0 + c1) / 2.0,
                    &context_text(s.context),
                    &tok_f,
                    t.muted,
                );
            }
            let name_color = if o.truthy("context_colors", false) {
                self.context_color(&t, s)
            } else {
                t.text
            };
            let room = name_right - text_x;
            d.text(
                text_x,
                ry,
                &fit_text(&s.label(), &name_f, room),
                &name_f,
                name_color,
            );
        }
        if shown.len() < n {
            let mut more = format!("+{} more", n - shown.len());
            if o.truthy("total", false) {
                more += &format!(" · {n} agents");
            }
            let ry = row_y[shown.len()];
            let more_x = left + 36.0;
            d.text(more_x, ry, &more, &name_f, t.muted);
            if o.truthy("summary", false) {
                let min_x = more_x + name_f.length(&more) + 12.0;
                self.draw_summary(d, st, status_right, min_x, ry, &name_f);
            }
        }
    }

    /// Right side of the "+N more" row, over all sessions: how many are working (green
    /// dot), then how many run each tool, e.g. "✳ 5  ⌨ 3  ● 2".
    fn draw_summary(&self, d: &mut D, st: &State, right: f64, min_x: f64, y: f64, f: &Font) {
        let t = d.t.clone();
        let now = self.now(st);
        let working = st
            .active
            .iter()
            .filter(|s| !self.waiting(st, s) && now - s.mtime < self.working_seconds)
            .count();
        let mut x = right;
        if working > 0 {
            let n = working.to_string();
            let next_x = x - f.length(&n) - 7.0 - f.length(DOT);
            if next_x < min_x {
                return;
            }
            d.text_right(x, y, &n, f, t.text);
            x -= f.length(&n) + 7.0;
            d.text_right(x, y, DOT, f, t.green);
            x -= f.length(DOT) + 16.0;
        }
        for tool in ["agy", "codex", "claude"] {
            let count = st.active.iter().filter(|s| s.tool == tool).count();
            if count == 0 {
                continue;
            }
            let n = count.to_string();
            let icon_x = x - f.length(&n) - 26.0;
            if icon_x < min_x {
                break;
            }
            d.text_right(x, y, &n, f, t.text);
            x = icon_x;
            d.icon(x, y + 2.0, tool, 20, 1.0);
            x -= 16.0;
        }
    }
}

/// A tool's colors, as on the phone and watch: the model line in secondary text tinted toward
/// its brand color, and the effort and context bar in the brand color itself. Unknown tools
/// keep the plain secondary text and accent.
fn vendor_colors(t: &theme::Theme, tool: &str) -> (Rgb, Rgb, Rgb) {
    match crate::widgets::ai_usage::brand_color(tool) {
        Some(brand) => (blend(t.muted, brand, 0.6), blend(t.text, brand, 0.7), brand),
        None => (t.muted, t.text, t.accent),
    }
}

/// Tops of lines spread from top to bottom, the same gap at the edges and between.
fn even(top: f64, bottom: f64, heights: &[f64]) -> Vec<f64> {
    let gap = (bottom - top - heights.iter().sum::<f64>()) / (heights.len() + 1) as f64;
    let mut y = top + gap;
    heights
        .iter()
        .map(|hh| {
            let out = y;
            y += hh + gap;
            out
        })
        .collect()
}

impl Widget for Agents {
    fn kind(&self) -> &'static str {
        "agents"
    }

    fn interval(&self) -> f64 {
        self.interval
    }

    fn update(&self) {
        let log = agentlog::shared();
        log.refresh();
        let (rate, total_today, cache_hit) = (
            log.rate(self.rate_minutes),
            log.total_today(),
            log.cache_hit(self.rate_minutes),
        );
        let active = log.active(self.active_minutes);
        let mut st = self.state.lock().unwrap();
        (st.rate, st.total_today, st.cache_hit) = (rate, total_today, cache_hit);
        if active.len() != 1 {
            st.solo_since = None;
        } else if st.solo_since.is_none() {
            st.solo_since = Some(util::now());
        }
        st.active = active;
        st.observed_at = Some(util::now());
    }

    fn frame_interval(&self) -> Option<f64> {
        self.frame_interval
    }

    fn next_frame(&self, now: f64) -> f64 {
        let fi = self.frame_interval.unwrap_or(1.0);
        let pulse = ((now / fi).floor() + 1.0) * fi;
        let st = self.state.lock().unwrap();
        let mut wake = now + 60.0;
        if (self.sleepy && st.active.is_empty()) || (self.nudging() && st.active.len() == 1) {
            return pulse;
        }
        for s in &st.active {
            let idle = now - s.mtime;
            if self.waiting(&st, s) || idle < self.working_seconds {
                return pulse;
            }
            let unit = if idle >= 86400.0 {
                86400.0
            } else if idle >= 3600.0 {
                3600.0
            } else {
                60.0
            };
            wake = wake.min(s.mtime + ((idle / unit).floor() + 1.0) * unit);
        }
        wake
    }

    fn sample(&self) {
        let now = crate::sample::now();
        let mut st = self.state.lock().unwrap();
        (st.rate, st.total_today, st.cache_hit) = (18_500.0, 3_400_000, Some(96.0));
        st.preview_now = Some(now);
        st.active.clear();
        // one job running 14 min (dot between yellow and red), idle 3 and 22 min (timer
        // green-yellow and red); contexts span normal -> yellow -> red
        type SampleSession<'a> = (&'a str, &'a str, f64, f64, i64, i64, i64, Option<i64>);
        let sessions: [SampleSession<'_>; 3] = [
            (
                "codex",
                "turzx-5in-display",
                20.0,
                840.0,
                870_000,
                97,
                60_000,
                Some(258_400),
            ),
            (
                "claude",
                "landing-page",
                180.0,
                600.0,
                420_000,
                82,
                170_000,
                None,
            ),
            ("agy", "docs", 1320.0, 300.0, 0, 0, 97_000, Some(128_000)), // agy: context, but no token counts
        ];
        for (tool, name, idle, running, tokens, hit, context, window) in sessions {
            let mut s = Session::new(tool, PathBuf::from("/sample").join(name));
            s.cwd = format!("/sample/{name}");
            s.mtime = now - idle;
            s.turn_start = s.mtime - running;
            s.today = tokens;
            (s.input_total, s.cache_read) = if tokens != 0 {
                (1000, hit * 10)
            } else {
                (0, 0)
            };
            (s.context, s.window) = (context, window);
            s.model = match tool {
                "codex" => "gpt-6.6-astra",
                "agy" => "gemini-4-hydrogen",
                _ => "claude-opus-5-5",
            }
            .into();
            s.orchestrator = tool == "agy"; // shows the fork
            s.effort = match (tool, name) {
                (_, "turzx-5in-display") => "xhigh",
                (_, "landing-page") => "medium",
                _ => "high",
            }
            .into();
            if name == "landing-page" {
                // a /rename; stopped on a permission prompt: shows the bell
                s.title = "checkout redesign".into();
                (s.turn_open, s.pending) = (true, vec![("toolu_1".into(), "Bash".into())]);
            }
            st.active.push(s);
        }
        let count = std::env::var("TURZX_SAMPLE_AGENTS")
            .ok()
            .and_then(|value| value.trim().parse::<usize>().ok())
            .filter(|n| *n <= 12)
            .unwrap_or(3);
        let examples = st.active.clone();
        let extra_names = [
            "backend-refactor",
            "website-review",
            "mobile-widget",
            "forecast-sync",
            "session-inspector",
            "batch-jobs",
            "terminal-bridge",
            "research-notes",
            "release-check",
        ];
        for i in 3..count {
            let mut session = examples[i % 3].clone();
            session.title = extra_names[i - 3].into();
            session.cwd = format!("/sample/{}", session.title);
            st.active.push(session);
        }
        st.active.truncate(count);
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn draw(&self, d: &mut D, w: i32, h: i32) {
        let y = d.card(w, h, None);
        let st = self.state.lock().unwrap();
        let (w, h) = (w as f64, h as f64);
        if self.opts.is("style", "dense") {
            self.draw_dense(d, &st, w, h);
            return;
        }
        match self.opts.str("stats") {
            Some("left") => self.draw_stats_left(d, &st, y, w, h),
            Some("none") => self.draw_list(d, &st, d.t.pad as f64, y, w, h), // burn/today shown elsewhere (the burn widget)
            _ => self.draw_stats_top(d, &st, y, w, h),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_labels_drop_the_vendor() {
        let label = |model: &str| {
            let mut s = Session::new("agy", PathBuf::from("x"));
            s.model = model.into();
            model_label(&s)
        };
        assert_eq!(label("claude-opus-5-5"), "Opus 5.5");
        assert_eq!(label("opus-5-5-20260101"), "Opus 5.5");
        assert_eq!(label("claude-opus-4-20250514"), "Opus 4");
        assert_eq!(label("claude-opus-4-5[1m]"), "Opus 4.5");
        assert_eq!(label("claude-sonnet-4"), "Sonnet 4");
        assert_eq!(label("gpt-6.2-astra[1m]"), "6.2 Astra");
        assert_eq!(label("other-model[1M]"), "other-model");
        assert_eq!(label("gpt-6.2-astra"), "6.2 Astra");
        assert_eq!(label("gemini-4-hydrogen"), "4 Hydrogen");
        assert_eq!(label("gemini-3.8-flash"), "3.8 Flash");
        assert_eq!(label(""), "?");
        assert_eq!(label("other-model"), "other-model");
        assert_eq!(head(&[1, 2, 3], -1), &[] as &[i32]);
        assert_eq!(head(&[1, 2, 3], 2), &[1, 2]);
    }

    fn make_agents(src: &str) -> Agents {
        Agents::new(Opts(toml::from_str(src).unwrap())).unwrap()
    }

    #[test]
    fn session_waiting_distinguishes_questions_subagents_and_stalled_tools() {
        let a = make_agents("working_seconds = 60");
        let now = 1_000.0;
        let mut st = State {
            preview_now: Some(now),
            ..Default::default()
        };

        let mut ask = Session::new("claude", PathBuf::from("/tmp/ask.jsonl"));
        ask.mtime = now;
        ask.turn_open = true;
        ask.pending = vec![("1".into(), "AskUserQuestion".into())];
        assert!(a.session_waiting(&st, &ask));

        let mut plan = ask.clone();
        plan.pending = vec![("2".into(), "ExitPlanMode".into())];
        assert!(a.session_waiting(&st, &plan));

        let mut sub = ask.clone();
        sub.mtime = now - 300.0;
        sub.pending = vec![("3".into(), "Agent".into()), ("4".into(), "Task".into())];
        assert!(!a.session_waiting(&st, &sub));

        let mut bash = ask.clone();
        bash.pending = vec![("5".into(), "Bash".into())];
        bash.mtime = now - 30.0;
        assert!(!a.session_waiting(&st, &bash));
        bash.mtime = now - 60.0;
        assert!(a.session_waiting(&st, &bash));

        bash.turn_open = false;
        assert!(!a.session_waiting(&st, &bash));
        let _ = &mut st;
    }

    #[test]
    fn next_frame_aligns_to_pulse_when_active_and_timer_boundaries_when_idle() {
        let a = make_agents("sleepy = true\nnudge = true\ngrow = true\nrows = \"single\"\nworking_seconds = 60\nwaiting = true");
        // Empty + sleepy -> next 1s pulse
        assert_eq!(a.next_frame(100.25), 101.0);

        {
            let mut s = Session::new("codex", PathBuf::from("/tmp/idle.jsonl"));
            s.mtime = 1000.0;
            let mut st = a.state.lock().unwrap();
            st.active = vec![s.clone(), {
                let mut s2 = s.clone();
                s2.path = PathBuf::from("/tmp/idle2.jsonl");
                s2.mtime = 900.0;
                s2
            }];
        }
        // Working (< 60 s from 1000.0) -> next 1s pulse
        assert_eq!(a.next_frame(1020.4), 1021.0);
        // Idle at 90s (1000+90=1090 -> next minute boundary is 1000 + 120 = 1120) and 3700s (hour boundary)
        {
            let mut st = a.state.lock().unwrap();
            st.active[0].mtime = 1000.0;
            st.active[1].mtime = 1000.0;
        }
        assert_eq!(a.next_frame(1090.0), 1120.0);
        {
            let mut st = a.state.lock().unwrap();
            st.active[0].mtime = 0.0;
            st.active[1].mtime = 0.0;
        }
        assert_eq!(a.next_frame(3700.0), 3760.0);
    }

    #[test]
    fn phone_agents_caps_rows_at_50_while_counting_all_and_redacting_home_cwd() {
        let a = make_agents("claude_window = 200000\nworking_seconds = 60");
        let home = std::env::var("HOME").unwrap_or_default();
        let now = 5000.0;
        let mut sessions = Vec::new();
        for i in 0..55 {
            let mut s = Session::new("claude", PathBuf::from(format!("/tmp/s{i}.jsonl")));
            s.cwd = if i == 0 && !home.is_empty() {
                home.clone()
            } else {
                format!("/work/proj-{i}")
            };
            if i == 1 {
                s.title = "fix\t\x07title".into();
            }
            if i == 54 {
                s.turn_open = true;
                s.pending = vec![("w".into(), "AskUserQuestion".into())];
            }
            s.mtime = now - 10.0;
            sessions.push(s);
        }
        {
            let mut st = a.state.lock().unwrap();
            st.preview_now = Some(now);
            st.observed_at = Some(now);
            st.active = sessions;
        }
        let v1 = a.phone_agents();
        assert_eq!(v1["session_count"], 55);
        assert_eq!(v1["sessions"].as_array().unwrap().len(), 50);
        assert_eq!(v1["possibly_waiting"], 1);
        if !home.is_empty() {
            assert!(v1["sessions"][0]["topic"].is_null());
        }
        assert_eq!(v1["sessions"][1]["topic"], "fix title");
        let key1 = v1["waiting_key"].as_str().unwrap().to_string();

        a.state.lock().unwrap().active[54].path = PathBuf::from("/tmp/s54-moved.jsonl");
        let key2 = a.phone_agents()["waiting_key"].as_str().unwrap().to_string();
        assert_ne!(key1, key2);
    }

    #[test]
    fn phone_agents_exports_valid_codex_and_claude_ids_and_tracks_claude_bridges() {
        let a = make_agents("working_seconds = 60");
        let now = 5000.0;
        let mut claude_bridged = Session::new("claude", PathBuf::from("/tmp/c1.jsonl"));
        claude_bridged.cwd = "/work/app".into();
        claude_bridged.bridge_session_id = Some("session_01Live".into());
        claude_bridged.mtime = now - 5.0;

        let mut claude_unsafe = Session::new("claude", PathBuf::from("/tmp/c2.jsonl"));
        claude_unsafe.cwd = "/work/app2".into();
        claude_unsafe.bridge_session_id = Some("bad/id".into());
        claude_unsafe.mtime = now - 5.0;

        let mut claude_local = Session::new("claude", PathBuf::from("/tmp/c3.jsonl"));
        claude_local.cwd = "/work/app3".into();
        claude_local.mtime = now - 5.0;

        let thread_id = "01900000-1234-7890-abcd-000000000001";
        let mut codex = Session::new(
            "codex",
            PathBuf::from(format!("/tmp/rollout-2026-12-11T19-00-00-{thread_id}.jsonl")),
        );
        codex.cwd = "/work/app4".into();
        codex.bridge_session_id = Some("session_01Ignored".into());
        codex.mtime = now - 5.0;
        let mut invalid_codex = Session::new(
            "codex",
            PathBuf::from("/tmp/rollout-2026-12-11T19-00-00-01900000_1234-7890-abcd-000000000001.jsonl"),
        );
        invalid_codex.mtime = now - 5.0;

        {
            let mut st = a.state.lock().unwrap();
            st.preview_now = Some(now);
            st.observed_at = Some(now);
            st.active = vec![claude_bridged, claude_unsafe, claude_local, codex, invalid_codex];
        }

        let feed = a.phone_agents();
        let rows = feed["sessions"].as_array().unwrap();
        assert_eq!(rows[0]["remote_id"], "session_01Live");
        assert!(rows[1]["remote_id"].is_null());
        assert!(rows[2]["remote_id"].is_null());
        assert_eq!(rows[3]["remote_id"], thread_id);
        assert!(rows[4]["remote_id"].is_null());

        let state = a.phone_state();
        assert_eq!(
            state.bridges,
            vec![(PathBuf::from("/tmp/c1.jsonl"), "session_01Live".into())]
        );
    }

    #[test]
    fn agents_renders_sleepy_hero_vine_detailed_compact_and_dense_history() {
        use crate::img::Image;
        let _g = crate::theme::TEST_FONT_LOCK.lock().unwrap();
        let sleepy = make_agents("sleepy = true\nstats = \"none\"\nrows = \"single\"");
        let mut im = Image::rgb(485, 224, [0, 0, 0]);
        sleepy.draw(&mut D::on(&mut im, false), 485, 224);
        assert!(im.data.iter().any(|&v| v > 0));

        let hero = make_agents("grow = true\nnudge = true\nstats = \"none\"\nrows = \"single\"\ndetail_rows = 5");
        for count in [1, 2, 4, 8] {
            {
                let mut st = hero.state.lock().unwrap();
                st.active.clear();
                st.preview_now = Some(2000.0);
                st.solo_since = (count == 1).then_some(100.0); // overgrown vine (> 30m)
                for i in 0..count {
                    let mut s = Session::new(
                        ["claude", "codex", "agy"][i % 3],
                        PathBuf::from(format!("/tmp/d{i}.jsonl")),
                    );
                    s.title = format!("task {i}");
                    s.model = "claude-opus-4-6".into();
                    s.effort = "high".into();
                    s.orchestrator = i == 0;
                    s.context = 50_000;
                    s.window = Some(200_000);
                    s.mtime = 1990.0;
                    st.active.push(s);
                }
            }
            let mut canvas = Image::rgb(485, 224, [0, 0, 0]);
            hero.draw(&mut D::on(&mut canvas, false), 485, 224);
            assert!(canvas.data.iter().any(|&v| v > 0));
        }

        let dense = make_agents("style = \"dense\"\nshow_history = true");
        let cpu = std::sync::Arc::new(crate::widgets::cpu::Cpu::new(Opts::default()).unwrap());
        let gpu = std::sync::Arc::new(crate::widgets::gpu::Gpu::new(Opts::default(), true).unwrap());
        cpu.sample();
        gpu.sample();
        dense.bind_history_sources(&[("cpu".into(), cpu), ("gpu".into(), gpu)]);
        dense.sample();
        let mut dim = Image::rgb(800, 208, [0, 0, 0]);
        dense.draw(&mut D::on(&mut dim, false), 800, 208);
        assert!(dim.data.iter().any(|&v| v > 0));

        assert!(Agents::new(Opts(toml::from_str("max_rows = 0").unwrap())).is_err());
        let narrow = make_agents("stats = \"none\"\nrows = \"single\"\nsummary = true\nmax_rows = 1");
        narrow.sample();
        let mut n_im = Image::rgb(120, 50, [0, 0, 0]);
        narrow.draw(&mut D::on(&mut n_im, false), 120, 50);
    }
}
