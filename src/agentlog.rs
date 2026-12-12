//! Token accounting from local Claude Code / Codex session logs, shared by widgets.
//!
//! Claude Code: ~/.claude/projects/<project>/<session>.jsonl, one entry per message;
//! assistant entries carry message.usage.
//! Codex:       ~/.codex/sessions/YYYY/MM/DD/rollout-*.jsonl; session_meta has the cwd,
//! event_msg/token_count entries carry last_token_usage.
//! Antigravity: the CLI or language server holds a per-conversation presence lock in its
//! store. The matching conversations/<id>.db and its WAL supply activity, annotations/<id>.pbtxt
//! supplies the title, and a CLI launch can supply its directory. The newest generation records
//! supply the context size and window and the model in use (see agy_generation); before the
//! first one, a CLI's launch flags or settings name the model.
//!
//! "Burn" counts fresh tokens: input + output (+ cache writes), excluding cache reads,
//! which dominate raw totals but are cheap re-reads of the same context.
//!
//! "Cache hit" is the share of input tokens served from the prompt cache:
//! cache reads / all input (fresh input + cache writes + cache reads).
//!
//! One tracker (`shared()`) is used by every widget, so each log is parsed once no matter
//! how many widgets show token data.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde_json::{Map, Value};

use crate::util::{local_ts, now};

pub const MAX_RATE_MINUTES: f64 = 1440.0;
const LIVE_GRACE: f64 = 60.0; // seconds a session with no live process stays listed (a run just ending)
const EVENT_SECONDS: f64 = MAX_RATE_MINUTES * 60.0;
const FINGERPRINT_BYTES: u64 = 256;
const MAX_LINE_BYTES: usize = 16 * 1024 * 1024;
const INTERRUPTED: &str = "[Request interrupted by user";
const CLEAR: &str = "<command-name>/clear</command-name>";
const CLEAR_SLACK: f64 = 10.0; // seconds between /clear and the replaced log's last write
const AGY_EFFORTS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"]; // model id suffixes
const QUIET_SECONDS: f64 = 60.0; // agy: a write after this long without one starts a new job

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

fn claude_dir() -> PathBuf {
    home().join(".claude/projects")
}
fn codex_dir() -> PathBuf {
    home().join(".codex/sessions")
}
fn codex_index() -> PathBuf {
    home().join(".codex/session_index.jsonl") // {"id", "thread_name"} per named thread
}
fn claude_registry() -> PathBuf {
    home().join(".claude/sessions") // <pid>.json per running Claude Code: pid, sessionId
}
fn agy_dir() -> PathBuf {
    home().join(".gemini/antigravity-cli")
}

#[derive(Clone, Debug, Default)]
pub struct Session {
    pub tool: String,
    pub path: PathBuf,
    offset: u64,
    identity: Option<(u64, u64)>,
    size: u64,
    mtime_ns: i128,
    ctime_ns: i128,
    head: Vec<u8>, // first committed bytes, to detect same-inode rewrites
    tail: Vec<u8>, // last committed bytes, to detect a rewritten log of equal size
    pub cwd: String,
    pub mtime: f64, // last activity: the newest prompt, reply or tool record (else file mtime)
    pub file_mtime: f64, // last write of any kind, housekeeping included
    activity: f64,
    pub today: i64,          // fresh tokens since local midnight
    pub cache_read: i64,     // input tokens served from cache, today
    pub input_total: i64,    // all input tokens (fresh + cache writes + cache reads), today
    pub context: i64,        // current context size: all input tokens of the latest turn
    pub window: Option<i64>, // context window, when the log states it (Codex)
    pub turn_start: f64,     // when the latest prompt was sent: the running job's start
    pub model: String,
    pub effort: String,
    pub orchestrator: bool, // Antigravity's orchestrator mode, shown with a fork
    pub bridge_session_id: Option<String>, // Claude Code Remote Control bridge id
    pub title: String, // name given with /rename (Claude custom-title, Codex thread name)
    pub turn_open: bool,
    pub pending: Vec<(String, String)>, // tool calls with no result yet: call id -> tool name
    codex_totals: Option<(i64, i64, i64)>,
    cleared_at: Option<f64>, // Claude: when /clear started this log (replacing another)
    subagent: bool,          // Codex: a thread spawned by another (e.g. a guardian review)
    agy_context: Option<(i64, Option<i64>)>,
    agy_model: Option<String>, // the newest generation's model, e.g. "Gemini 4 Neon (High)"
    agy_orchestrator: bool,
}

impl Session {
    pub fn new(tool: &str, path: PathBuf) -> Session {
        Session {
            tool: tool.into(),
            path,
            ..Default::default()
        }
    }

    /// The session's name: its /rename title, else its working directory's name.
    pub fn label(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        let name = Path::new(&self.cwd)
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        if name.is_empty() { "?".into() } else { name }
    }

    pub fn cache_hit(&self) -> Option<f64> {
        (self.input_total != 0).then(|| 100.0 * self.cache_read as f64 / self.input_total as f64)
    }

    fn pending_set(&mut self, id: String, name: String) {
        match self.pending.iter_mut().find(|(k, _)| *k == id) {
            Some(slot) => slot.1 = name,
            None => self.pending.push((id, name)),
        }
    }

    fn pending_pop(&mut self, id: &str) {
        self.pending.retain(|(k, _)| k != id);
    }

    fn stem(&self) -> String {
        self.path
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default()
    }

    /// Codex names its JSONL logs rollout-<timestamp>-<thread UUID>.jsonl.
    pub(crate) fn codex_thread_id(&self) -> Option<&str> {
        if self.tool != "codex" || self.path.extension()? != "jsonl" {
            return None;
        }
        let stem = self.path.file_stem()?.to_str()?.strip_prefix("rollout-")?;
        let id = stem.get(stem.len().checked_sub(37)?..)?.strip_prefix('-')?;
        id.bytes()
            .enumerate()
            .all(|(i, b)| match i {
                8 | 13 | 18 | 23 => b == b'-',
                _ => b.is_ascii_hexdigit(),
            })
            .then_some(id)
    }
}

// ---- reading log entries (Python dict semantics) ----

/// A malformed record: skipped, like the Python version's caught exceptions.
struct Skip;

fn truthy(v: Option<&Value>) -> bool {
    match v {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(Value::Number(n)) => n.as_f64() != Some(0.0),
        Some(Value::String(s)) => !s.is_empty(),
        Some(Value::Array(a)) => !a.is_empty(),
        Some(Value::Object(o)) => !o.is_empty(),
    }
}

static EMPTY: OnceLock<Map<String, Value>> = OnceLock::new();

/// `x or {}` followed by `.get`: falsy is an empty dict, a truthy non-dict is an error.
fn dict(v: Option<&Value>) -> Result<&Map<String, Value>, Skip> {
    match v {
        Some(Value::Object(o)) => Ok(o),
        v if !truthy(v) => Ok(EMPTY.get_or_init(Map::new)),
        _ => Err(Skip),
    }
}

fn as_dict(v: Option<&Value>) -> Option<&Map<String, Value>> {
    v.and_then(|v| v.as_object())
}

/// An int field (missing: 0). Arithmetic on anything else would raise.
fn int(m: &Map<String, Value>, k: &str) -> Result<i64, Skip> {
    match m.get(k) {
        None => Ok(0),
        Some(Value::Number(n)) => n
            .as_i64()
            .or_else(|| n.as_f64().map(|f| f as i64))
            .ok_or(Skip),
        Some(Value::Bool(b)) => Ok(*b as i64),
        Some(_) => Err(Skip),
    }
}

fn type_is(m: &Map<String, Value>, k: &str, value: &str) -> bool {
    m.get(k).and_then(|v| v.as_str()) == Some(value)
}

/// Python str() of a JSON value.
fn py_str(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "None".into(),
        Value::Bool(b) => if *b { "True" } else { "False" }.into(),
        other => other.to_string(),
    }
}

/// str(x or "")
fn str_or_empty(v: Option<&Value>) -> String {
    if truthy(v) {
        py_str(v.unwrap())
    } else {
        String::new()
    }
}

/// ISO 8601 timestamp to unix time; one without a zone is local time.
fn ts(v: Option<&Value>) -> Result<f64, Skip> {
    let s = v
        .and_then(|v| v.as_str())
        .ok_or(Skip)?
        .replace('Z', "+00:00");
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(&s) {
        return Ok(t.timestamp() as f64 + t.timestamp_subsec_micros() as f64 / 1e6);
    }
    for fmt in ["%Y-%m-%dT%H:%M:%S%.f%:z", "%Y-%m-%d %H:%M:%S%.f%:z"] {
        if let Ok(t) = chrono::DateTime::parse_from_str(&s, fmt) {
            return Ok(t.timestamp() as f64 + t.timestamp_subsec_micros() as f64 / 1e6);
        }
    }
    for fmt in [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d",
    ] {
        if let Ok(t) = chrono::NaiveDateTime::parse_from_str(&s, fmt) {
            return Ok(local_ts(&t));
        }
        if let Ok(d) = chrono::NaiveDate::parse_from_str(&s, fmt) {
            return Ok(local_ts(&d.and_hms_opt(0, 0, 0).unwrap()));
        }
    }
    Err(Skip)
}

/// (fresh, cache_read, input_total) for one log entry; zeros if it has no usage.
fn tokens(tool: &str, entry: &Map<String, Value>) -> Result<(i64, i64, i64), Skip> {
    if tool == "claude" {
        let u = as_dict(entry.get("message")).and_then(|m| m.get("usage"));
        if !truthy(u) {
            return Ok((0, 0, 0));
        }
        let u = u.unwrap().as_object().ok_or(Skip)?;
        let (inp, write, read) = (
            int(u, "input_tokens")?,
            int(u, "cache_creation_input_tokens")?,
            int(u, "cache_read_input_tokens")?,
        );
        return Ok((
            inp + int(u, "output_tokens")? + write,
            read,
            inp + write + read,
        ));
    }
    let payload = dict(entry.get("payload"))?;
    if !type_is(payload, "type", "token_count") || !truthy(payload.get("info")) {
        return Ok((0, 0, 0));
    }
    let info = payload.get("info").unwrap().as_object().ok_or(Skip)?;
    let u = dict(info.get("last_token_usage"))?;
    let (inp, cached) = (int(u, "input_tokens")?, int(u, "cached_input_tokens")?); // Codex input includes cached
    Ok((
        (inp - cached).max(0) + int(u, "output_tokens")?,
        cached,
        inp,
    ))
}

/// Count the change in Codex's cumulative usage, ignoring repeated reports.
fn codex_delta(
    s: &mut Session,
    entry: &Map<String, Value>,
    fallback: (i64, i64, i64),
) -> (i64, i64, i64) {
    let Ok(payload) = dict(entry.get("payload")) else {
        return fallback;
    };
    let info = if type_is(payload, "type", "token_count") {
        payload.get("info")
    } else {
        None
    };
    let Some(total) = as_dict(info).and_then(|i| as_dict(i.get("total_token_usage"))) else {
        return fallback;
    };
    let mut values = [0i64; 3];
    for (slot, key) in
        values
            .iter_mut()
            .zip(["input_tokens", "cached_input_tokens", "output_tokens"])
    {
        match total.get(key).and_then(|v| v.as_i64()) {
            Some(v) if v >= 0 && !total.get(key).unwrap().is_f64() => *slot = v,
            _ => return fallback,
        }
    }
    if values[1] > values[0] {
        return fallback;
    }
    let values = (values[0], values[1], values[2]);
    let previous = s.codex_totals.replace(values);
    match previous {
        Some(p) if values.0 >= p.0 && values.1 >= p.1 && values.2 >= p.2 => {
            let (inp, read, output) = (values.0 - p.0, values.1 - p.1, values.2 - p.2);
            ((inp - read).max(0) + output, read, inp)
        }
        // The first visible report may follow a truncated log; use its per-update usage
        // instead of attributing the entire historical total to this event.
        _ => fallback,
    }
}

/// (context tokens of this turn, window size if logged); zeros if no usage here.
fn context(tool: &str, entry: &Map<String, Value>) -> Result<(i64, Option<Value>), Skip> {
    if tool == "claude" {
        let u = as_dict(entry.get("message")).and_then(|m| m.get("usage"));
        if !truthy(u) {
            return Ok((0, None));
        }
        let u = u.unwrap().as_object().ok_or(Skip)?;
        return Ok((
            int(u, "input_tokens")?
                + int(u, "cache_creation_input_tokens")?
                + int(u, "cache_read_input_tokens")?,
            None,
        ));
    }
    let payload = dict(entry.get("payload"))?;
    let info = if type_is(payload, "type", "token_count") {
        payload.get("info")
    } else {
        None
    };
    if !truthy(info) {
        return Ok((0, None));
    }
    let info = info.unwrap().as_object().ok_or(Skip)?;
    Ok((
        int(dict(info.get("last_token_usage"))?, "input_tokens")?,
        info.get("model_context_window").cloned(),
    ))
}

/// Model id named by this entry, or "": Claude assistant messages, Codex turn_context.
fn model(tool: &str, entry: &Map<String, Value>) -> Result<String, Skip> {
    if tool == "codex" {
        let payload = dict(entry.get("payload"))?;
        let m = if type_is(entry, "type", "turn_context") {
            payload.get("model")
        } else {
            None
        };
        return Ok(m.and_then(|v| v.as_str()).unwrap_or("").into());
    }
    let m = match entry.get("message") {
        Some(Value::Object(msg)) if type_is(entry, "type", "assistant") => {
            msg.get("model").and_then(|v| v.as_str()).unwrap_or("")
        }
        _ => "",
    };
    Ok(if m.starts_with('<') {
        String::new()
    } else {
        m.into()
    })
}

/// Reasoning effort named by this entry, or "": top-level on Claude assistant entries, in
/// turn_context for Codex.
fn effort(tool: &str, entry: &Map<String, Value>) -> Result<String, Skip> {
    if tool == "codex" {
        let payload = dict(entry.get("payload"))?;
        return Ok(if type_is(entry, "type", "turn_context") {
            str_or_empty(payload.get("effort"))
        } else {
            String::new()
        });
    }
    Ok(if type_is(entry, "type", "assistant") {
        str_or_empty(entry.get("effort"))
    } else {
        String::new()
    })
}

/// Track whether a turn is open and which tool calls await results, so a session stopped at
/// a permission prompt or a question can be told apart from one that finished.
fn turn_update(
    s: &mut Session,
    tool: &str,
    entry: &Map<String, Value>,
    prompt: bool,
) -> Result<(), Skip> {
    let kind = entry.get("type").and_then(|v| v.as_str());
    if tool == "codex" {
        let payload = dict(entry.get("payload"))?;
        let ptype = payload.get("type").and_then(|v| v.as_str());
        let call_id = || py_str(payload.get("call_id").unwrap_or(&Value::Null));
        if prompt {
            (s.turn_open, s.pending) = (true, Vec::new());
        } else if kind == Some("event_msg")
            && matches!(ptype, Some("task_complete" | "turn_aborted"))
        {
            (s.turn_open, s.pending) = (false, Vec::new());
        } else if kind == Some("response_item")
            && matches!(ptype, Some("function_call" | "custom_tool_call"))
        {
            s.pending_set(call_id(), str_or_empty(payload.get("name")));
        } else if kind == Some("response_item")
            && matches!(
                ptype,
                Some("function_call_output" | "custom_tool_call_output")
            )
        {
            s.pending_pop(&call_id());
        }
        return Ok(());
    }
    if truthy(entry.get("isSidechain")) {
        return Ok(()); // subagent traffic; the main thread's Task call stays pending meanwhile
    }
    let msg = as_dict(entry.get("message"));
    let content = msg.and_then(|m| m.get("content"));
    let blocks: Vec<&Map<String, Value>> = match content {
        Some(Value::Array(a)) => a.iter().filter_map(|c| c.as_object()).collect(),
        _ => Vec::new(),
    };
    let text = match content {
        Some(Value::String(s)) => s.clone(),
        _ => blocks
            .iter()
            .filter_map(|c| {
                let t = py_str(c.get("text").unwrap_or(&Value::String(String::new())));
                (!t.is_empty()).then_some(t)
            })
            .collect::<Vec<_>>()
            .join(" "),
    };
    if kind == Some("user") && text.trim_start().starts_with(INTERRUPTED) {
        (s.turn_open, s.pending) = (false, Vec::new());
    } else if prompt {
        (s.turn_open, s.pending) = (true, Vec::new());
    } else if kind == Some("assistant") {
        for c in &blocks {
            if type_is(c, "type", "tool_use") {
                s.pending_set(
                    py_str(c.get("id").unwrap_or(&Value::Null)),
                    str_or_empty(c.get("name")),
                );
            }
        }
        if msg.is_some_and(|m| type_is(m, "stop_reason", "end_turn")) {
            (s.turn_open, s.pending) = (false, Vec::new());
        }
    } else if kind == Some("user") {
        for c in &blocks {
            if type_is(c, "type", "tool_result") {
                s.pending_pop(&py_str(c.get("tool_use_id").unwrap_or(&Value::Null)));
            }
        }
    } else if kind == Some("system") && type_is(entry, "subtype", "turn_duration") {
        (s.turn_open, s.pending) = (false, Vec::new());
    }
    Ok(())
}

/// True for the entry that starts a turn: a typed prompt (Claude) or task_started (Codex).
fn is_prompt(tool: &str, entry: &Map<String, Value>) -> Result<bool, Skip> {
    if tool == "codex" {
        return Ok(type_is(entry, "type", "event_msg")
            && type_is(dict(entry.get("payload"))?, "type", "task_started"));
    }
    if !type_is(entry, "type", "user")
        || truthy(entry.get("isMeta"))
        || truthy(entry.get("isSidechain"))
    {
        return Ok(false);
    }
    let content = dict(entry.get("message"))?.get("content");
    Ok(match content {
        Some(Value::String(_)) => true,
        Some(Value::Array(a)) => a
            .iter()
            .any(|c| c.as_object().is_some_and(|c| type_is(c, "type", "text"))),
        _ => false,
    })
}

/// Records written without any work happening: e.g. opening a Codex thread in the app
/// re-applies its settings. (Claude's title, mode and cost records carry no timestamp.)
fn housekeeping(tool: &str, entry: &Map<String, Value>) -> bool {
    if tool == "codex" {
        let payload = as_dict(entry.get("payload"));
        return type_is(entry, "type", "session_meta")
            || payload.is_some_and(|p| type_is(p, "type", "thread_settings_applied"));
    }
    false
}

/// A Claude `/clear`: logged as the first command of the new session's log.
fn is_clear(entry: &Map<String, Value>) -> Result<bool, Skip> {
    if !type_is(entry, "type", "user") {
        return Ok(false);
    }
    let content = dict(entry.get("message"))?.get("content");
    Ok(content
        .and_then(|c| c.as_str())
        .is_some_and(|c| c.contains(CLEAR)))
}

// ---- live processes ----

/// A process's start time (clock ticks since boot), or None when it isn't running.
fn proc_start(pid: i64) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let rest = stat.get(stat.rfind(')')? + 2..)?;
    rest.split_whitespace().nth(19).map(String::from)
}

fn normalize_claude_bridge_id(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let candidate = match trimmed.strip_prefix("https://claude.ai/code/") {
        Some(rest) => rest.split(['?', '#', '/']).next().unwrap_or(""),
        None => trimmed,
    };
    (!candidate.is_empty()
        && candidate.len() <= 128
        && candidate
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-')))
    .then(|| candidate.to_string())
}

/// Session ids and optional remote-control bridge ids of running Claude Code processes
/// (their registry, checked against /proc so a crashed process or a reused pid doesn't count).
fn parse_claude_registry<F>(
    registry: &Path,
    mut proc_start_for: F,
) -> Option<HashMap<String, Option<String>>>
where
    F: FnMut(i64) -> Option<String>,
{
    if !registry.is_dir() {
        return None;
    }
    let mut ids: HashMap<String, Option<String>> = HashMap::new();
    for entry in std::fs::read_dir(registry).ok()?.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|e| e != "json") && entry.file_name() != ".json" {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        let Ok(Value::Object(info)) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let pid = match info.get("pid") {
            Some(Value::Number(n)) => n.as_i64(),
            Some(Value::String(s)) => s.trim().parse().ok(),
            Some(Value::Bool(b)) => Some(*b as i64),
            _ => None,
        };
        let (Some(pid), Some(session)) = (pid, info.get("sessionId")) else {
            continue;
        };
        let Some(start) = proc_start_for(pid) else {
            continue;
        };
        let recorded = info
            .get("procStart")
            .map(py_str)
            .unwrap_or_else(|| start.clone());
        if recorded == start {
            let bridge = info
                .get("bridgeSessionId")
                .and_then(|v| v.as_str())
                .and_then(normalize_claude_bridge_id);
            ids.entry(py_str(session))
                .and_modify(|existing| {
                    if existing.is_none() {
                        *existing = bridge.clone();
                    }
                })
                .or_insert(bridge);
        }
    }
    Some(ids)
}

/// Session ids of running Claude Code processes (their registry, checked against /proc so
/// a crashed process or a reused pid doesn't count), or None without a registry to go by.
fn live_claude() -> Option<HashMap<String, Option<String>>> {
    if !Path::new("/proc").is_dir() {
        return None;
    }
    parse_claude_registry(&claude_registry(), proc_start)
}

fn procs() -> Vec<PathBuf> {
    std::fs::read_dir("/proc")
        .map(|d| {
            d.flatten()
                .filter(|e| {
                    e.file_name()
                        .to_string_lossy()
                        .bytes()
                        .all(|b| b.is_ascii_digit())
                })
                .map(|e| e.path())
                .collect()
        })
        .unwrap_or_default()
}

fn fd_targets(proc: &Path) -> Vec<String> {
    std::fs::read_dir(proc.join("fd"))
        .map(|d| {
            d.flatten()
                .filter_map(|fd| std::fs::read_link(fd.path()).ok())
                .map(|t| t.to_string_lossy().to_string())
                .collect()
        })
        .unwrap_or_default()
}

/// Rollout logs held open by a running Codex (CLI or the ChatGPT app keeps each live
/// thread's log open), or None without /proc.
fn open_codex() -> Option<HashSet<String>> {
    if !Path::new("/proc").is_dir() {
        return None;
    }
    let mut paths = HashSet::new();
    for proc in procs() {
        if !std::fs::read_to_string(proc.join("comm")).is_ok_and(|c| c.starts_with("codex")) {
            continue;
        }
        paths.extend(
            fd_targets(&proc)
                .into_iter()
                .filter(|t| t.ends_with(".jsonl") && t.contains("/rollout-")),
        );
    }
    Some(paths)
}

/// Match the store as well as the immediate parent. The knowledge/index locks can stay
/// open for the lifetime of the app and do not represent conversations.
fn agy_database(lock: &Path) -> Option<PathBuf> {
    let presence = lock.parent()?;
    let store = presence.parent()?;
    if lock.extension()? != "lock"
        || presence.file_name()? != "presence"
        || !matches!(
            store.file_name()?.to_str()?,
            "antigravity-cli" | "antigravity" | "antigravity-ide"
        )
    {
        return None;
    }
    let mut name = lock.file_stem()?.to_os_string();
    name.push(".db");
    Some(store.join("conversations").join(name))
}

/// Live language_server processes can hold a top-level conversation DB open without keeping its
/// presence lock open. Accept open `conversations/<id>.db` files only when an annotation file
/// confirms the DB is a user-visible conversation rather than an internal subagent thread.
fn agy_open_db(target: &Path) -> Option<PathBuf> {
    if let Some(db) = agy_database(target) {
        return Some(db);
    }
    if target.extension()? != "db" {
        return None;
    }
    let conversations = target.parent()?;
    let store = conversations.parent()?;
    if conversations.file_name()? != "conversations"
        || !matches!(
            store.file_name()?.to_str()?,
            "antigravity-cli" | "antigravity" | "antigravity-ide"
        )
    {
        return None;
    }
    let mut note_name = target.file_stem()?.to_os_string();
    note_name.push(".pbtxt");
    store
        .join("annotations")
        .join(note_name)
        .is_file()
        .then(|| target.to_path_buf())
}

fn agy_plan_execute(note: &str) -> bool {
    note.split_whitespace().any(|tok| tok == "plan_execute:true")
        || note.contains("plan_execute: true")
}

/// App annotations can have more protobuf fields after the quoted title on the same line.
fn agy_title(note: &str) -> Option<String> {
    let value = note
        .lines()
        .find_map(|line| {
            for (idx, _) in line.match_indices("title") {
                let prefix_ok = idx == 0 || line.as_bytes()[idx - 1].is_ascii_whitespace();
                if prefix_ok
                    && let Some(rest) = line[idx + "title".len()..].trim_start().strip_prefix(':')
                {
                    return Some(rest);
                }
            }
            None
        })?
        .trim_start();
    if let Some(Ok(title)) = serde_json::Deserializer::from_str(value)
        .into_iter::<String>()
        .next()
    {
        return Some(title);
    }
    // Go's protobuf text writer can encode non-ASCII UTF-8 bytes as octal.
    let mut input = value.strip_prefix('"')?.bytes().peekable();
    let mut title = Vec::new();
    while let Some(byte) = input.next() {
        match byte {
            b'"' => return String::from_utf8(title).ok(),
            b'\\' => match input.next()? {
                first @ b'0'..=b'7' => {
                    let mut octal = u16::from(first - b'0');
                    for _ in 0..2 {
                        let Some(next @ b'0'..=b'7') = input.peek().copied() else {
                            break;
                        };
                        input.next();
                        octal = octal * 8 + u16::from(next - b'0');
                    }
                    title.push(u8::try_from(octal).ok()?);
                }
                b'n' => title.push(b'\n'),
                b'r' => title.push(b'\r'),
                b't' => title.push(b'\t'),
                escaped @ (b'\\' | b'"' | b'\'') => title.push(escaped),
                _ => return None,
            },
            byte => title.push(byte),
        }
    }
    None
}

struct AgyLaunch {
    cwd: String,
    args: Vec<String>,
}

/// A renderer and a CLI may reference the same database. Only a CLI launch in the CLI
/// store supplies a useful project directory and model flags.
fn open_agy() -> Option<HashMap<PathBuf, Option<AgyLaunch>>> {
    if !Path::new("/proc").is_dir() {
        return None;
    }
    let mut found = HashMap::new();
    for proc in procs() {
        let Ok(name) = std::fs::read_to_string(proc.join("comm")) else {
            continue;
        };
        let name = name.trim();
        if !matches!(
            name,
            "agy" | "antigravity" | "antigravity-ide" | "language_server"
        ) {
            continue;
        }
        for target in fd_targets(&proc) {
            let lock = Path::new(&target);
            let Some(db) = agy_open_db(lock) else {
                continue;
            };
            let launch = found.entry(db).or_insert(None);
            if launch.is_some()
                || !matches!(name, "agy" | "antigravity")
                || !lock.parent().is_some_and(|p| p.ends_with("antigravity-cli/presence"))
            {
                continue;
            }
            let (Ok(cwd), Ok(cmd)) = (
                std::fs::read_link(proc.join("cwd")),
                std::fs::read(proc.join("cmdline")),
            ) else {
                continue;
            };
            if cmd.is_empty() {
                continue;
            }
            *launch = Some(AgyLaunch {
                cwd: cwd.to_string_lossy().into_owned(),
                args: String::from_utf8_lossy(&cmd)
                    .split_terminator('\0')
                    .map(String::from)
                    .collect(),
            });
        }
    }
    Some(found)
}

/// agy's model, by display name or id, to (model, effort, orchestrator mode): "Gemini 3.8 Flash
/// (High)" and "gemini-3.8-flash-high" -> ("gemini-3.8-flash", "high", false). Orchestrator mode
/// names its planner and no effort: "Orchestrator (Neon)" and "gemini-pro-orchestrator-neon" ->
/// ("gemini-4-neon", "", true), as do its workers' "Gemini 4 Hydrogen (Orchestrator)". Another
/// bracket is part of the model.
fn agy_model(name: &str) -> (String, String, bool) {
    /// Orchestrator (Neon) plans with Gemini 4 Neon; other names stay as written.
    fn planner(name: &str) -> String {
        if matches!(name, "neon" | "argon" | "hydrogen") {
            format!("gemini-4-{name}")
        } else {
            name.into()
        }
    }
    fn slug(text: &str) -> String {
        text.to_lowercase().split_whitespace().collect::<Vec<_>>().join("-")
    }
    let name = name.trim();
    let (name, bracket) = match name.split_once('(') {
        Some((n, b)) => (n, slug(b.trim_end_matches(')'))),
        None => (name, String::new()),
    };
    let model = slug(name);
    if AGY_EFFORTS.contains(&bracket.as_str()) {
        return (model, bracket, false);
    }
    if model == "orchestrator" && !bracket.is_empty() {
        return (planner(&bracket), String::new(), true);
    }
    if bracket == "orchestrator" {
        return (model, String::new(), true);
    }
    if !bracket.is_empty() {
        return (format!("{model}-{bracket}"), String::new(), false);
    }
    if let Some((_, family)) = model.split_once("orchestrator-")
        && !family.is_empty()
    {
        return (planner(family), String::new(), true);
    }
    if let Some((base, tail)) = model.rsplit_once('-')
        && !base.is_empty()
        && AGY_EFFORTS.contains(&tail)
    {
        return (base.into(), tail.into(), false);
    }
    (model, String::new(), false)
}

/// A command line flag's value: `--name value` or `--name=value`.
fn flag(args: &[String], name: &str) -> Option<String> {
    for (i, arg) in args.iter().enumerate() {
        if arg == name && i + 1 < args.len() {
            return Some(args[i + 1].clone());
        }
        if let Some(v) = arg.strip_prefix(&format!("{name}=")) {
            return Some(v.into());
        }
    }
    None
}

// ---- protobuf, just enough for agy's generation records ----

enum Pb<'a> {
    Int(u64),
    Bytes(&'a [u8]),
    Skipped,
}

fn varint(buf: &[u8], i: &mut usize) -> Option<u64> {
    let (mut v, mut shift) = (0u64, 0u32);
    for _ in 0..10 {
        let byte = *buf.get(*i)?;
        *i += 1;
        if shift == 63 && byte > 1 {
            return None;
        }
        if shift < 64 {
            v |= ((byte & 0x7F) as u64) << shift;
        }
        if byte < 0x80 {
            return Some(v);
        }
        shift += 7;
    }
    None
}

/// (field number, value) of each field in one protobuf message; None if malformed.
fn pb_fields(buf: &[u8]) -> Option<Vec<(u64, Pb<'_>)>> {
    let (mut i, n, mut out) = (0, buf.len(), Vec::new());
    while i < n {
        let key = varint(buf, &mut i)?;
        let (number, wire) = (key >> 3, key & 7);
        if number == 0 {
            return None;
        }
        let value = match wire {
            0 => Pb::Int(varint(buf, &mut i)?),
            2 => {
                let size = usize::try_from(varint(buf, &mut i)?).ok()?;
                let v = buf.get(i..i.checked_add(size)?)?;
                i += size;
                Pb::Bytes(v)
            }
            1 | 5 => {
                i += if wire == 1 { 8 } else { 4 };
                Pb::Skipped
            }
            _ => return None,
        };
        if i > n {
            return None;
        }
        out.push((number, value));
    }
    Some(out)
}

/// The first value at a path of field numbers. Err if malformed.
fn pb_get<'a>(buf: &'a [u8], path: &[u64]) -> Result<Option<Pb<'a>>, ()> {
    let mut buf = buf;
    for (depth, number) in path.iter().enumerate() {
        let fields = pb_fields(buf).ok_or(())?;
        let Some((_, found)) = fields.into_iter().find(|(f, _)| f == number) else {
            return Ok(None);
        };
        if depth == path.len() - 1 {
            return Ok(Some(found));
        }
        match found {
            Pb::Bytes(b) => buf = b,
            _ => return Ok(None),
        }
    }
    Ok(None)
}

/// True if any repeated field chain along `path` yields bytes equal to `needle`.
fn pb_has_bytes(buf: &[u8], path: &[u64], needle: &[u8]) -> bool {
    let Some((&head, tail)) = path.split_first() else {
        return false;
    };
    let Some(fields) = pb_fields(buf) else {
        return false;
    };
    fields
        .into_iter()
        .filter(|(f, _)| *f == head)
        .any(|(_, val)| match (tail.is_empty(), val) {
            (true, Pb::Bytes(b)) => b == needle,
            (false, Pb::Bytes(b)) => pb_has_bytes(b, tail, needle),
            _ => false,
        })
}

/// What agy's newest generation records say: the context size and window (from the newest
/// record) and the model in use. Both legacy orchestrator workers (`"…-worker-…"`) and
/// plan-execute execution turns (`executor_metadata` field `17.1.60.1`) are skipped so the
/// orchestrator planner remains the displayed model.
#[derive(Default)]
struct AgyGeneration {
    context: Option<(i64, Option<i64>)>,
    model: Option<String>,
    orchestrator: bool,
    ok: bool,
}

fn agy_generation(db: &Path, note_plan_execute: bool) -> AgyGeneration {
    const LOOK_BACK: usize = 128;
    let mut found = AgyGeneration::default();
    let Ok(conn) =
        rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
    else {
        return found;
    };
    if conn
        .busy_timeout(std::time::Duration::from_millis(500))
        .is_err()
    {
        return found;
    }
    let (mut em_plan_exec, mut em_exec_enum) = (false, None);
    if let Ok(mut em_q) = conn.prepare("SELECT data FROM executor_metadata ORDER BY idx DESC LIMIT 1")
        && let Ok(mut em_rows) = em_q.query([])
        && let Ok(Some(em_row)) = em_rows.next()
        && let Ok(em_data) = em_row.get_ref(0).and_then(|v| Ok(v.as_bytes()?.to_vec()))
    {
        em_plan_exec = pb_has_bytes(&em_data, &[17, 1, 46, 2, 2], b"plan_execute_protocol");
        if let Ok(Some(Pb::Int(v))) = pb_get(&em_data, &[17, 1, 60, 1]) {
            em_exec_enum = Some(v);
        }
    }
    let plan_execute = note_plan_execute || em_plan_exec;
    let skip_enum = plan_execute.then_some(em_exec_enum).flatten();
    let Ok(mut query) = conn.prepare("SELECT data FROM gen_metadata ORDER BY idx DESC LIMIT 128")
    else {
        return found;
    };
    let Ok(mut rows) = query.query([]) else {
        return found;
    };
    found.ok = true;
    let mut worker = None;
    // Rows are read newest first, so non-orchestrator sessions stop on the first row.
    for newest in (0..LOOK_BACK).map(|i| i == 0) {
        let Ok(Some(row)) = rows.next() else { break };
        let Ok(data) = row.get_ref(0).and_then(|v| Ok(v.as_bytes()?.to_vec())) else {
            continue;
        };
        let Ok(Some(Pb::Bytes(generation))) = pb_get(&data, &[1]) else {
            continue;
        };
        if newest {
            found.context = agy_context(generation);
        }
        let text = |field| match pb_get(generation, &[field]) {
            Ok(Some(Pb::Bytes(b))) => std::str::from_utf8(b)
                .ok()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(String::from),
            _ => None,
        };
        let id = text(19);
        let model = text(21).or_else(|| id.clone());
        let f3 = match pb_get(generation, &[3]) {
            Ok(Some(Pb::Int(v))) => Some(v),
            _ => None,
        };
        let is_worker = id.as_deref().is_some_and(|id| id.contains("worker"))
            || skip_enum.is_some_and(|e| f3 == Some(e));
        if is_worker {
            worker = worker.or(model);
        } else if model.is_some() {
            found.model = model;
            found.orchestrator = plan_execute;
            break;
        }
    }
    if found.model.is_none() {
        found.model = worker;
        if found.model.is_some() {
            found.orchestrator = plan_execute;
        }
    }
    found
}

/// One generation record's context size and window.
fn agy_context(generation: &[u8]) -> Option<(i64, Option<i64>)> {
    let Ok(Some(Pb::Bytes(ctx))) = pb_get(generation, &[9, 10]) else {
        return None;
    };
    let Ok(Some(Pb::Int(used))) = pb_get(ctx, &[1]) else {
        return None;
    };
    let used = i64::try_from(used).ok()?;
    let window = match pb_get(ctx, &[4]) {
        Ok(Some(Pb::Int(w))) => i64::try_from(w).ok().filter(|&v| v > 0),
        Ok(_) => None,
        Err(()) => return None,
    };
    Some((used, window))
}

// ---- the tracker ----

struct Inner {
    sessions: Vec<Session>,
    index: HashMap<PathBuf, usize>,
    events: VecDeque<(f64, i64, i64, i64, PathBuf)>, // (ts, fresh, cache_read, input_total, path)
    day: Option<chrono::NaiveDate>,
    refreshed: f64,
    codex_names: HashMap<String, String>,
    codex_index: Option<(i128, u64)>, // (mtime_ns, size) of the index when last read
    agy_open: Option<HashSet<PathBuf>>,
}

pub struct TokenLog {
    inner: Mutex<Inner>,
}

fn mtime_ns(m: &std::fs::Metadata) -> i128 {
    m.mtime() as i128 * 1_000_000_000 + m.mtime_nsec() as i128
}

fn ctime_ns(m: &std::fs::Metadata) -> i128 {
    m.ctime() as i128 * 1_000_000_000 + m.ctime_nsec() as i128
}

fn mtime_f(m: &std::fs::Metadata) -> f64 {
    m.mtime() as f64 + m.mtime_nsec() as f64 / 1e9
}

/// Entries of a directory (what pathlib's glob `*` matches, hidden ones included).
fn listdir(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|d| d.flatten().map(|e| e.path()).collect())
        .unwrap_or_default()
}

/// root/*/.../*.jsonl with `depth` directory levels.
fn glob_jsonl(root: &Path, depth: usize) -> Vec<PathBuf> {
    let mut level = vec![root.to_path_buf()];
    for _ in 0..depth {
        level = level
            .iter()
            .flat_map(|d| listdir(d))
            .filter(|p| p.is_dir())
            .collect();
    }
    level
        .iter()
        .flat_map(|d| listdir(d))
        .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
        .collect()
}

fn read_bounded_line<R: BufRead>(
    r: &mut R,
    out: &mut Vec<u8>,
    cap: usize,
) -> std::io::Result<Option<(usize, bool, bool)>> {
    out.clear();
    let mut total = 0usize;
    let mut truncated = false;
    loop {
        let buf = r.fill_buf()?;
        if buf.is_empty() {
            return Ok((total > 0).then_some((total, false, truncated)));
        }
        let nl = buf.iter().position(|&b| b == b'\n');
        let take = nl.map_or(buf.len(), |p| p + 1);
        let content_len = nl.unwrap_or(buf.len());
        if out.len() < cap {
            let room = cap - out.len();
            let copy = content_len.min(room);
            out.extend_from_slice(&buf[..copy]);
            if content_len > room {
                truncated = true;
            }
        } else if content_len > 0 {
            truncated = true;
        }
        total += take;
        r.consume(take);
        if nl.is_some() {
            return Ok(Some((total, true, truncated)));
        }
    }
}

/// Process each complete record before reading the next. Return the byte offset
/// after the final newline so a partial last record can be retried on append.
fn visit_complete_lines(
    reader: &mut impl BufRead,
    cap: usize,
    mut visit: impl FnMut(&[u8]),
) -> std::io::Result<u64> {
    let mut line = Vec::new();
    let mut committed = 0;
    while let Some((bytes, true, truncated)) = read_bounded_line(reader, &mut line, cap)? {
        committed += bytes as u64;
        if !truncated {
            visit(&line);
        }
    }
    Ok(committed)
}

impl Inner {
    fn session(&mut self, tool: &str, path: &Path) -> usize {
        if let Some(i) = self.index.get(path) {
            return *i;
        }
        self.sessions.push(Session::new(tool, path.to_path_buf()));
        self.index
            .insert(path.to_path_buf(), self.sessions.len() - 1);
        self.sessions.len() - 1
    }

    fn read_new(&mut self, i: usize, midnight: f64) -> bool {
        let s = &mut self.sessions[i];
        let Ok(mut f) = std::fs::File::open(&s.path) else {
            return false;
        };
        let Ok(stat) = f.metadata() else { return false };
        let identity = (stat.dev(), stat.ino());
        let mut replaced =
            s.identity.is_some() && (Some(identity) != s.identity || stat.size() < s.offset);
        let read_at = |f: &mut std::fs::File, at: u64, n: usize| -> Option<Vec<u8>> {
            f.seek(SeekFrom::Start(at)).ok()?;
            let mut buf = Vec::new();
            f.take(n as u64).read_to_end(&mut buf).ok()?;
            Some(buf)
        };
        if s.identity.is_some() && !replaced && s.offset != 0 {
            let Some(head) = read_at(&mut f, 0, s.head.len()) else {
                return false;
            };
            replaced = head != s.head;
            if !replaced {
                let Some(tail) = read_at(&mut f, s.offset - s.tail.len() as u64, s.tail.len())
                else {
                    return false;
                };
                replaced = tail != s.tail;
            }
        }
        // Stage only parsed state. A failed read or fingerprint check can be
        // retried from the old offset without double-counting token events.
        let mut next = if replaced {
            Session::new(&s.tool, s.path.clone())
        } else {
            s.clone()
        };
        let start_offset = next.offset;
        if f.seek(SeekFrom::Start(start_offset)).is_err() {
            return false;
        }
        let s = &mut next;
        let event_cutoff = now() - EVENT_SECONDS;
        let path = s.path.clone();
        let tool = s.tool.clone();
        let mut new_events = Vec::new();
        let reader = &mut BufReader::new((&f).take(stat.size().saturating_sub(start_offset)));
        let consumed = visit_complete_lines(reader, MAX_LINE_BYTES, |raw_line| {
            for line in raw_line.split(|b| *b == b'\r') {
                let Ok(Value::Object(entry)) = serde_json::from_slice::<Value>(line) else {
                    continue;
                };
                // A damaged record must not hide valid records later in the file.
                let Ok(parsed) = (|| -> Result<_, Skip> {
                    let cwd = match entry.get("cwd") {
                        v if truthy(v) => v.cloned(),
                        _ => dict(entry.get("payload"))?
                            .get("cwd")
                            .filter(|v| truthy(Some(v)))
                            .cloned(),
                    };
                    let cwd = cwd
                        .and_then(|v| v.as_str().map(String::from))
                        .unwrap_or_default();
                    let (ctx, window) = context(&tool, &entry)?;
                    let (fresh, read, inp) = tokens(&tool, &entry)?;
                    let has_usage = fresh != 0 || inp != 0;
                    let has_ts = entry.get("timestamp").is_some_and(Value::is_string);
                    let ts_ = if has_usage && has_ts {
                        Some(ts(entry.get("timestamp"))?)
                    } else {
                        None
                    };
                    let prompt = if has_ts && is_prompt(&tool, &entry)? {
                        Some(ts(entry.get("timestamp"))?)
                    } else {
                        None
                    };
                    let model = model(&tool, &entry)?;
                    let effort = effort(&tool, &entry)?;
                    let title = if type_is(&entry, "type", "custom-title") {
                        entry.get("customTitle").cloned()
                    } else {
                        None
                    };
                    let cleared = if tool == "claude" && has_ts && is_clear(&entry)? {
                        Some(ts(entry.get("timestamp"))?)
                    } else {
                        None
                    };
                    let active = if has_ts && !housekeeping(&tool, &entry) {
                        Some(ts(entry.get("timestamp"))?)
                    } else {
                        None
                    };
                    Ok((
                        cwd,
                        ctx,
                        window,
                        (fresh, read, inp),
                        ts_,
                        prompt,
                        model,
                        effort,
                        title,
                        cleared,
                        active,
                    ))
                })() else {
                    continue;
                };
                let (
                    cwd,
                    ctx,
                    window,
                    (mut fresh, mut read, mut inp),
                    ts_,
                    prompt,
                    model,
                    effort,
                    title,
                    cleared,
                    active,
                ) = parsed;
                if tool == "codex" && ts_.is_some() {
                    (fresh, read, inp) = codex_delta(s, &entry, (fresh, read, inp));
                }
                if s.cwd.is_empty() {
                    s.cwd = cwd;
                }
                if ctx != 0 {
                    s.context = ctx; // latest turn wins: the current context size
                }
                if truthy(window.as_ref())
                    && let Some(w) = window.as_ref().and_then(|w| w.as_i64())
                {
                    s.window = Some(w);
                }
                if let Some(p) = prompt {
                    s.turn_start = p;
                }
                let _ = turn_update(s, &tool, &entry, prompt.is_some()); // a malformed record only loses its turn-state hint
                if !model.is_empty() {
                    s.model = model;
                }
                if !effort.is_empty() {
                    s.effort = effort;
                }
                if tool == "codex" && type_is(&entry, "type", "session_meta") {
                    let meta = as_dict(entry.get("payload"));
                    let source = meta.and_then(|m| m.get("source"));
                    s.subagent = meta.is_some_and(|m| truthy(m.get("parent_thread_id")))
                        || source
                            .and_then(|v| v.as_object())
                            .is_some_and(|o| o.contains_key("subagent"));
                }
                if let Some(c) = cleared {
                    s.cleared_at = Some(c);
                }
                if let Some(a) = active {
                    s.activity = s.activity.max(a);
                }
                if let Some(Value::String(t)) = title {
                    s.title = t.trim().to_string(); // latest rename wins; an empty one clears it
                }
                if let Some(t) = ts_
                    && (fresh != 0 || read != 0 || inp != 0)
                {
                    if t >= midnight {
                        s.today += fresh;
                        s.cache_read += read;
                        s.input_total += inp;
                    }
                    if t >= event_cutoff {
                        new_events.push((t, fresh, read, inp, path.clone()));
                    }
                }
            }
        });
        let Ok(consumed) = consumed else { return false };
        if consumed > 0 {
            s.offset += consumed;
            let count = s.offset.min(FINGERPRINT_BYTES) as usize;
            let Some(head) = read_at(&mut f, 0, count) else {
                return false;
            };
            let Some(tail) = read_at(&mut f, s.offset - count as u64, count) else {
                return false;
            };
            if head.len() != count || tail.len() != count {
                return false;
            }
            (s.head, s.tail) = (head, tail);
        }
        s.identity = Some(identity);
        s.size = stat.size();
        s.mtime_ns = mtime_ns(&stat);
        s.ctime_ns = ctime_ns(&stat);
        s.file_mtime = mtime_f(&stat);
        s.mtime = if s.activity != 0.0 {
            s.activity
        } else {
            s.file_mtime
        };
        if replaced {
            self.events.retain(|event| event.4 != path);
        }
        self.sessions[i] = next;
        self.events.extend(new_events);
        true
    }

    /// Antigravity sessions: one per conversation a running agy holds open. Activity is the
    /// conversation file's last write (the database or its write-ahead log); a write after a
    /// quiet spell starts a new job.
    fn scan_agy(&mut self) {
        let agy = open_agy();
        self.agy_open = agy.as_ref().map(|a| a.keys().cloned().collect());
        let Some(agy) = agy.filter(|a| !a.is_empty()) else {
            return;
        };
        let settings = std::fs::read_to_string(agy_dir().join("settings.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok());
        let default = match settings {
            Some(Value::Object(o)) => o.get("model").map(py_str).unwrap_or_default(),
            _ => String::new(),
        };
        for (path, launch) in agy {
            let Some(store) = path.parent().and_then(Path::parent) else {
                continue;
            };
            let target = path.to_string_lossy();
            let written = ["", "-wal"]
                .iter()
                .filter_map(|suffix| std::fs::metadata(format!("{target}{suffix}")).ok())
                .map(|m| mtime_f(&m))
                .fold(None, |a: Option<f64>, b| Some(a.map_or(b, |a| a.max(b))));
            let Some(written) = written else { continue };
            let i = self.session("agy", &path);
            let note_path = store
                .join("annotations")
                .join(format!("{}.pbtxt", self.sessions[i].stem()));
            let note_text = std::fs::read_to_string(note_path).ok();
            let note_pe = note_text.as_deref().is_some_and(agy_plan_execute);
            let s = &mut self.sessions[i];
            if written > s.mtime {
                let generation = agy_generation(&path, note_pe);
                if generation.ok {
                    if written - s.mtime > QUIET_SECONDS {
                        s.turn_start = written;
                    }
                    (s.mtime, s.file_mtime, s.activity) = (written, written, written);
                    s.agy_context = generation.context.or(s.agy_context);
                    s.agy_model = generation.model.or(s.agy_model.take());
                    s.agy_orchestrator = generation.orchestrator;
                }
            }
            if let Some((context, window)) = s.agy_context {
                (s.context, s.window) = (context, window);
            }
            // The conversation's own records name the model it runs (the app and IDE have no
            // launch flags, and a CLI can switch models mid-conversation).
            // A CLI launch's --effort sets the effort; with the records, it only fills in one
            // they lack (orchestrator mode records none).
            let launch_effort = launch.as_ref().and_then(|l| flag(&l.args, "--effort"));
            if let Some(name) = &s.agy_model {
                (s.model, s.effort, s.orchestrator) = agy_model(name);
                s.orchestrator |= s.agy_orchestrator || note_pe;
                if s.effort.is_empty() {
                    s.effort = launch_effort.unwrap_or_default();
                }
            } else if let Some(launch) = &launch {
                let model = flag(&launch.args, "--model");
                (s.model, s.effort, s.orchestrator) = agy_model(model.as_deref().unwrap_or(&default));
                s.orchestrator |= note_pe;
                s.effort = launch_effort.unwrap_or(std::mem::take(&mut s.effort));
            }
            if let Some(launch) = launch {
                s.cwd = launch.cwd;
            }
            s.title = note_text
                .as_deref()
                .and_then(agy_title)
                .unwrap_or_default();
        }
    }

    /// Codex keeps thread names outside the rollout logs, in one small index file.
    fn name_codex(&mut self) {
        match std::fs::metadata(codex_index()) {
            Ok(stat) => {
                let key = (mtime_ns(&stat), stat.size());
                if Some(key) != self.codex_index {
                    let mut names = HashMap::new();
                    if let Ok(file) = std::fs::File::open(codex_index()) {
                        let mut reader = BufReader::new(file);
                        let mut line = Vec::new();
                        while matches!(read_bounded_line(&mut reader, &mut line, MAX_LINE_BYTES), Ok(Some(_))) {
                            if let Ok(Value::Object(e)) = serde_json::from_slice::<Value>(&line)
                                && let Some(Value::String(id)) = e.get("id")
                            {
                                names.insert(
                                    id.clone(),
                                    str_or_empty(e.get("thread_name")).trim().to_string(),
                                );
                            }
                        }
                        (self.codex_names, self.codex_index) = (names, Some(key));
                    } else {
                        (self.codex_names, self.codex_index) = (HashMap::new(), None);
                    }
                }
            }
            Err(_) => (self.codex_names, self.codex_index) = (HashMap::new(), None),
        }
        for s in self.sessions.iter_mut().filter(|s| s.tool == "codex") {
            s.title = s
                .codex_thread_id()
                .and_then(|id| self.codex_names.get(id))
                .cloned()
                .unwrap_or_default();
        }
    }
}

impl TokenLog {
    fn new() -> TokenLog {
        TokenLog {
            inner: Mutex::new(Inner {
                sessions: Vec::new(),
                index: HashMap::new(),
                events: VecDeque::new(),
                day: None,
                refreshed: 0.0,
                codex_names: HashMap::new(),
                codex_index: None,
                agy_open: None,
            }),
        }
    }

    /// Read new log lines. Cheap to call from several widgets: skips if refreshed recently.
    pub fn refresh(&self) {
        let mut g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let now = now();
        if (0.0..2.0).contains(&(now - g.refreshed)) {
            return;
        }
        g.refreshed = now;
        let today = chrono::Local::now().date_naive();
        let midnight = local_ts(&today.and_hms_opt(0, 0, 0).unwrap());
        let cutoff = midnight.min(now - EVENT_SECONDS);
        if Some(today) != g.day {
            // New day: zero per-day token totals without wiping active session state/offsets.
            g.day = Some(today);
            g.sessions.retain(|s| s.file_mtime >= cutoff || (s.tool == "agy" && s.mtime >= cutoff));
            g.sessions.shrink_to_fit();
            g.index.clear();
            for s in &mut g.sessions {
                s.today = 0;
                s.cache_read = 0;
                s.input_total = 0;
            }
            g.index = g
                .sessions
                .iter()
                .enumerate()
                .map(|(idx, s)| (s.path.clone(), idx))
                .collect();
            g.index.shrink_to_fit();
            g.events.retain(|e| e.0 >= now - EVENT_SECONDS);
            g.events.shrink_to_fit();
        }
        let candidates = glob_jsonl(&claude_dir(), 1)
            .into_iter()
            .map(|p| ("claude", p))
            .chain(
                glob_jsonl(&codex_dir(), 3)
                    .into_iter()
                    .map(|p| ("codex", p)),
            );
        for (tool, path) in candidates {
            let Ok(stat) = std::fs::metadata(&path) else {
                continue;
            };
            if mtime_f(&stat) < cutoff {
                continue;
            }
            let i = g.session(tool, &path);
            let s = &g.sessions[i];
            if mtime_ns(&stat) != s.mtime_ns
                || ctime_ns(&stat) != s.ctime_ns
                || stat.size() != s.size
                || Some((stat.dev(), stat.ino())) != s.identity
            {
                g.read_new(i, midnight);
            }
        }
        g.events.retain(|e| e.0 >= now - EVENT_SECONDS);
        g.name_codex();
        g.scan_agy();
    }

    /// Rolling burn: fresh tokens per minute over the last `minutes`.
    pub fn rate(&self, minutes: f64) -> f64 {
        if !minutes.is_finite() || minutes <= 0.0 {
            return 0.0;
        }
        let cutoff = now() - minutes * 60.0;
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        g.events
            .iter()
            .filter(|e| e.0 >= cutoff)
            .map(|e| e.1 as f64)
            .sum::<f64>()
            / minutes
    }

    /// Rolling cache hit % over the last `minutes` (None if there was no input).
    pub fn cache_hit(&self, minutes: f64) -> Option<f64> {
        let cutoff = now() - minutes * 60.0;
        let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let read: i64 = g.events.iter().filter(|e| e.0 >= cutoff).map(|e| e.2).sum();
        let inp: i64 = g.events.iter().filter(|e| e.0 >= cutoff).map(|e| e.3).sum();
        (inp != 0).then(|| 100.0 * read as f64 / inp as f64)
    }

    pub fn total_today(&self) -> i64 {
        self.inner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .sessions
            .iter()
            .map(|s| s.today)
            .sum()
    }

    /// Open sessions written to in the last `minutes`, newest first. Left out: sessions whose
    /// process has exited, Codex subagent threads, and a Claude log that a /clear replaced
    /// (its last write is the /clear itself, in the same project folder).
    pub fn active(&self, minutes: f64) -> Vec<Session> {
        let now = now();
        let cutoff = now - minutes * 60.0;
        let mut live: Vec<Session> = {
            let g = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            g.sessions
                .iter()
                .filter(|s| s.mtime >= cutoff && !s.subagent)
                .filter(|s| {
                    s.tool != "agy"
                        || now - s.mtime < LIVE_GRACE
                        || g.agy_open.as_ref().is_none_or(|a| a.contains(&s.path))
                })
                .cloned()
                .collect()
        };
        // Sessions whose process has exited drop out (after a short grace), not after `minutes`.
        // Always read live_claude when any Claude session is active so fresh ones get bridge ids.
        let claude = live.iter().any(|s| s.tool == "claude").then(live_claude).flatten();
        let codex = live
            .iter()
            .any(|s| s.tool == "codex" && now - s.mtime >= LIVE_GRACE)
            .then(open_codex)
            .flatten();
        live.retain(|s| {
            now - s.mtime < LIVE_GRACE
                || match s.tool.as_str() {
                    "claude" => claude.as_ref().is_none_or(|c| c.contains_key(&s.stem())),
                    "codex" => codex
                        .as_ref()
                        .is_none_or(|c| c.contains(s.path.to_string_lossy().as_ref())),
                    _ => true,
                }
        });
        for s in &mut live {
            if s.tool == "claude" {
                s.bridge_session_id = claude
                    .as_ref()
                    .and_then(|m| m.get(&s.stem()))
                    .and_then(|b| b.clone());
            }
        }
        let clears: Vec<_> = live
            .iter()
            .filter_map(|s| s.cleared_at.map(|at| (s.path.clone(), at)))
            .collect();
        live.retain(|s| {
            s.tool != "claude"
                || !clears.iter().any(|(path, at)| {
                    *path != s.path
                        && path.parent() == s.path.parent()
                        && (s.file_mtime - at).abs() <= CLEAR_SLACK
                })
        });
        live.sort_by(|a, b| {
            b.mtime
                .partial_cmp(&a.mtime)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        live
    }
}

pub fn shared() -> &'static TokenLog {
    static SHARED: OnceLock<TokenLog> = OnceLock::new();
    SHARED.get_or_init(TokenLog::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antigravity_title_accepts_cli_and_compact_app_annotations() {
        assert_eq!(agy_title(r#"title: "Session""#).as_deref(), Some("Session"));
        assert_eq!(
            agy_title(r#"title:"Review \"spacing\"" last_user_view_time:{seconds:1}"#).as_deref(),
            Some("Review \"spacing\"")
        );
        assert_eq!(
            agy_title(r#"title:"caf\303\251" last_user_view_time:{seconds:1}"#).as_deref(),
            Some("café")
        );
        assert_eq!(agy_title(r#"subtitle: "Ignore""#), None);
        assert_eq!(agy_title("title:"), None);
    }

    #[test]
    fn antigravity_model_names() {
        let pair = |name| {
            let (model, effort, orchestrator) = agy_model(name);
            format!("{model}|{effort}{}", if orchestrator { "|orch" } else { "" })
        };
        assert_eq!(pair("Gemini 4 Neon (High)"), "gemini-4-neon|high");
        assert_eq!(pair("Gemini 4 Neon (XHigh)"), "gemini-4-neon|xhigh");
        assert_eq!(pair("gemini-4-neon-xhigh"), "gemini-4-neon|xhigh");
        assert_eq!(pair("gemini-3.8-flash-high"), "gemini-3.8-flash|high");
        assert_eq!(pair("Orchestrator (Neon)"), "gemini-4-neon||orch");
        assert_eq!(pair("Orchestrator (Argon)"), "gemini-4-argon||orch");
        assert_eq!(pair("gemini-pro-orchestrator-neon"), "gemini-4-neon||orch");
        assert_eq!(pair("Gemini 4 Hydrogen (Orchestrator)"), "gemini-4-hydrogen||orch");
        assert_eq!(pair("Gemini 4 Neon (Preview)"), "gemini-4-neon-preview|");
        assert_eq!(pair("gemini-4-hydrogen"), "gemini-4-hydrogen|");
    }

    #[test]
    fn antigravity_session_uses_its_owners_store() {
        for name in ["antigravity", "antigravity-cli", "antigravity-ide"] {
            let root = Path::new(".gemini").join(name);
            assert_eq!(
                agy_database(&root.join("presence/session.lock")),
                Some(root.join("conversations/session.db"))
            );
            assert_eq!(agy_database(&root.join("knowledge/index.lock")), None);
        }
        assert_eq!(agy_database(Path::new("other/presence/session.lock")), None);
        assert_eq!(agy_database(Path::new("antigravity/presence/session.db")), None);
    }

    fn pb_encode_varint(out: &mut Vec<u8>, mut v: u64) {
        loop {
            let b = (v & 0x7F) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        }
    }

    fn pb_int(field: u64, v: u64) -> Vec<u8> {
        let mut out = Vec::new();
        pb_encode_varint(&mut out, field << 3);
        pb_encode_varint(&mut out, v);
        out
    }

    fn pb_bytes(field: u64, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        pb_encode_varint(&mut out, (field << 3) | 2);
        pb_encode_varint(&mut out, data.len() as u64);
        out.extend_from_slice(data);
        out
    }

    fn agy_gen_row(f3: u64, f19: &str, f21: &str) -> Vec<u8> {
        let mut msg = Vec::new();
        msg.extend(pb_int(3, f3));
        msg.extend(pb_bytes(19, f19.as_bytes()));
        msg.extend(pb_bytes(21, f21.as_bytes()));
        pb_bytes(1, &msg)
    }

    fn agy_exec_row(exec_enum: u64, plan_execute: bool) -> Vec<u8> {
        let mut f17_1 = Vec::new();
        if plan_execute {
            let f46 = pb_bytes(2, &pb_bytes(2, b"plan_execute_protocol"));
            f17_1.extend(pb_bytes(46, &f46));
        }
        f17_1.extend(pb_bytes(60, &pb_int(1, exec_enum)));
        pb_bytes(17, &pb_bytes(1, &f17_1))
    }

    fn test_db_path(tag: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!("turzx_test_{tag}_{}_{nanos}", std::process::id()))
    }

    #[test]
    fn agy_plan_execute_orchestrator_skips_hydrogen_execution_turns() {
        let db = test_db_path("pe_orch").with_extension("db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);
             CREATE TABLE executor_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
        )
        .unwrap();
        // Planning turns followed by 25 execution turns recorded as Gemini 4 Hydrogen (1525).
        for idx in 0..5 {
            conn.execute(
                "INSERT INTO gen_metadata (idx, data) VALUES (?1, ?2)",
                rusqlite::params![idx, agy_gen_row(1535, "gemini-4-neon", "Gemini 4 Neon (XHigh)")],
            )
            .unwrap();
        }
        for idx in 5..30 {
            conn.execute(
                "INSERT INTO gen_metadata (idx, data) VALUES (?1, ?2)",
                rusqlite::params![idx, agy_gen_row(1525, "gemini-4-hydrogen", "Gemini 4 Hydrogen (High)")],
            )
            .unwrap();
        }
        conn.execute(
            "INSERT INTO executor_metadata (idx, data) VALUES (0, ?1)",
            rusqlite::params![agy_exec_row(1525, true)],
        )
        .unwrap();
        drop(conn);

        let g = agy_generation(&db, true);
        let _ = std::fs::remove_file(&db);
        assert!(g.ok);
        assert!(g.orchestrator);
        assert_eq!(g.model.as_deref(), Some("Gemini 4 Neon (XHigh)"));
        let (model, effort, mut orch) = agy_model(g.model.as_deref().unwrap());
        orch |= g.orchestrator;
        assert_eq!((model.as_str(), effort.as_str(), orch), ("gemini-4-neon", "xhigh", true));
    }

    #[test]
    fn agy_legacy_orchestrator_handles_more_than_16_workers() {
        let db = test_db_path("legacy_orch").with_extension("db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);
             CREATE TABLE executor_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO gen_metadata (idx, data) VALUES (0, ?1)",
            rusqlite::params![agy_gen_row(1537, "gemini-pro-orchestrator-neon", "Orchestrator (Neon)")],
        )
        .unwrap();
        for idx in 1..=20 {
            conn.execute(
                "INSERT INTO gen_metadata (idx, data) VALUES (?1, ?2)",
                rusqlite::params![idx, agy_gen_row(1669, "gemini-flash-worker-agy", "Gemini 4 Hydrogen (Orchestrator)")],
            )
            .unwrap();
        }
        drop(conn);

        let g = agy_generation(&db, false);
        let _ = std::fs::remove_file(&db);
        assert!(g.ok);
        assert_eq!(g.model.as_deref(), Some("Orchestrator (Neon)"));
        assert_eq!(agy_model(g.model.as_deref().unwrap()), ("gemini-4-neon".into(), String::new(), true));
    }

    #[test]
    fn agy_standalone_hydrogen_is_not_treated_as_orchestrator() {
        let db = test_db_path("standalone_h2").with_extension("db");
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "CREATE TABLE gen_metadata (idx INTEGER PRIMARY KEY, data BLOB);
             CREATE TABLE executor_metadata (idx INTEGER PRIMARY KEY, data BLOB);",
        )
        .unwrap();
        conn.execute(
            "INSERT INTO gen_metadata (idx, data) VALUES (0, ?1)",
            rusqlite::params![agy_gen_row(1525, "gemini-4-hydrogen", "Gemini 4 Hydrogen (High)")],
        )
        .unwrap();
        drop(conn);

        let g = agy_generation(&db, false);
        let _ = std::fs::remove_file(&db);
        assert!(g.ok);
        assert!(!g.orchestrator);
        assert_eq!(g.model.as_deref(), Some("Gemini 4 Hydrogen (High)"));
    }

    #[test]
    fn agy_open_db_accepts_annotated_conversation_db_and_rejects_subagent_db() {
        let root = test_db_path("open_db");
        let store = root.join(".gemini/antigravity");
        std::fs::create_dir_all(store.join("conversations")).unwrap();
        std::fs::create_dir_all(store.join("annotations")).unwrap();
        let main_db = store.join("conversations/main-1.db");
        let sub_db = store.join("conversations/sub-1.db");
        std::fs::write(&main_db, b"").unwrap();
        std::fs::write(&sub_db, b"").unwrap();
        std::fs::write(store.join("annotations/main-1.pbtxt"), b"plan_execute:true\n").unwrap();

        assert_eq!(agy_open_db(&main_db), Some(main_db.clone()));
        assert_eq!(agy_open_db(&sub_db), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn antigravity_liveness_uses_the_discovery_snapshot_and_recent_write_grace() {
        let log = TokenLog::new();
        let at = now();
        let open = PathBuf::from("open.db");
        let recent = PathBuf::from("recent.db");
        let closed = PathBuf::from("closed.db");
        {
            let mut inner = log.inner.lock().unwrap();
            for (path, age) in [(&closed, 120.0), (&open, 90.0), (&recent, 10.0)] {
                let index = inner.session("agy", path);
                inner.sessions[index].mtime = at - age;
            }
            inner.agy_open = Some(HashSet::from([open.clone()]));
        }
        let active_paths = || {
            log.active(5.0)
                .into_iter()
                .map(|s| s.path)
                .collect::<Vec<_>>()
        };
        assert_eq!(active_paths(), [recent.clone(), open.clone()]);

        log.inner.lock().unwrap().agy_open = Some(HashSet::new());
        assert_eq!(active_paths(), std::slice::from_ref(&recent));

        log.inner.lock().unwrap().agy_open = None;
        assert_eq!(active_paths(), [recent, open, closed]);
    }

    #[test]
    fn log_records_are_consumed_before_reading_more_input() {
        use std::cell::Cell;
        use std::io::{self, Cursor};

        struct InterruptedTail<'a>(&'a Cell<bool>);
        impl Read for InterruptedTail<'_> {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                assert!(self.0.get(), "raw records accumulated before parsing");
                Err(io::Error::other("log became unreadable"))
            }
        }
        let parsed = Cell::new(false);
        let input = Cursor::new(b"large record\nok\n").chain(InterruptedTail(&parsed));
        let result = visit_complete_lines(&mut BufReader::new(input), 2, |line| {
            assert_eq!(line, b"ok");
            parsed.set(true);
        });
        assert!(parsed.get());
        assert!(result.is_err());
    }

    #[test]
    fn session_log_tailing_commits_complete_records_and_replaces_rotated_totals() {
        let path = test_db_path("tail").with_extension("jsonl");
        let replacement = path.with_extension("new");
        let log = TokenLog::new();
        let mut inner = log.inner.lock().unwrap();
        let index = inner.session("claude", &path);
        let midnight = now() - 3600.0;
        let timestamp = chrono::Utc::now().to_rfc3339();
        let entry = |input| {
            serde_json::json!({
                "type": "assistant",
                "timestamp": timestamp,
                "message": {"usage": {"input_tokens": input, "output_tokens": 5}},
            })
        };
        let first = entry(10);
        let second = entry(20);
        std::fs::write(&path, format!("{first}\n{second}")).unwrap();
        assert!(inner.read_new(index, midnight));
        assert_eq!((inner.sessions[index].today, inner.events.len()), (15, 1));

        let mut file = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
        use std::io::Write;
        writeln!(file, "\ninvalid json\n{}", entry(30)).unwrap();
        drop(file);
        assert!(inner.read_new(index, midnight));
        assert_eq!((inner.sessions[index].today, inner.events.len()), (75, 3));
        assert!(inner.read_new(index, midnight));
        assert_eq!((inner.sessions[index].today, inner.events.len()), (75, 3));

        std::fs::write(&replacement, format!("{}\n", entry(40))).unwrap();
        std::fs::rename(&replacement, &path).unwrap();
        assert!(inner.read_new(index, midnight));
        std::fs::remove_file(&path).unwrap();
        assert_eq!((inner.sessions[index].today, inner.events.len()), (45, 1));
    }

    #[test]
    fn codex_delta_clamps_negative_fresh_tokens() {
        let mut s = Session::new("codex", PathBuf::from("/tmp/c.jsonl"));
        let make = |inp: i64, cached: i64, out: i64| -> Value {
            serde_json::json!({
                "payload": {
                    "type": "token_count",
                    "info": {
                        "total_token_usage": {
                            "input_tokens": inp,
                            "cached_input_tokens": cached,
                            "output_tokens": out
                        }
                    }
                }
            })
        };
        let u1 = make(100, 50, 10);
        let u2 = make(120, 90, 15); // inp delta = 20, cached delta = 40, out delta = 5
        let _ = codex_delta(&mut s, u1.as_object().unwrap(), (0, 0, 0));
        let (fresh, read, inp) = codex_delta(&mut s, u2.as_object().unwrap(), (0, 0, 0));
        assert_eq!((fresh, read, inp), (5, 40, 20));
    }

    #[test]
    fn turn_tracking_handles_tool_calls_sidechains_and_interrupts() {
        let mut s = Session::new("claude", PathBuf::from("/tmp/turn.jsonl"));
        let prompt: Map<String, Value> = serde_json::from_str(
            r#"{"type":"user","message":{"content":[{"type":"text","text":"hi"}]}}"#,
        )
        .unwrap();
        assert!(turn_update(&mut s, "claude", &prompt, true).is_ok());
        assert!(s.turn_open && s.pending.is_empty());

        let tool_use: Map<String, Value> = serde_json::from_str(
            r#"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"Bash"}]}}"#,
        )
        .unwrap();
        assert!(turn_update(&mut s, "claude", &tool_use, false).is_ok());
        assert_eq!(s.pending, vec![("t1".into(), "Bash".into())]);

        let sidechain: Map<String, Value> = serde_json::from_str(
            r#"{"type":"user","isSidechain":true,"message":{"content":[{"type":"tool_result","tool_use_id":"t1"}]}}"#,
        )
        .unwrap();
        assert!(turn_update(&mut s, "claude", &sidechain, false).is_ok());
        assert_eq!(s.pending.len(), 1);

        let result: Map<String, Value> = serde_json::from_str(
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1"}]}}"#,
        )
        .unwrap();
        assert!(turn_update(&mut s, "claude", &result, false).is_ok());
        assert!(s.pending.is_empty() && s.turn_open);

        assert!(turn_update(&mut s, "claude", &tool_use, false).is_ok());
        let interrupted: Map<String, Value> = serde_json::from_str(
            r#"{"type":"user","message":{"content":"[Request interrupted by user for tool use]"}}"#,
        )
        .unwrap();
        assert!(turn_update(&mut s, "claude", &interrupted, false).is_ok());
        assert!(!s.turn_open && s.pending.is_empty());

        let mut c = Session::new("codex", PathBuf::from("/tmp/codex_turn.jsonl"));
        let start: Map<String, Value> = serde_json::from_str(
            r#"{"type":"event_msg","payload":{"type":"task_started"}}"#,
        )
        .unwrap();
        let call: Map<String, Value> = serde_json::from_str(
            r#"{"type":"response_item","payload":{"type":"function_call","call_id":"c1","name":"shell"}}"#,
        )
        .unwrap();
        let done: Map<String, Value> = serde_json::from_str(
            r#"{"type":"event_msg","payload":{"type":"task_complete"}}"#,
        )
        .unwrap();
        assert!(turn_update(&mut c, "codex", &start, true).is_ok());
        assert!(turn_update(&mut c, "codex", &call, false).is_ok());
        assert!(c.turn_open && c.pending.len() == 1);
        assert!(turn_update(&mut c, "codex", &done, false).is_ok());
        assert!(!c.turn_open && c.pending.is_empty());
    }

    #[test]
    fn protobuf_decoder_rejects_truncated_records_field_zero_and_overlong_varints() {
        assert_eq!(varint(&[0x80; 10], &mut 0), None);
        assert_eq!(pb_fields(&[]).map(|v| v.len()), Some(0));
        // field 0 is invalid and returns None
        assert!(pb_fields(&[0x00, 0x01]).is_none());
        // truncated length-delimited field
        assert!(pb_fields(&[0x0A, 0x05, b'a', b'b']).is_none());
        // wire type 3 (unsupported) stops cleanly
        assert!(pb_fields(&[0x0B, 0x01]).is_none());

        let too_big = pb_bytes(9, &pb_bytes(10, &pb_int(1, i64::MAX as u64 + 1)));
        assert_eq!(agy_context(&too_big), None);
        let valid = pb_bytes(9, &pb_bytes(10, &[pb_int(1, 12345), pb_int(4, 1_000_000)].concat()));
        assert_eq!(agy_context(&valid), Some((12345, Some(1_000_000))));
        // Reject 10th-byte varint with bits beyond bit 63
        let mut overflow = [0x80u8; 10];
        overflow[9] = 0x02;
        assert_eq!(varint(&overflow, &mut 0), None);
    }

    #[test]
    fn audit_hardening_covers_interrupted_tool_use_null_timestamp_ctime_oversize_and_midnight() {
        // 1. [tool_result, text("[Request interrupted...]")] closes turn cleanly
        let mut s = Session::new("claude", PathBuf::from("/tmp/claude_int.jsonl"));
        s.turn_open = true;
        s.pending_set("t1".into(), "Bash".into());
        let interrupted_tool: Map<String, Value> = serde_json::from_str(
            r#"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1"},{"type":"text","text":"[Request interrupted by user for tool use]"}]}}"#,
        )
        .unwrap();
        assert!(turn_update(&mut s, "claude", &interrupted_tool, false).is_ok());
        assert!(!s.turn_open && s.pending.is_empty());

        // 2. Same-size metadata-only touch (ctime change) does not wipe state; oversized line is skipped;
        //    "timestamp": null does not drop cwd/model/context; rate(0.0) returns 0.0.
        let dir = std::env::temp_dir().join(format!("turzx-agentlog-audit-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("claude.jsonl");
        let t_iso = chrono::DateTime::from_timestamp(now() as i64 - 5, 0)
            .unwrap()
            .to_rfc3339();
        let line1 = format!(
            r#"{{"type":"assistant","cwd":"/work","timestamp":"{t_iso}","message":{{"model":"claude-opus-4-6","usage":{{"input_tokens":10,"output_tokens":5}}}}}}"#
        );
        let null_ts = r#"{"type":"assistant","cwd":"/new","timestamp":null,"message":{"model":"claude-sonnet-4-6","usage":{"input_tokens":20,"cache_read_input_tokens":100,"output_tokens":0}}}"#;
        let big = format!(
            "{{\"pad\":\"{}\"}}\n",
            "x".repeat(MAX_LINE_BYTES + 128)
        );
        let line2 = format!(
            r#"{{"type":"assistant","timestamp":"{t_iso}","message":{{"usage":{{"input_tokens":7,"output_tokens":3}}}}}}"#
        );
        std::fs::write(&path, format!("{line1}\n{null_ts}\n")).unwrap();

        let log = TokenLog::new();
        assert_eq!(log.rate(0.0), 0.0);
        let midnight = local_ts(&chrono::Local::now().date_naive().and_hms_opt(0, 0, 0).unwrap());
        {
            let mut g = log.inner.lock().unwrap();
            let idx = g.session("claude", &path);
            assert!(g.read_new(idx, midnight));
            assert_eq!(g.sessions[idx].model, "claude-sonnet-4-6");
            assert_eq!(g.sessions[idx].today, 15);
            let old_offset = g.sessions[idx].offset;
            g.sessions[idx].ctime_ns -= 1_000_000;
            g.sessions[idx].turn_start = 12345.0;
            assert!(g.read_new(idx, midnight));
            assert_eq!(g.sessions[idx].offset, old_offset);
            assert_eq!(g.sessions[idx].turn_start, 12345.0);

            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().append(true).open(&path).unwrap();
            f.write_all(big.as_bytes()).unwrap();
            f.write_all(format!("{line2}\n").as_bytes()).unwrap();
            assert!(g.read_new(idx, midnight));
            assert_eq!(g.sessions[idx].today, 25);
        }

        // 3. Inline agy title with leading prefix & midnight rollover preserves active turn_start while zeroing today.
        assert_eq!(agy_title("id: 1 title: \"Inline Title\" extra: 2").as_deref(), Some("Inline Title"));
        {
            let mut g = log.inner.lock().unwrap();
            g.day = chrono::NaiveDate::from_ymd_opt(2020, 1, 1);
            g.sessions[0].file_mtime = now();
            g.sessions[0].turn_start = 9999.0;
        }
        log.refresh();
        let g = log.inner.lock().unwrap();
        assert_eq!(g.sessions[0].today, 0);
        assert_eq!(g.sessions[0].turn_start, 9999.0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn normalize_and_parse_claude_registry_extracts_safe_bridge_ids() {
        assert_eq!(
            normalize_claude_bridge_id("session_01AbC_2-3").as_deref(),
            Some("session_01AbC_2-3")
        );
        assert_eq!(
            normalize_claude_bridge_id("  https://claude.ai/code/session_01XyZ?tab=1#top  ")
                .as_deref(),
            Some("session_01XyZ")
        );
        assert_eq!(normalize_claude_bridge_id(""), None);
        assert_eq!(normalize_claude_bridge_id("https://claude.ai/code/"), None);
        assert_eq!(normalize_claude_bridge_id("session with spaces"), None);
        assert_eq!(normalize_claude_bridge_id("../escape"), None);
        assert_eq!(normalize_claude_bridge_id(&"a".repeat(129)), None);

        let dir = std::env::temp_dir().join(format!("turzx-claude-reg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("100.json"),
            r#"{"pid":100,"procStart":"11","sessionId":"s-one","bridgeSessionId":null}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("101.json"),
            r#"{"pid":101,"procStart":"22","sessionId":"s-one","bridgeSessionId":"session_01Live"}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("102.json"),
            r#"{"pid":102,"procStart":"stale","sessionId":"s-dead","bridgeSessionId":"session_01Dead"}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("103.json"),
            r#"{"pid":103,"procStart":"44","sessionId":"s-local"}"#,
        )
        .unwrap();

        let parsed = parse_claude_registry(&dir, |pid| match pid {
            100 => Some("11".into()),
            101 => Some("22".into()),
            102 => Some("33".into()),
            103 => Some("44".into()),
            _ => None,
        })
        .unwrap();

        assert_eq!(parsed.get("s-one"), Some(&Some("session_01Live".into())));
        assert!(!parsed.contains_key("s-dead"));
        assert_eq!(parsed.get("s-local"), Some(&None));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
